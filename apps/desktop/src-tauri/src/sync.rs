//! Foreground account sync: IMAP folder discovery plus an incremental INBOX delta fetch.
//!
//! Heavy lifting (IMAP, MIME parsing, sanitizing) lives in `poolb-mail`; this module only
//! orchestrates one pass and reports progress over the event bus.

use std::sync::Arc;

use poolb_core::{
    AccountStore, AccountSyncState, AppEvent, AuthMode, EventBus, MailAccount, MailStore,
    MailboxRole, PoolbError, PoolbResult, SecretScope, SyncStatus, now_ms,
};
use poolb_mail::{ImapAuth, ImapClient, ParseContext, SanitizeOptions};

use crate::state::AppState;

const INBOX_BATCH: usize = 200;

/// Syncs one account (when `account_id` is set) or every enabled account.
pub async fn sync_accounts(state: Arc<AppState>, account_id: Option<String>) {
    let accounts = match state.db.list_accounts().await {
        Ok(a) => a,
        Err(e) => {
            tracing::warn!("sync: listing accounts failed: {e}");
            return;
        }
    };
    for account in accounts
        .into_iter()
        .filter(|a| a.enabled && account_id.as_ref().is_none_or(|id| *id == a.id))
    {
        let mut sync_state = AccountSyncState {
            status: SyncStatus::Syncing,
            ..account.sync_state.clone()
        };
        publish(&state, &account.id, &sync_state).await;

        match sync_account_inner(&state, &account).await {
            Ok(count) => {
                sync_state.status = SyncStatus::Idle;
                sync_state.last_sync_at = Some(now_ms());
                sync_state.last_error = None;
                sync_state.messages_synced += count;
                sync_state.is_initial_sync = false;
            }
            Err(e) => {
                sync_state.status = match e {
                    PoolbError::Unauthorized(_) => SyncStatus::AuthError,
                    PoolbError::Network(_) | PoolbError::Timeout(_) => SyncStatus::Offline,
                    _ => SyncStatus::Error,
                };
                sync_state.last_error = Some(e.to_string());
            }
        }
        publish(&state, &account.id, &sync_state).await;
    }
}

async fn publish(state: &AppState, account_id: &String, sync_state: &AccountSyncState) {
    if let Err(e) = state.db.update_sync_state(account_id, sync_state).await {
        tracing::warn!("sync: persisting sync state failed: {e}");
    }
    state.bus.emit(AppEvent::AccountSyncStatus {
        account_id: account_id.clone(),
        state: sync_state.clone(),
    });
}

async fn auth_for(state: &AppState, account: &MailAccount) -> PoolbResult<ImapAuth> {
    match account.auth_mode {
        AuthMode::OAuth2Pkce => Ok(ImapAuth::XOAuth2 {
            email: account.email.clone(),
            access_token: state.mail.oauth.get_valid_access_token(&account.id).await?,
        }),
        _ => {
            let password = state
                .vault
                .get_secret(&SecretScope::MailPassword, &account.id)
                .await?
                .ok_or_else(|| PoolbError::Unauthorized("no password stored for account".into()))?;
            Ok(ImapAuth::Password {
                username: account.username.clone(),
                password,
            })
        }
    }
}

async fn sync_account_inner(state: &AppState, account: &MailAccount) -> PoolbResult<u64> {
    let auth = auth_for(state, account).await?;
    let mut client = ImapClient::connect(
        &account.imap_host,
        account.imap_port,
        account.imap_tls,
        &auth,
    )
    .await?;

    let local = state.db.list_folders(Some(&account.id)).await?;
    let mut folders = client.list_folders(&account.id).await?;
    for f in &mut folders {
        if let Some(existing) = local.iter().find(|l| l.path == f.path) {
            f.id = existing.id.clone();
            f.uid_validity = existing.uid_validity;
            f.uid_next = existing.uid_next;
            f.highest_modseq = existing.highest_modseq;
            f.delta_link = existing.delta_link.clone();
        }
        state.db.upsert_folder(f).await?;
    }
    state.bus.emit(AppEvent::FoldersChanged {
        account_id: account.id.clone(),
    });

    let Some(inbox) = folders
        .iter()
        .find(|f| f.role == MailboxRole::Inbox && f.is_selectable)
        .cloned()
    else {
        client.logout().await.ok();
        return Ok(0);
    };

    let delta = client
        .fetch_delta(
            &inbox.path,
            inbox.uid_validity,
            inbox.uid_next,
            inbox.highest_modseq,
            true,
            INBOX_BATCH,
        )
        .await?;

    let mut parsed = Vec::with_capacity(delta.messages.len());
    for fetched in &delta.messages {
        let Some(raw) = fetched.raw_rfc822.as_deref() else {
            continue;
        };
        let ctx = ParseContext {
            account_id: account.id.clone(),
            folder_id: inbox.id.clone(),
            uid: u64::from(fetched.uid),
            remote_id: None,
            gmail_thread_id: fetched.gmail_thread_id,
            internal_date: fetched.internal_date_ms,
            is_read: fetched.is_read,
            is_starred: fetched.is_starred,
            is_answered: fetched.is_answered,
            is_forwarded: fetched.is_forwarded,
            is_draft: fetched.is_draft,
            sanitize_options: SanitizeOptions::default(),
        };
        match state.mail.parse_raw_email(raw, &ctx) {
            Ok(email) => {
                for blob in &email.blobs {
                    state.db.cas().put_with_mime(&blob.bytes, &blob.content_type)?;
                }
                parsed.push(email.message);
            }
            Err(e) => tracing::warn!("sync: skipping unparsable message uid {}: {e}", fetched.uid),
        }
    }

    let count = u64::try_from(parsed.len()).unwrap_or(0);
    if !parsed.is_empty() {
        let thread_ids = state.db.upsert_messages(&parsed).await?;
        state.bus.emit(AppEvent::ThreadsDelta {
            account_id: account.id.clone(),
            folder_id: inbox.id.clone(),
            upserted_ids: thread_ids,
            removed_ids: Vec::new(),
            unread_count: delta.unseen.unwrap_or(0),
        });
    }

    let mut updated = inbox;
    updated.uid_validity = delta.uid_validity;
    updated.uid_next = delta.uid_next;
    updated.highest_modseq = delta.highest_modseq;
    updated.total_count = delta.exists;
    updated.unread_count = delta.unseen.unwrap_or(updated.unread_count);
    state.db.upsert_folder(&updated).await?;

    client.logout().await.ok();
    Ok(count)
}
