//! High-speed progressive account sync for IMAP (`async-imap` over `rustls`) and
//! Microsoft Graph v1.0 (`use_graph` Outlook OAuth2 accounts).
//!
//! Design goals:
//! - **Instant first paint (~1s):** Initial sync fetches the newest 25 INBOX messages first,
//!   writes them to SQLite, and emits `ThreadsDelta` immediately before streaming older chunks.
//! - **Never hangs on `Syncing…`:** Every network step is timeout-bounded and per-account
//!   concurrency guards prevent overlapping sync storms.
//! - **Automatic folder & unread count updates:** Syncs Sent, Drafts, Archive, Junk, and Trash
//!   after Inbox and keeps `account.unread_count` in sync with the server.

use std::collections::HashSet;
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;

use poolb_core::{
    AccountStore, AccountSyncState, AppEvent, AuthMode, EventBus, Folder, MailAccount,
    MailProvider, MailStore, MailboxRole, PoolbError, PoolbResult, SecretScope, SyncStatus,
    new_id, now_ms,
};
use poolb_mail::{ImapAuth, ImapClient, ImapFetchedMessage, ParseContext, SanitizeOptions};

use crate::state::AppState;

/// Stage-1 instant INBOX batch (populates UI in ~1 second).
const INBOX_FIRST_PAINT_BATCH: usize = 25;
/// Stage-2 backfill chunk size and total initial INBOX cap.
const INBOX_CHUNK_SIZE: usize = 25;
const INBOX_INITIAL_TARGET: u32 = 100;
/// Incremental delta cap per sync pass.
const INCREMENTAL_BATCH: usize = 50;
/// Initial cap for secondary folders (Sent, Drafts, Archive, Junk, Trash).
const SECONDARY_FOLDER_BATCH: usize = 30;

fn active_sync_registry() -> &'static Mutex<HashSet<String>> {
    static REGISTRY: OnceLock<Mutex<HashSet<String>>> = OnceLock::new();
    REGISTRY.get_or_init(|| Mutex::new(HashSet::new()))
}

struct SyncSlotGuard {
    account_id: String,
}

impl SyncSlotGuard {
    fn acquire(account_id: &str) -> Option<Self> {
        let mut set = active_sync_registry().lock().ok()?;
        if set.insert(account_id.to_string()) {
            Some(Self {
                account_id: account_id.to_string(),
            })
        } else {
            None
        }
    }
}

impl Drop for SyncSlotGuard {
    fn drop(&mut self) {
        if let Ok(mut set) = active_sync_registry().lock() {
            set.remove(&self.account_id);
        }
    }
}

/// Syncs one account (when `account_id` is set) or every enabled account.
pub async fn sync_accounts(state: Arc<AppState>, account_id: Option<String>) {
    let accounts = match state.db.list_accounts().await {
        Ok(a) => a,
        Err(e) => {
            tracing::warn!("sync: listing accounts failed: {e}");
            return;
        }
    };

    let targets: Vec<MailAccount> = accounts
        .into_iter()
        .filter(|a| a.enabled && account_id.as_ref().is_none_or(|id| *id == a.id))
        .collect();

    // Sync accounts concurrently (each account guarded against duplicate runs).
    let mut handles = Vec::with_capacity(targets.len());
    for account in targets {
        let state = Arc::clone(&state);
        handles.push(tokio::spawn(async move {
            sync_single_account(state, account).await;
        }));
    }
    for h in handles {
        let _ = h.await;
    }
}

async fn sync_single_account(state: Arc<AppState>, account: MailAccount) {
    let Some(_guard) = SyncSlotGuard::acquire(&account.id) else {
        tracing::debug!("sync: skipping already-active account {}", account.id);
        return;
    };

    let mut sync_state = AccountSyncState {
        status: SyncStatus::Syncing,
        ..account.sync_state.clone()
    };
    publish(&state, &account.id, &sync_state).await;

    let result = if account.provider == MailProvider::Resend {
        sync_resend_account(&state, &account).await
    } else if account.use_graph {
        sync_graph_account(&state, &account).await
    } else {
        sync_imap_account(&state, &account).await
    };

    match result {
        Ok((count, inbox_unread)) => {
            sync_state.status = SyncStatus::Idle;
            sync_state.last_sync_at = Some(now_ms());
            sync_state.last_error = None;
            sync_state.messages_synced += count;
            sync_state.is_initial_sync = false;

            if let Some(unread) = inbox_unread
                && let Ok(Some(mut latest)) = state.db.get_account(&account.id).await
            {
                latest.unread_count = unread;
                latest.sync_state = sync_state.clone();
                let _ = state.db.upsert_account(&latest).await;
            }
        }
        Err(e) => {
            tracing::warn!("sync: account {} failed: {e}", account.id);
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

/// Syncs a Resend API-key account via Resend's official REST API (`GET /emails/receiving` for
/// Inbox and `GET /emails` for Sent). Sending-only keys gracefully finish as `Idle` with 0 errors.
async fn sync_resend_account(
    state: &AppState,
    account: &MailAccount,
) -> PoolbResult<(u64, Option<u32>)> {
    let api_key = state
        .vault
        .get_secret(&SecretScope::MailPassword, &account.id)
        .await?
        .ok_or_else(|| {
            PoolbError::Unauthorized("No Resend API key stored for this account.".into())
        })?;

    let local = state.db.list_folders(Some(&account.id)).await?;
    let mut inbox = local
        .iter()
        .find(|f| f.role == MailboxRole::Inbox)
        .cloned()
        .unwrap_or_else(|| Folder {
            id: new_id(),
            account_id: account.id.clone(),
            path: "INBOX".to_string(),
            name: "Inbox".to_string(),
            delimiter: Some("/".to_string()),
            role: MailboxRole::Inbox,
            is_selectable: true,
            show_in_sidebar: true,
            uid_validity: 0,
            uid_next: 1,
            highest_modseq: None,
            delta_link: None,
            unread_count: 0,
            total_count: 0,
            sort_order: 0,
        });
    let mut sent = local
        .iter()
        .find(|f| f.role == MailboxRole::Sent)
        .cloned()
        .unwrap_or_else(|| Folder {
            id: new_id(),
            account_id: account.id.clone(),
            path: "Sent".to_string(),
            name: "Sent".to_string(),
            delimiter: Some("/".to_string()),
            role: MailboxRole::Sent,
            is_selectable: true,
            show_in_sidebar: true,
            uid_validity: 0,
            uid_next: 1,
            highest_modseq: None,
            delta_link: None,
            unread_count: 0,
            total_count: 0,
            sort_order: 1,
        });

    state.db.upsert_folder(&inbox).await?;
    state.db.upsert_folder(&sent).await?;
    state.bus.emit(AppEvent::FoldersChanged {
        account_id: account.id.clone(),
    });

    let sanitize_opts = SanitizeOptions::default();
    let is_initial = account.sync_state.is_initial_sync || account.sync_state.last_sync_at.is_none();
    let mut total_synced = 0u64;

    // 1. Sync Received (Inbound) emails into Inbox
    let received_list = state.mail.resend.list_received_emails(&api_key, 25).await?;
    let mut received_msgs = Vec::new();
    for item in received_list {
        let local_id = format!("resend_{}", item.id);
        if state.db.get_message(&local_id).await?.is_some() {
            continue;
        }
        match state.mail.resend.get_received_email(&api_key, &item.id).await {
            Ok(detail) => {
                let mut msg = state.mail.resend.to_poolb_message(
                    &detail,
                    &account.id,
                    &inbox.id,
                    false,
                    &sanitize_opts,
                );
                if is_initial && msg.date < account.created_at {
                    msg.is_read = true;
                }
                received_msgs.push(msg);
            }
            Err(e) => {
                tracing::debug!("resend sync: skipping received email {}: {e}", item.id);
            }
        }
    }
    if !received_msgs.is_empty() {
        total_synced += u64::try_from(received_msgs.len()).unwrap_or(0);
        let thread_ids = state.db.upsert_messages(&received_msgs).await?;
        inbox.unread_count = state
            .db
            .count_local_unread(&account.id, Some(&inbox.id))
            .await
            .unwrap_or(0);
        inbox.total_count = inbox
            .total_count
            .max(u32::try_from(received_msgs.len()).unwrap_or(0));
        state.db.upsert_folder(&inbox).await?;
        state.bus.emit(AppEvent::ThreadsDelta {
            account_id: account.id.clone(),
            folder_id: inbox.id.clone(),
            upserted_ids: thread_ids,
            removed_ids: Vec::new(),
            unread_count: inbox.unread_count,
        });
    } else {
        inbox.unread_count = state
            .db
            .count_local_unread(&account.id, Some(&inbox.id))
            .await
            .unwrap_or(0);
        state.db.upsert_folder(&inbox).await?;
    }

    // 2. Sync Sent emails into Sent
    let sent_list = state.mail.resend.list_sent_emails(&api_key, 25).await?;
    let mut sent_msgs = Vec::new();
    for item in sent_list {
        let local_id = format!("resend_{}", item.id);
        if state.db.get_message(&local_id).await?.is_some() {
            continue;
        }
        match state.mail.resend.get_sent_email(&api_key, &item.id).await {
            Ok(detail) => {
                let msg = state.mail.resend.to_poolb_message(
                    &detail,
                    &account.id,
                    &sent.id,
                    true,
                    &sanitize_opts,
                );
                sent_msgs.push(msg);
            }
            Err(e) => {
                tracing::debug!("resend sync: skipping sent email {}: {e}", item.id);
            }
        }
    }
    if !sent_msgs.is_empty() {
        total_synced += u64::try_from(sent_msgs.len()).unwrap_or(0);
        let thread_ids = state.db.upsert_messages(&sent_msgs).await?;
        sent.total_count = sent
            .total_count
            .max(u32::try_from(sent_msgs.len()).unwrap_or(0));
        state.db.upsert_folder(&sent).await?;
        state.bus.emit(AppEvent::ThreadsDelta {
            account_id: account.id.clone(),
            folder_id: sent.id.clone(),
            upserted_ids: thread_ids,
            removed_ids: Vec::new(),
            unread_count: 0,
        });
    }

    state.bus.emit(AppEvent::FoldersChanged {
        account_id: account.id.clone(),
    });
    Ok((total_synced, Some(inbox.unread_count)))
}

/// Syncs an Outlook OAuth2 account via Microsoft Graph v1.0 delta API.
async fn sync_graph_account(
    state: &AppState,
    account: &MailAccount,
) -> PoolbResult<(u64, Option<u32>)> {
    let token = state.mail.oauth.get_valid_access_token(&account.id).await?;
    let local = state.db.list_folders(Some(&account.id)).await?;
    let mut folders = state.mail.graph.list_folders(&account.id, &token).await?;

    for f in &mut folders {
        if let Some(existing) = local.iter().find(|l| l.path == f.path) {
            f.id = existing.id.clone();
            f.delta_link = existing.delta_link.clone();
            // Never overwrite locally tracked unread count with raw historical server counts.
            f.unread_count = existing.unread_count;
        } else {
            f.unread_count = 0;
        }
        state.db.upsert_folder(f).await?;
    }
    state.bus.emit(AppEvent::FoldersChanged {
        account_id: account.id.clone(),
    });

    let mut total_synced = 0u64;
    let mut inbox_unread = None;
    let sanitize_opts = SanitizeOptions::default();

    // Sync Inbox first, then Sent / Drafts / Archive / Junk / Trash.
    let mut ordered: Vec<Folder> = folders
        .into_iter()
        .filter(|f| {
            matches!(
                f.role,
                MailboxRole::Inbox
                    | MailboxRole::Sent
                    | MailboxRole::Drafts
                    | MailboxRole::Archive
                    | MailboxRole::Junk
                    | MailboxRole::Trash
            )
        })
        .collect();
    ordered.sort_by_key(|f| if f.role == MailboxRole::Inbox { 0 } else { 1 });

    for mut folder in ordered {
        if folder.role == MailboxRole::Inbox {
            inbox_unread = Some(folder.unread_count);
        }
        let delta = match state
            .mail
            .graph
            .sync_messages_delta(
                &account.id,
                &folder.path,
                folder.delta_link.as_deref(),
                &token,
                &sanitize_opts,
            )
            .await
        {
            Ok(d) => d,
            Err(e) => {
                if folder.role == MailboxRole::Inbox {
                    return Err(e);
                }
                tracing::warn!("graph sync: skipping folder {}: {e}", folder.name);
                continue;
            }
        };

        let is_initial_folder = folder.delta_link.is_none();
        let mut msgs = delta.messages;
        let mut unread_in_batch = 0u32;
        for m in &mut msgs {
            m.folder_id = folder.id.clone();
            // Historical mail received before the user added this account starts marked read;
            // every email arriving from the account-added timestamp forward keeps live read/unread state.
            if is_initial_folder && m.date < account.created_at {
                m.is_read = true;
            }
            if !m.is_read {
                unread_in_batch = unread_in_batch.saturating_add(1);
            }
        }
        let count = u64::try_from(msgs.len()).unwrap_or(0);
        if !msgs.is_empty() {
            let thread_ids = state.db.upsert_messages(&msgs).await?;
            let local_unread = state
                .db
                .count_local_unread(&account.id, Some(&folder.id))
                .await
                .unwrap_or(unread_in_batch);
            folder.unread_count = local_unread;
            state.bus.emit(AppEvent::ThreadsDelta {
                account_id: account.id.clone(),
                folder_id: folder.id.clone(),
                upserted_ids: thread_ids,
                removed_ids: Vec::new(),
                unread_count: folder.unread_count,
            });
        } else {
            folder.unread_count = state
                .db
                .count_local_unread(&account.id, Some(&folder.id))
                .await
                .unwrap_or(folder.unread_count);
        }
        if folder.role == MailboxRole::Inbox {
            inbox_unread = Some(folder.unread_count);
        }
        total_synced += count;
        if delta.next_delta_link.is_some() {
            folder.delta_link = delta.next_delta_link;
        }
        let _ = state.db.upsert_folder(&folder).await;
    }

    Ok((total_synced, inbox_unread))
}

/// Syncs an IMAP account progressively: instant 25-message INBOX paint, then chunked backfill
/// and secondary folders (Sent, Drafts, Archive, Junk, Trash).
async fn sync_imap_account(
    state: &AppState,
    account: &MailAccount,
) -> PoolbResult<(u64, Option<u32>)> {
    let auth = auth_for(state, account).await?;
    let mut client = ImapClient::connect(
        &account.imap_host,
        account.imap_port,
        account.imap_tls,
        &auth,
    )
    .await?;

    let local = state.db.list_folders(Some(&account.id)).await?;
    let mut folders = tokio::time::timeout(
        Duration::from_secs(20),
        client.list_folders(&account.id),
    )
    .await
    .map_err(|_| PoolbError::Timeout("IMAP folder listing timed out".into()))??;

    for f in &mut folders {
        if let Some(existing) = local.iter().find(|l| l.path == f.path) {
            f.id = existing.id.clone();
            f.uid_validity = existing.uid_validity;
            f.uid_next = existing.uid_next;
            f.highest_modseq = existing.highest_modseq;
            f.delta_link = existing.delta_link.clone();
            // Recompute strictly from local unread rows so stale server STATUS UNSEEN counts
            // (e.g. 49,000+ ancient emails) never return after restart or mark-all-read.
            f.unread_count = state
                .db
                .count_local_unread(&account.id, Some(&existing.id))
                .await
                .unwrap_or(0);
        } else {
            f.unread_count = 0;
        }
        state.db.upsert_folder(f).await?;
    }
    state.bus.emit(AppEvent::FoldersChanged {
        account_id: account.id.clone(),
    });

    let mut total_synced = 0u64;
    let mut inbox_unread = None;

    if let Some(mut inbox) = folders
        .iter()
        .find(|f| f.role == MailboxRole::Inbox && f.is_selectable)
        .cloned()
    {
        let is_initial = inbox.uid_next <= 1;
        if is_initial {
            // Stage 1: instant first paint of newest 25 INBOX messages!
            let first = client
                .fetch_recent_window(&inbox.path, 0, INBOX_FIRST_PAINT_BATCH, true)
                .await?;
            let (first_count, first_unread) =
                ingest_fetched_batch(state, account, &inbox, &first.messages, first.unseen, true)
                    .await?;
            total_synced += first_count;
            let mut running_unread = first_unread;

            inbox.uid_validity = first.uid_validity;
            inbox.uid_next = first.uid_next;
            inbox.highest_modseq = first.highest_modseq;
            inbox.total_count = first.exists;
            inbox.unread_count = running_unread;
            state.db.upsert_folder(&inbox).await?;
            state.bus.emit(AppEvent::FoldersChanged {
                account_id: account.id.clone(),
            });

            // Stage 2: stream next chunks up to INBOX_INITIAL_TARGET (100 recent emails)
            let target = first.exists.min(INBOX_INITIAL_TARGET);
            let mut offset = u32::try_from(INBOX_FIRST_PAINT_BATCH).unwrap_or(25);
            while offset < target {
                match client
                    .fetch_recent_window(&inbox.path, offset, INBOX_CHUNK_SIZE, true)
                    .await
                {
                    Ok(chunk) if !chunk.messages.is_empty() => {
                        let (c, u) = ingest_fetched_batch(
                            state,
                            account,
                            &inbox,
                            &chunk.messages,
                            chunk.unseen,
                            true,
                        )
                        .await?;
                        total_synced += c;
                        running_unread = running_unread.saturating_add(u);
                    }
                    Ok(_) => break,
                    Err(e) => {
                        tracing::warn!("sync: inbox backfill chunk offset {offset} stopped: {e}");
                        break;
                    }
                }
                offset += u32::try_from(INBOX_CHUNK_SIZE).unwrap_or(25);
            }
            inbox.unread_count = running_unread;
            inbox_unread = Some(running_unread);
            let _ = state.db.upsert_folder(&inbox).await;
        } else {
            // Incremental sync: fetch strictly new arrivals in < 0.5s
            let delta = client
                .fetch_delta(
                    &inbox.path,
                    inbox.uid_validity,
                    inbox.uid_next,
                    inbox.highest_modseq,
                    true,
                    INCREMENTAL_BATCH,
                )
                .await?;
            let (c, new_unread) =
                ingest_fetched_batch(state, account, &inbox, &delta.messages, delta.unseen, false)
                    .await?;
            total_synced += c;

            inbox.uid_validity = delta.uid_validity;
            inbox.uid_next = delta.uid_next;
            inbox.highest_modseq = delta.highest_modseq;
            inbox.total_count = delta.exists;
            let exact_unread = state
                .db
                .count_local_unread(&account.id, Some(&inbox.id))
                .await
                .unwrap_or_else(|_| inbox.unread_count.saturating_add(new_unread));
            inbox.unread_count = exact_unread;
            inbox_unread = Some(exact_unread);
            state.db.upsert_folder(&inbox).await?;
        }
    }

    // Stage 3: sync key secondary folders (Sent, Drafts, Archive, Junk, Trash)
    let secondary_roles = [
        MailboxRole::Sent,
        MailboxRole::Drafts,
        MailboxRole::Archive,
        MailboxRole::Junk,
        MailboxRole::Trash,
    ];
    for role in secondary_roles {
        let Some(mut folder) = folders
            .iter()
            .find(|f| f.role == role && f.is_selectable)
            .cloned()
        else {
            continue;
        };
        let sec_initial = folder.uid_next <= 1;
        let batch = if sec_initial {
            SECONDARY_FOLDER_BATCH
        } else {
            25
        };
        match client
            .fetch_delta(
                &folder.path,
                folder.uid_validity,
                folder.uid_next,
                folder.highest_modseq,
                true,
                batch,
            )
            .await
        {
            Ok(delta) => {
                if let Ok((c, u)) = ingest_fetched_batch(
                    state,
                    account,
                    &folder,
                    &delta.messages,
                    delta.unseen,
                    sec_initial,
                )
                .await
                {
                    total_synced += c;
                    if sec_initial {
                        folder.unread_count = u;
                    } else if u > 0 {
                        folder.unread_count = folder.unread_count.saturating_add(u);
                    }
                }
                folder.uid_validity = delta.uid_validity;
                folder.uid_next = delta.uid_next;
                folder.highest_modseq = delta.highest_modseq;
                folder.total_count = delta.exists;
                let _ = state.db.upsert_folder(&folder).await;
            }
            Err(e) => {
                tracing::debug!("sync: skipping secondary folder {}: {e}", folder.path);
            }
        }
    }

    state.bus.emit(AppEvent::FoldersChanged {
        account_id: account.id.clone(),
    });

    let _ = tokio::time::timeout(Duration::from_secs(3), client.logout()).await;
    Ok((total_synced, inbox_unread))
}

async fn ingest_fetched_batch(
    state: &AppState,
    account: &MailAccount,
    folder: &Folder,
    fetched_list: &[ImapFetchedMessage],
    unseen: Option<u32>,
    is_initial: bool,
) -> PoolbResult<(u64, u32)> {
    if fetched_list.is_empty() {
        return Ok((0, 0));
    }

    let mut parsed = Vec::with_capacity(fetched_list.len());
    let mut batch_unread = 0u32;
    for fetched in fetched_list {
        let Some(raw) = fetched.raw_rfc822.as_deref() else {
            continue;
        };
        let ctx = ParseContext {
            account_id: account.id.clone(),
            folder_id: folder.id.clone(),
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
            Ok(mut email) => {
                for blob in &email.blobs {
                    let _ = state.db.cas().put_with_mime(&blob.bytes, &blob.content_type);
                }
                // Historical emails received before this account was added to Poolb start marked read
                // so newly added mailboxes don't flood with legacy unread badges; all new emails
                // arriving from the account creation timestamp forward preserve live \Seen state.
                let msg_ts = if email.message.internal_date > 0 {
                    email.message.internal_date
                } else {
                    email.message.date
                };
                if is_initial && msg_ts < account.created_at {
                    email.message.is_read = true;
                }
                if !email.message.is_read {
                    batch_unread = batch_unread.saturating_add(1);
                }
                parsed.push(email.message);
            }
            Err(e) => tracing::warn!(
                "sync: skipping unparsable message uid {} in {}: {e}",
                fetched.uid,
                folder.path
            ),
        }
    }

    let count = u64::try_from(parsed.len()).unwrap_or(0);
    if !parsed.is_empty() {
        let thread_ids = state.db.upsert_messages(&parsed).await?;
        state.bus.emit(AppEvent::ThreadsDelta {
            account_id: account.id.clone(),
            folder_id: folder.id.clone(),
            upserted_ids: thread_ids,
            removed_ids: Vec::new(),
            unread_count: if is_initial {
                batch_unread
            } else {
                unseen.unwrap_or(folder.unread_count)
            },
        });
    }
    Ok((count, batch_unread))
}
