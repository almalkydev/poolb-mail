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

use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;

use poolb_core::ipc::MailBatchActionKind;
use poolb_core::{
    AccountStore, AccountSyncState, AppEvent, AuthMode, EventBus, Folder, MailAccount,
    MailProvider, MailStore, MailboxRole, Message, PoolbError, PoolbResult, SecretScope,
    SyncStatus, new_id, now_ms,
};
use poolb_mail::{
    ImapAuth, ImapClient, ImapFetchedMessage, ImapIdleWatcher, ParseContext, SanitizeOptions,
};
use tokio_util::sync::CancellationToken;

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

fn idle_watcher_registry() -> &'static Mutex<HashMap<String, CancellationToken>> {
    static WATCHERS: OnceLock<Mutex<HashMap<String, CancellationToken>>> = OnceLock::new();
    WATCHERS.get_or_init(|| Mutex::new(HashMap::new()))
}

/// Ensures every enabled IMAP account (Gmail, iCloud, Fastmail, Yahoo, AOL, Zoho, Outlook IMAP,
/// custom IMAP) has a persistent RFC 2177 `IMAP IDLE` watcher that wakes `sync_accounts` within
/// ~400 ms whenever new mail arrives in `INBOX`. Stops watchers for disabled/removed accounts.
pub async fn reconcile_idle_watchers(state: Arc<AppState>) {
    let Ok(accounts) = state.db.list_accounts().await else {
        return;
    };

    let desired_imap: Vec<MailAccount> = accounts
        .into_iter()
        .filter(|a| {
            a.enabled
                && a.provider != MailProvider::Resend
                && !a.use_graph
                && !a.imap_host.trim().is_empty()
        })
        .collect();
    let desired_ids: HashSet<String> = desired_imap.iter().map(|a| a.id.clone()).collect();

    let to_spawn: Vec<(MailAccount, CancellationToken)> = {
        let Ok(mut reg) = idle_watcher_registry().lock() else {
            return;
        };
        // Stop watchers for removed or disabled accounts.
        let stale: Vec<String> = reg
            .keys()
            .filter(|id| !desired_ids.contains(*id))
            .cloned()
            .collect();
        for id in stale {
            if let Some(tok) = reg.remove(&id) {
                tok.cancel();
            }
        }

        let mut list = Vec::new();
        for acc in desired_imap {
            if !reg.contains_key(&acc.id) {
                let tok = CancellationToken::new();
                reg.insert(acc.id.clone(), tok.clone());
                list.push((acc, tok));
            }
        }
        list
    };

    for (acc, cancel) in to_spawn {
        let wake_state = Arc::clone(&state);
        let auth_state = Arc::clone(&state);
        let account_id = acc.id.clone();
        let (wake_tx, mut wake_rx) = tokio::sync::mpsc::channel(8);

        let auth_provider: Arc<
            dyn Fn() -> futures_util::future::BoxFuture<'static, PoolbResult<ImapAuth>>
                + Send
                + Sync,
        > = Arc::new(move || {
            let st = Arc::clone(&auth_state);
            let aid = account_id.clone();
            Box::pin(async move {
                let Some(fresh) = st.db.get_account(&aid).await? else {
                    return Err(PoolbError::NotFound(format!("account {aid} removed")));
                };
                auth_for(&st, &fresh).await
            })
        });

        let watcher = ImapIdleWatcher::new(acc.clone(), auth_provider, wake_tx);
        let watcher_cancel = cancel.clone();
        tokio::spawn(async move {
            watcher.run(watcher_cancel).await;
        });

        tokio::spawn(async move {
            loop {
                tokio::select! {
                    _ = cancel.cancelled() => break,
                    maybe_sig = wake_rx.recv() => {
                        let Some(sig) = maybe_sig else { break; };
                        // Drain any stacked wake signals to avoid back-to-back redundant syncs.
                        while wake_rx.try_recv().is_ok() {}
                        tracing::info!("IMAP IDLE wake for account {} ({})", sig.account_id, sig.folder_path);
                        sync_accounts(Arc::clone(&wake_state), Some(sig.account_id)).await;
                    }
                }
            }
        });
    }
}

/// Cancels all active `IMAP IDLE` watchers cleanly during app shutdown.
pub fn shutdown_idle_watchers() {
    if let Ok(mut reg) = idle_watcher_registry().lock() {
        for (_, tok) in reg.drain() {
            tok.cancel();
        }
    }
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

/// Syncs a Resend API-key account via BOTH:
/// 1. **Resend Inboxes API** (`GET /inboxes`, `GET /inboxes/{idOrEmail}/threads`,
///    `GET /inboxes/{idOrEmail}/threads/{threadId}/emails`) — primary source for Resend Inbox
///    addresses (e.g. `support@domain.com` routed via Resend Forge `*.forge.rmta.net`), supporting
///    all 5 folders (`inbox`, `sent`, `archive`, `spam`, `trash`) and full multi-message threads.
/// 2. **Resend Receiving & Transactional Emails API** (`GET /emails/receiving` & `GET /emails`) —
///    ensuring non-Inbox receiving domains and transactional API sends also appear in Inbox & Sent.
async fn sync_resend_account(
    state: &AppState,
    account: &MailAccount,
) -> PoolbResult<(u64, Option<u32>)> {
    const RESEND_PAGE_SIZE: usize = 100;
    const MAX_RESEND_PAGES: usize = 10;
    const MAX_THREAD_HYDRATIONS: usize = 40;
    const MAX_BODY_HYDRATIONS_PER_FOLDER: usize = 30;
    const BACKFILL_MARKER: &str = "resend_backfill_v3";

    let api_key = state
        .vault
        .get_secret(&SecretScope::MailPassword, &account.id)
        .await?
        .ok_or_else(|| {
            PoolbError::Unauthorized("No Resend API key stored for this account.".into())
        })?;

    let local = state.db.list_folders(Some(&account.id)).await?;
    let ensure_folder = |role: MailboxRole, path: &str, name: &str, sort_order: i32| -> Folder {
        local
            .iter()
            .find(|f| f.role == role)
            .cloned()
            .unwrap_or_else(|| Folder {
                id: new_id(),
                account_id: account.id.clone(),
                path: path.to_string(),
                name: name.to_string(),
                delimiter: Some("/".to_string()),
                role,
                is_selectable: true,
                show_in_sidebar: true,
                uid_validity: 0,
                uid_next: 1,
                highest_modseq: None,
                delta_link: None,
                unread_count: 0,
                total_count: 0,
                sort_order,
            })
    };

    let mut inbox = ensure_folder(MailboxRole::Inbox, "INBOX", "Inbox", 0);
    let mut sent = ensure_folder(MailboxRole::Sent, "Sent", "Sent", 1);
    let mut archive = ensure_folder(MailboxRole::Archive, "Archive", "Archive", 2);
    let mut junk = ensure_folder(MailboxRole::Junk, "Spam", "Spam", 3);
    let mut trash = ensure_folder(MailboxRole::Trash, "Trash", "Trash", 4);

    for f in [&inbox, &sent, &archive, &junk, &trash] {
        state.db.upsert_folder(f).await?;
    }
    state.bus.emit(AppEvent::FoldersChanged {
        account_id: account.id.clone(),
    });

    let sanitize_opts = SanitizeOptions::default();
    let mut total_synced = 0u64;
    let mut synced_rfc_ids: HashSet<String> = HashSet::new();

    // -----------------------------------------------------------------------
    // Phase A: Resend Inboxes API (`/inboxes` -> `/inboxes/{id}/threads` -> `/emails`)
    // -----------------------------------------------------------------------
    let inbox_backfilled = inbox.delta_link.as_deref() == Some(BACKFILL_MARKER);
    let inboxes_list = state
        .mail
        .resend
        .list_inboxes(&api_key)
        .await
        .unwrap_or_default();

    let account_domain = account
        .email
        .trim()
        .rsplit_once('@')
        .map(|(_, d)| d.to_ascii_lowercase());
    let inbox_selector: String = inboxes_list
        .iter()
        .find(|i| i.email_address.eq_ignore_ascii_case(account.email.trim()))
        .map(|i| i.id.clone())
        .or_else(|| {
            if inboxes_list.len() == 1 {
                Some(inboxes_list[0].id.clone())
            } else if let Some(ref dom) = account_domain {
                let matching: Vec<&poolb_mail::ResendInbox> = inboxes_list
                    .iter()
                    .filter(|i| {
                        i.email_address
                            .rsplit_once('@')
                            .is_some_and(|(_, d)| d.eq_ignore_ascii_case(dom))
                    })
                    .collect();
                if matching.len() == 1 {
                    Some(matching[0].id.clone())
                } else {
                    None
                }
            } else {
                None
            }
        })
        .unwrap_or_else(|| account.email.trim().to_string());

    let mut inb_cursor: Option<String> = None;
    let mut threads_to_hydrate: Vec<(String, String, bool)> = Vec::new();
    let mut inb_reached_end = false;
    let mut inb_found_any = false;
    let mut inb_forbidden = false;
    let mut inb_inbox_count = 0u32;
    let mut inb_sent_count = 0u32;
    let mut inb_archive_count = 0u32;
    let mut inb_junk_count = 0u32;
    let mut inb_trash_count = 0u32;

    for _page_idx in 0..MAX_RESEND_PAGES {
        let page = match state
            .mail
            .resend
            .list_inbox_threads_page(
                &api_key,
                &inbox_selector,
                &["inbox", "sent", "archive", "spam", "trash"],
                RESEND_PAGE_SIZE,
                inb_cursor.as_deref(),
            )
            .await
        {
            Ok(p) => p,
            Err(PoolbError::RateLimited(_)) => break,
            Err(e) => {
                tracing::warn!("resend inboxes API skipped for {}: {e}", account.email);
                break;
            }
        };
        if page.forbidden {
            inb_forbidden = true;
        }
        if page.data.is_empty() {
            inb_reached_end = true;
            break;
        }
        inb_found_any = true;
        let last_id = page.data.last().map(|t| t.id.clone());

        let mut page_placeholders = Vec::new();
        let mut page_updated_count = 0usize;

        for thr in &page.data {
            if thr.id.trim().is_empty() {
                continue;
            }
            let (target_folder_id, is_sent_folder) = match thr.folder.to_ascii_lowercase().as_str() {
                "sent" => {
                    inb_sent_count = inb_sent_count.saturating_add(1);
                    (sent.id.clone(), true)
                }
                "archive" => {
                    inb_archive_count = inb_archive_count.saturating_add(1);
                    (archive.id.clone(), false)
                }
                "spam" | "junk" => {
                    inb_junk_count = inb_junk_count.saturating_add(1);
                    (junk.id.clone(), false)
                }
                "trash" => {
                    inb_trash_count = inb_trash_count.saturating_add(1);
                    (trash.id.clone(), false)
                }
                _ => {
                    inb_inbox_count = inb_inbox_count.saturating_add(1);
                    (inbox.id.clone(), false)
                }
            };
            let local_thr_id = format!("resend_inb_thr_{}", thr.id);
            let placeholder_id = format!("resend_inb_placeholder_{}", thr.id);

            match state.db.get_thread(&local_thr_id).await? {
                None => {
                    page_updated_count += 1;
                    let placeholder = state.mail.resend.to_poolb_message_from_inbox_thread(
                        &inbox_selector,
                        thr,
                        &account.id,
                        &target_folder_id,
                    );
                    page_placeholders.push(placeholder);
                    if threads_to_hydrate.len() < MAX_THREAD_HYDRATIONS {
                        threads_to_hydrate.push((thr.id.clone(), target_folder_id, is_sent_folder));
                    }
                }
                Some(existing_thr) => {
                    let has_placeholder = state.db.get_message(&placeholder_id).await?.is_some();
                    let has_new_replies = thr.email_count > existing_thr.message_count;
                    if (has_placeholder || has_new_replies)
                        && threads_to_hydrate.len() < MAX_THREAD_HYDRATIONS
                    {
                        if has_new_replies {
                            page_updated_count += 1;
                        }
                        threads_to_hydrate.push((thr.id.clone(), target_folder_id, is_sent_folder));
                    }
                }
            }
        }

        if !page_placeholders.is_empty() {
            total_synced += u64::try_from(page_placeholders.len()).unwrap_or(0);
            let affected_folders: HashSet<String> = page_placeholders
                .iter()
                .map(|m| m.folder_id.clone())
                .collect();
            let thread_ids = state.db.upsert_messages(&page_placeholders).await?;
            for fid in affected_folders {
                let unread = state
                    .db
                    .count_local_unread(&account.id, Some(&fid))
                    .await
                    .unwrap_or(0);
                state.bus.emit(AppEvent::ThreadsDelta {
                    account_id: account.id.clone(),
                    folder_id: fid,
                    upserted_ids: thread_ids.clone(),
                    removed_ids: Vec::new(),
                    unread_count: unread,
                });
            }
        }

        if !page.has_more {
            inb_reached_end = true;
            break;
        }
        if inbox_backfilled && page_updated_count == 0 {
            break;
        }
        let Some(next_cursor) = last_id.filter(|s| !s.is_empty()) else {
            break;
        };
        if inb_cursor.as_deref() == Some(next_cursor.as_str()) {
            break;
        }
        inb_cursor = Some(next_cursor);
        tokio::time::sleep(Duration::from_millis(page.suggested_pace_ms.max(120))).await;
    }

    // Hydrate full HTML/text messages for the newest Resend Inbox threads
    for (resend_thr_id, folder_id, is_sent_folder) in threads_to_hydrate {
        let pace_ms = match state
            .mail
            .resend
            .list_inbox_thread_emails_with_pace(&api_key, &inbox_selector, &resend_thr_id)
            .await
        {
            Ok((inb_msgs, pace)) if !inb_msgs.is_empty() => {
                let mut converted = Vec::with_capacity(inb_msgs.len());
                for m in &inb_msgs {
                    if let Some(ref rfc) = m.message_id
                        && !rfc.trim().is_empty()
                    {
                        synced_rfc_ids.insert(rfc.trim().to_string());
                    }
                    let mut msg = state.mail.resend.to_poolb_message_from_inbox_message(
                        &resend_thr_id,
                        m,
                        &account.id,
                        &folder_id,
                        is_sent_folder,
                        &sanitize_opts,
                    );
                    if let Ok(Some(existing)) = state.db.get_message(&msg.id).await {
                        msg.is_read = existing.is_read || msg.is_read;
                        msg.is_starred = existing.is_starred;
                        msg.label_keys = existing.label_keys;
                        msg.folder_id = existing.folder_id;
                    }
                    converted.push(msg);
                }
                let placeholder_id = format!("resend_inb_placeholder_{resend_thr_id}");
                if let Ok(thread_ids) = state.db.upsert_messages(&converted).await {
                    let _ = state.db.delete_messages(&[placeholder_id]).await;
                    let unread = state
                        .db
                        .count_local_unread(&account.id, Some(&folder_id))
                        .await
                        .unwrap_or(0);
                    state.bus.emit(AppEvent::ThreadsDelta {
                        account_id: account.id.clone(),
                        folder_id: folder_id.clone(),
                        upserted_ids: thread_ids,
                        removed_ids: Vec::new(),
                        unread_count: unread,
                    });
                }
                pace
            }
            Ok((_, pace)) => pace,
            Err(PoolbError::RateLimited(_)) => break,
            Err(e) => {
                tracing::debug!("resend inbox thread hydration skipped {resend_thr_id}: {e}");
                250
            }
        };
        tokio::time::sleep(Duration::from_millis(pace_ms.max(120))).await;
    }

    // -----------------------------------------------------------------------
    // Phase B: Legacy Resend Receiving API (`/emails/receiving`) — for non-Inbox domains
    // -----------------------------------------------------------------------
    let mut inbox_cursor: Option<String> = None;
    let mut inbox_to_hydrate: Vec<String> = Vec::new();
    let mut rec_reached_end = false;
    let mut rec_forbidden = false;
    let mut inbox_seen_total = 0u32;

    for _page_idx in 0..MAX_RESEND_PAGES {
        let page = match state
            .mail
            .resend
            .list_received_emails_page(&api_key, RESEND_PAGE_SIZE, inbox_cursor.as_deref())
            .await
        {
            Ok(p) => p,
            Err(PoolbError::RateLimited(_)) => break,
            Err(e) => {
                if inb_found_any {
                    tracing::warn!("resend /emails/receiving skipped after inboxes sync: {e}");
                    break;
                }
                return Err(e);
            }
        };
        if page.forbidden {
            rec_forbidden = true;
        }
        if page.data.is_empty() {
            rec_reached_end = true;
            break;
        }
        let last_id = page.data.last().map(|m| m.id.clone());
        inbox_seen_total = inbox_seen_total.saturating_add(u32::try_from(page.data.len()).unwrap_or(0));

        let mut page_new_msgs = Vec::new();
        for item in &page.data {
            if item.id.trim().is_empty() {
                continue;
            }
            if let Some(ref rfc) = item.message_id
                && synced_rfc_ids.contains(rfc.trim())
            {
                continue;
            }
            let local_id = format!("resend_{}", item.id);
            let inb_msg_id = format!("resend_inb_msg_{}", item.id);
            if state.db.get_message(&inb_msg_id).await?.is_some() {
                continue;
            }
            match state.db.get_message(&local_id).await? {
                Some(existing) => {
                    if existing.sanitized_html.is_none()
                        && existing.plain_text.is_none()
                        && inbox_to_hydrate.len() < MAX_BODY_HYDRATIONS_PER_FOLDER
                    {
                        inbox_to_hydrate.push(item.id.clone());
                    }
                }
                None => {
                    let mut msg = state.mail.resend.to_poolb_message_from_summary(
                        item,
                        &account.id,
                        &inbox.id,
                        false,
                        &sanitize_opts,
                    );
                    if !inbox_backfilled && msg.date < account.created_at {
                        msg.is_read = true;
                    }
                    if msg.sanitized_html.is_none()
                        && msg.plain_text.is_none()
                        && inbox_to_hydrate.len() < MAX_BODY_HYDRATIONS_PER_FOLDER
                    {
                        inbox_to_hydrate.push(item.id.clone());
                    }
                    page_new_msgs.push(msg);
                }
            }
        }

        let new_in_page = page_new_msgs.len();
        if !page_new_msgs.is_empty() {
            total_synced += u64::try_from(new_in_page).unwrap_or(0);
            let thread_ids = state.db.upsert_messages(&page_new_msgs).await?;
            inbox.unread_count = state
                .db
                .count_local_unread(&account.id, Some(&inbox.id))
                .await
                .unwrap_or(0);
            inbox.total_count = inbox.total_count.max(inbox_seen_total);
            state.db.upsert_folder(&inbox).await?;
            state.bus.emit(AppEvent::ThreadsDelta {
                account_id: account.id.clone(),
                folder_id: inbox.id.clone(),
                upserted_ids: thread_ids,
                removed_ids: Vec::new(),
                unread_count: inbox.unread_count,
            });
        }

        if !page.has_more {
            rec_reached_end = true;
            break;
        }
        if (inbox_backfilled || inb_found_any) && new_in_page == 0 {
            rec_reached_end = true;
            break;
        }
        let Some(next_cursor) = last_id.filter(|s| !s.is_empty()) else {
            break;
        };
        if inbox_cursor.as_deref() == Some(next_cursor.as_str()) {
            break;
        }
        inbox_cursor = Some(next_cursor);
        tokio::time::sleep(Duration::from_millis(page.suggested_pace_ms.max(120))).await;
    }

    if (inb_reached_end && rec_reached_end) && !inbox_backfilled && (inb_found_any || inbox_seen_total > 0) {
        inbox.delta_link = Some(BACKFILL_MARKER.to_string());
    }
    inbox.unread_count = state
        .db
        .count_local_unread(&account.id, Some(&inbox.id))
        .await
        .unwrap_or(0);
    inbox.total_count = inbox.total_count.max(inb_inbox_count.saturating_add(inbox_seen_total));
    archive.unread_count = state
        .db
        .count_local_unread(&account.id, Some(&archive.id))
        .await
        .unwrap_or(0);
    archive.total_count = archive.total_count.max(inb_archive_count);
    junk.unread_count = state
        .db
        .count_local_unread(&account.id, Some(&junk.id))
        .await
        .unwrap_or(0);
    junk.total_count = junk.total_count.max(inb_junk_count);
    trash.unread_count = state
        .db
        .count_local_unread(&account.id, Some(&trash.id))
        .await
        .unwrap_or(0);
    trash.total_count = trash.total_count.max(inb_trash_count);
    for f in [&inbox, &archive, &junk, &trash] {
        state.db.upsert_folder(f).await?;
    }

    // -----------------------------------------------------------------------
    // Phase C: Transactional Sent Emails API (`GET /emails?limit=100&after=...`)
    // -----------------------------------------------------------------------
    let sent_backfilled = sent.delta_link.as_deref() == Some(BACKFILL_MARKER);
    let mut sent_cursor: Option<String> = None;
    let mut sent_to_hydrate: Vec<String> = Vec::new();
    let mut sent_reached_end = false;
    let mut sent_forbidden = false;
    let mut sent_seen_total = 0u32;

    for _page_idx in 0..MAX_RESEND_PAGES {
        let page = match state
            .mail
            .resend
            .list_sent_emails_page(&api_key, RESEND_PAGE_SIZE, sent_cursor.as_deref())
            .await
        {
            Ok(p) => p,
            Err(PoolbError::RateLimited(_)) => break,
            Err(e) => {
                if inb_found_any {
                    tracing::warn!("resend /emails skipped after inboxes sync: {e}");
                    break;
                }
                return Err(e);
            }
        };
        if page.forbidden {
            sent_forbidden = true;
        }
        if page.data.is_empty() {
            sent_reached_end = true;
            break;
        }
        let last_id = page.data.last().map(|m| m.id.clone());
        sent_seen_total = sent_seen_total.saturating_add(u32::try_from(page.data.len()).unwrap_or(0));

        let mut page_new_msgs = Vec::new();
        for item in &page.data {
            if item.id.trim().is_empty() {
                continue;
            }
            if let Some(ref rfc) = item.message_id
                && synced_rfc_ids.contains(rfc.trim())
            {
                continue;
            }
            let local_id = format!("resend_{}", item.id);
            let inb_msg_id = format!("resend_inb_msg_{}", item.id);
            if state.db.get_message(&inb_msg_id).await?.is_some() {
                continue;
            }
            match state.db.get_message(&local_id).await? {
                Some(existing) => {
                    if existing.sanitized_html.is_none()
                        && existing.plain_text.is_none()
                        && sent_to_hydrate.len() < MAX_BODY_HYDRATIONS_PER_FOLDER
                    {
                        sent_to_hydrate.push(item.id.clone());
                    }
                }
                None => {
                    let msg = state.mail.resend.to_poolb_message_from_summary(
                        item,
                        &account.id,
                        &sent.id,
                        true,
                        &sanitize_opts,
                    );
                    if msg.sanitized_html.is_none()
                        && msg.plain_text.is_none()
                        && sent_to_hydrate.len() < MAX_BODY_HYDRATIONS_PER_FOLDER
                    {
                        sent_to_hydrate.push(item.id.clone());
                    }
                    page_new_msgs.push(msg);
                }
            }
        }

        let new_in_page = page_new_msgs.len();
        if !page_new_msgs.is_empty() {
            total_synced += u64::try_from(new_in_page).unwrap_or(0);
            let thread_ids = state.db.upsert_messages(&page_new_msgs).await?;
            sent.total_count = sent.total_count.max(sent_seen_total);
            state.db.upsert_folder(&sent).await?;
            state.bus.emit(AppEvent::ThreadsDelta {
                account_id: account.id.clone(),
                folder_id: sent.id.clone(),
                upserted_ids: thread_ids,
                removed_ids: Vec::new(),
                unread_count: 0,
            });
        }

        if !page.has_more {
            sent_reached_end = true;
            break;
        }
        if sent_backfilled && new_in_page == 0 {
            break;
        }
        let Some(next_cursor) = last_id.filter(|s| !s.is_empty()) else {
            break;
        };
        if sent_cursor.as_deref() == Some(next_cursor.as_str()) {
            break;
        }
        sent_cursor = Some(next_cursor);
        tokio::time::sleep(Duration::from_millis(page.suggested_pace_ms.max(120))).await;
    }

    if sent_reached_end && !sent_backfilled && (inb_sent_count > 0 || sent_seen_total > 0) {
        sent.delta_link = Some(BACKFILL_MARKER.to_string());
    }
    sent.total_count = sent.total_count.max(inb_sent_count.saturating_add(sent_seen_total));
    state.db.upsert_folder(&sent).await?;
    state.bus.emit(AppEvent::FoldersChanged {
        account_id: account.id.clone(),
    });

    // Hydrate full HTML/text bodies for legacy Receiving & transactional Sent messages
    hydrate_resend_bodies(state, account, &api_key, &inbox, &inbox_to_hydrate, false, &sanitize_opts).await;
    hydrate_resend_bodies(state, account, &api_key, &sent, &sent_to_hydrate, true, &sanitize_opts).await;

    inbox.unread_count = state
        .db
        .count_local_unread(&account.id, Some(&inbox.id))
        .await
        .unwrap_or(inbox.unread_count);
    state.db.upsert_folder(&inbox).await?;
    state.bus.emit(AppEvent::FoldersChanged {
        account_id: account.id.clone(),
    });

    if inb_forbidden && rec_forbidden && sent_forbidden && total_synced == 0 {
        return Err(PoolbError::Unauthorized(
            "This Resend API key is sending-only (HTTP 403). Create a Full Access key in Resend → API Keys to sync Inbox and Sent emails.".to_string(),
        ));
    }
    Ok((total_synced, Some(inbox.unread_count)))
}

async fn hydrate_resend_bodies(
    state: &AppState,
    account: &MailAccount,
    api_key: &secrecy::SecretString,
    folder: &Folder,
    remote_ids: &[String],
    is_sent_folder: bool,
    sanitize_opts: &SanitizeOptions,
) {
    let mut batch = Vec::new();
    for remote_id in remote_ids {
        let local_id = format!("resend_{remote_id}");
        let Ok(Some(existing)) = state.db.get_message(&local_id).await else {
            continue;
        };
        if existing.sanitized_html.is_some() || existing.plain_text.is_some() {
            continue;
        }
        let fetched = if is_sent_folder {
            state.mail.resend.get_sent_email(api_key, remote_id).await
        } else {
            state.mail.resend.get_received_email(api_key, remote_id).await
        };
        match fetched {
            Ok(detail) => {
                let mut msg = state.mail.resend.to_poolb_message(
                    &detail,
                    &account.id,
                    &existing.folder_id,
                    is_sent_folder,
                    sanitize_opts,
                );
                // Preserve user's local flags, labels, and folder placement.
                msg.is_read = existing.is_read;
                msg.is_starred = existing.is_starred;
                msg.label_keys = existing.label_keys;
                batch.push(msg);
                if batch.len() >= 5 {
                    if let Ok(thread_ids) = state.db.upsert_messages(&batch).await {
                        state.bus.emit(AppEvent::ThreadsDelta {
                            account_id: account.id.clone(),
                            folder_id: folder.id.clone(),
                            upserted_ids: thread_ids,
                            removed_ids: Vec::new(),
                            unread_count: folder.unread_count,
                        });
                    }
                    batch.clear();
                }
            }
            Err(PoolbError::RateLimited(_)) => {
                tracing::debug!("resend body hydration pausing on rate limit; remaining bodies will hydrate on click or next sync");
                break;
            }
            Err(e) => {
                tracing::debug!("resend body hydration skipped {remote_id}: {e}");
            }
        }
        tokio::time::sleep(Duration::from_millis(220)).await;
    }
    if !batch.is_empty()
        && let Ok(thread_ids) = state.db.upsert_messages(&batch).await
    {
        state.bus.emit(AppEvent::ThreadsDelta {
            account_id: account.id.clone(),
            folder_id: folder.id.clone(),
            upserted_ids: thread_ids,
            removed_ids: Vec::new(),
            unread_count: folder.unread_count,
        });
    }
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
            // Self-healing incremental sync: if local folder is empty despite non-zero uid_next,
            // force initial fetch; otherwise loop up to 4 passes whenever >INCREMENTAL_BATCH
            // messages arrived so not a single new Gmail/IMAP email is ever dropped!
            let (_min_uid, _max_uid, local_cnt) = state
                .db
                .folder_uid_bounds(&account.id, &inbox.id)
                .await
                .unwrap_or((None, None, 0));
            if local_cnt == 0 && inbox.uid_next > 1 {
                inbox.uid_next = 0;
            }

            let mut last_exists = inbox.total_count;
            for _pass in 0..4 {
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
                if delta.full_resync_required {
                    let _ = state.db.clear_folder_messages(&account.id, &inbox.id).await;
                }
                let (c, _new_unread) = ingest_fetched_batch(
                    state,
                    account,
                    &inbox,
                    &delta.messages,
                    delta.unseen,
                    delta.full_resync_required,
                )
                .await?;
                total_synced += c;

                if !delta.flag_updates.is_empty() {
                    let updates: Vec<(u32, bool, bool, bool)> = delta
                        .flag_updates
                        .iter()
                        .map(|u| (u.uid, u.is_read, u.is_starred, u.is_answered))
                        .collect();
                    if let Ok(changed_threads) = state
                        .db
                        .apply_imap_flag_updates(&account.id, &inbox.id, &updates)
                        .await
                        && !changed_threads.is_empty()
                    {
                        let local_u = state
                            .db
                            .count_local_unread(&account.id, Some(&inbox.id))
                            .await
                            .unwrap_or(0);
                        state.bus.emit(AppEvent::ThreadsDelta {
                            account_id: account.id.clone(),
                            folder_id: inbox.id.clone(),
                            upserted_ids: changed_threads,
                            removed_ids: Vec::new(),
                            unread_count: local_u,
                        });
                    }
                }

                inbox.uid_validity = delta.uid_validity;
                inbox.uid_next = delta.uid_next;
                inbox.highest_modseq = delta.highest_modseq;
                last_exists = delta.exists;
                inbox.total_count = delta.exists;
                if !delta.has_more_new {
                    break;
                }
            }
            let exact_unread = state
                .db
                .count_local_unread(&account.id, Some(&inbox.id))
                .await
                .unwrap_or(inbox.unread_count);
            inbox.unread_count = exact_unread;
            inbox.total_count = last_exists;
            inbox_unread = Some(exact_unread);
            state.db.upsert_folder(&inbox).await?;
        }
    }

    // Stage 3: sync key secondary folders (Sent, Drafts, Archive, Junk, Trash, Starred)
    let secondary_roles = [
        MailboxRole::Sent,
        MailboxRole::Drafts,
        MailboxRole::Archive,
        MailboxRole::Junk,
        MailboxRole::Trash,
        MailboxRole::Flagged,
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
                if delta.full_resync_required {
                    let _ = state.db.clear_folder_messages(&account.id, &folder.id).await;
                }
                if let Ok((c, _u)) = ingest_fetched_batch(
                    state,
                    account,
                    &folder,
                    &delta.messages,
                    delta.unseen,
                    sec_initial || delta.full_resync_required,
                )
                .await
                {
                    total_synced += c;
                }
                if !delta.flag_updates.is_empty() {
                    let updates: Vec<(u32, bool, bool, bool)> = delta
                        .flag_updates
                        .iter()
                        .map(|u| (u.uid, u.is_read, u.is_starred, u.is_answered))
                        .collect();
                    let _ = state
                        .db
                        .apply_imap_flag_updates(&account.id, &folder.id, &updates)
                        .await;
                }
                folder.uid_validity = delta.uid_validity;
                folder.uid_next = delta.uid_next;
                folder.highest_modseq = delta.highest_modseq;
                folder.total_count = delta.exists;
                folder.unread_count = state
                    .db
                    .count_local_unread(&account.id, Some(&folder.id))
                    .await
                    .unwrap_or(0);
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

/// Fetches older historical messages directly from the remote server (IMAP/Gmail, Resend, or
/// Microsoft Graph) when the user clicks "Load older messages" past what's cached locally.
/// Returns `(fetched_count, has_more_on_server)`.
pub async fn fetch_older_folder_messages(
    state: Arc<AppState>,
    account_id: Option<String>,
    folder_id: Option<String>,
    mailbox_role: Option<MailboxRole>,
    count: usize,
) -> PoolbResult<(u64, bool)> {
    let target_count = count.clamp(10, 100);
    let accounts = state.db.list_accounts().await?;
    let targets: Vec<MailAccount> = accounts
        .into_iter()
        .filter(|a| a.enabled && account_id.as_ref().is_none_or(|id| *id == a.id))
        .collect();

    let mut total_fetched = 0u64;
    let mut any_more = false;

    for account in targets {
        let folders = state.db.list_folders(Some(&account.id)).await?;
        let folder = if let Some(ref fid) = folder_id {
            folders.into_iter().find(|f| f.id == *fid)
        } else {
            let role = mailbox_role.unwrap_or(MailboxRole::Inbox);
            folders
                .iter()
                .find(|f| f.role == role && f.is_selectable)
                .or_else(|| {
                    if role == MailboxRole::Archive {
                        folders
                            .iter()
                            .find(|f| f.role == MailboxRole::All && f.is_selectable)
                    } else {
                        None
                    }
                })
                .cloned()
        };
        let Some(folder) = folder else {
            continue;
        };

        if account.provider == MailProvider::Resend {
            // Re-run Resend sync if backfill hadn't completed yet.
            if folder.delta_link.is_none() {
                sync_single_account(Arc::clone(&state), account).await;
            }
            continue;
        }
        if account.use_graph {
            sync_single_account(Arc::clone(&state), account).await;
            continue;
        }
        if account.imap_host.trim().is_empty() {
            continue;
        }

        let (min_uid, _max_uid, local_cnt) = state
            .db
            .folder_uid_bounds(&account.id, &folder.id)
            .await
            .unwrap_or((None, None, 0));

        let auth = match auth_for(&state, &account).await {
            Ok(a) => a,
            Err(e) => {
                tracing::warn!("fetch_older auth failed for {}: {e}", account.email);
                continue;
            }
        };
        let mut client = match ImapClient::connect(
            &account.imap_host,
            account.imap_port,
            account.imap_tls,
            &auth,
        )
        .await
        {
            Ok(c) => c,
            Err(e) => {
                tracing::warn!("fetch_older IMAP connect failed for {}: {e}", account.email);
                continue;
            }
        };

        let fetched = if let Some(oldest_uid) = min_uid {
            client
                .fetch_older_before_uid(&folder.path, oldest_uid, target_count, true)
                .await
                .unwrap_or_default()
        } else {
            client
                .fetch_recent_window(&folder.path, local_cnt, target_count, true)
                .await
                .map(|r| r.messages)
                .unwrap_or_default()
        };

        let batch_len = fetched.len();
        if batch_len > 0 {
            let (ingested, _) =
                ingest_fetched_batch(&state, &account, &folder, &fetched, None, true).await?;
            total_fetched += ingested;
        }
        if batch_len >= target_count {
            any_more = true;
        } else if let Some(new_min) = fetched.iter().map(|m| m.uid).min()
            && new_min > 1
            && u64::from(local_cnt) + total_fetched < u64::from(folder.total_count)
        {
            any_more = true;
        }
        let _ = tokio::time::timeout(Duration::from_secs(3), client.logout()).await;
    }

    Ok((total_fetched, any_more))
}

/// Best-effort remote synchronization of local user actions (`MarkRead`, `MarkUnread`, `Star`,
/// `Unstar`, `Archive`, `Trash`, `MarkJunk`, `NotJunk`, `Move`, `DeletePermanently`) back to
/// IMAP, Microsoft Graph, or Resend Inboxes so changes persist across all devices.
pub async fn mirror_remote_batch_action(
    state: Arc<AppState>,
    action: MailBatchActionKind,
    messages: Vec<Message>,
    target_folder_id: Option<String>,
) {
    use MailBatchActionKind as K;
    if messages.is_empty() {
        return;
    }

    let mut by_account: HashMap<String, Vec<Message>> = HashMap::new();
    for m in messages {
        by_account.entry(m.account_id.clone()).or_default().push(m);
    }

    for (account_id, acc_msgs) in by_account {
        let Ok(Some(account)) = state.db.get_account(&account_id).await else {
            continue;
        };
        let folders = state.db.list_folders(Some(&account_id)).await.unwrap_or_default();

        if account.provider == MailProvider::Resend {
            let Ok(Some(api_key)) = state
                .vault
                .get_secret(&SecretScope::MailPassword, &account.id)
                .await
            else {
                continue;
            };
            let mut seen_threads: HashSet<String> = HashSet::new();
            for m in &acc_msgs {
                let Some(tid) = m.thread_id.strip_prefix("resend_inb_thr_") else {
                    continue;
                };
                if !seen_threads.insert(tid.to_string()) {
                    continue;
                }
                let selector = account.email.trim();
                match action {
                    K::MarkRead => {
                        let _ = state
                            .mail
                            .resend
                            .update_inbox_thread(&api_key, selector, tid, Some(true), None)
                            .await;
                    }
                    K::MarkUnread => {
                        let _ = state
                            .mail
                            .resend
                            .update_inbox_thread(&api_key, selector, tid, Some(false), None)
                            .await;
                    }
                    K::Archive => {
                        let _ = state
                            .mail
                            .resend
                            .update_inbox_thread(&api_key, selector, tid, None, Some("archive"))
                            .await;
                    }
                    K::Trash => {
                        let _ = state
                            .mail
                            .resend
                            .update_inbox_thread(&api_key, selector, tid, None, Some("trash"))
                            .await;
                    }
                    K::MarkJunk => {
                        let _ = state
                            .mail
                            .resend
                            .update_inbox_thread(&api_key, selector, tid, None, Some("spam"))
                            .await;
                    }
                    K::NotJunk => {
                        let _ = state
                            .mail
                            .resend
                            .update_inbox_thread(&api_key, selector, tid, None, Some("inbox"))
                            .await;
                    }
                    K::DeletePermanently => {
                        let _ = state
                            .mail
                            .resend
                            .delete_inbox_thread(&api_key, selector, tid)
                            .await;
                    }
                    _ => {}
                }
            }
            continue;
        }

        if account.use_graph {
            let Ok(token) = state.mail.oauth.get_valid_access_token(&account.id).await else {
                continue;
            };
            let dest_path = resolve_remote_target_path(&folders, action, target_folder_id.as_deref());
            for m in &acc_msgs {
                let Some(ref remote_id) = m.remote_id else {
                    continue;
                };
                match action {
                    K::MarkRead => {
                        let _ = state
                            .mail
                            .graph
                            .update_message_flags(&token, remote_id, Some(true), None)
                            .await;
                    }
                    K::MarkUnread => {
                        let _ = state
                            .mail
                            .graph
                            .update_message_flags(&token, remote_id, Some(false), None)
                            .await;
                    }
                    K::Star => {
                        let _ = state
                            .mail
                            .graph
                            .update_message_flags(&token, remote_id, None, Some(true))
                            .await;
                    }
                    K::Unstar => {
                        let _ = state
                            .mail
                            .graph
                            .update_message_flags(&token, remote_id, None, Some(false))
                            .await;
                    }
                    K::Archive | K::Trash | K::MarkJunk | K::NotJunk | K::Move => {
                        if let Some(ref dest) = dest_path {
                            let _ = state.mail.graph.move_message(&token, remote_id, dest).await;
                        }
                    }
                    K::DeletePermanently => {
                        let _ = state.mail.graph.delete_message(&token, remote_id).await;
                    }
                    _ => {}
                }
            }
            continue;
        }

        if account.imap_host.trim().is_empty() {
            continue;
        }
        let Ok(auth) = auth_for(&state, &account).await else {
            continue;
        };
        let Ok(mut client) = ImapClient::connect(
            &account.imap_host,
            account.imap_port,
            account.imap_tls,
            &auth,
        )
        .await
        else {
            continue;
        };

        // Group UIDs by their source folder path before moving/flagging.
        let mut by_folder: HashMap<String, Vec<u32>> = HashMap::new();
        for m in &acc_msgs {
            if m.uid == 0 {
                continue;
            }
            let Ok(uid) = u32::try_from(m.uid) else {
                continue;
            };
            if let Some(src_folder) = folders.iter().find(|f| f.id == m.folder_id) {
                by_folder.entry(src_folder.path.clone()).or_default().push(uid);
            }
        }

        let dest_path = resolve_remote_target_path(&folders, action, target_folder_id.as_deref());
        for (src_path, uids) in by_folder {
            match action {
                K::MarkRead => {
                    let _ = client.update_flags(&src_path, &uids, &["\\Seen"], &[]).await;
                }
                K::MarkUnread => {
                    let _ = client.update_flags(&src_path, &uids, &[], &["\\Seen"]).await;
                }
                K::Star => {
                    let _ = client.update_flags(&src_path, &uids, &["\\Flagged"], &[]).await;
                }
                K::Unstar => {
                    let _ = client.update_flags(&src_path, &uids, &[], &["\\Flagged"]).await;
                }
                K::Archive | K::Trash | K::MarkJunk | K::NotJunk | K::Move => {
                    if let Some(ref dest) = dest_path
                        && *dest != src_path
                    {
                        if client.move_uids(&src_path, &uids, dest).await.is_err()
                            && account.provider == MailProvider::Gmail
                            && action == K::Archive
                        {
                            // On Gmail IMAP, removing a UID from INBOX removes the Inbox label
                            // while keeping the message safely archived in [Gmail]/All Mail.
                            let _ = client.delete_uids(&src_path, &uids).await;
                        }
                    }
                }
                K::DeletePermanently => {
                    let _ = client.delete_uids(&src_path, &uids).await;
                }
                _ => {}
            }
        }
        let _ = tokio::time::timeout(Duration::from_secs(3), client.logout()).await;
    }
}

fn resolve_remote_target_path(
    folders: &[Folder],
    action: MailBatchActionKind,
    explicit_folder_id: Option<&str>,
) -> Option<String> {
    use MailBatchActionKind as K;
    if action == K::Move {
        return explicit_folder_id
            .and_then(|fid| folders.iter().find(|f| f.id == fid))
            .map(|f| f.path.clone());
    }
    let role = match action {
        K::Archive => MailboxRole::Archive,
        K::Trash => MailboxRole::Trash,
        K::MarkJunk => MailboxRole::Junk,
        K::NotJunk => MailboxRole::Inbox,
        _ => return None,
    };
    folders
        .iter()
        .find(|f| f.role == role && f.is_selectable)
        .or_else(|| {
            if action == K::Archive {
                folders
                    .iter()
                    .find(|f| f.role == MailboxRole::All && f.is_selectable)
            } else {
                None
            }
        })
        .map(|f| f.path.clone())
}

async fn ingest_fetched_batch(
    state: &AppState,
    account: &MailAccount,
    folder: &Folder,
    fetched_list: &[ImapFetchedMessage],
    _unseen: Option<u32>,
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
        let local_unread = state
            .db
            .count_local_unread(&account.id, Some(&folder.id))
            .await
            .unwrap_or(batch_unread);
        state.bus.emit(AppEvent::ThreadsDelta {
            account_id: account.id.clone(),
            folder_id: folder.id.clone(),
            upserted_ids: thread_ids,
            removed_ids: Vec::new(),
            unread_count: local_unread,
        });
    }
    Ok((count, batch_unread))
}
