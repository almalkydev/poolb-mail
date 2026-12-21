//! End-to-end integration tests for `poolb-ai` using real local mock Axum SSE servers
//! and in-memory `poolb-core` trait stores (zero external network calls).

use std::collections::BTreeMap;
use std::net::{Ipv4Addr, SocketAddr};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use async_trait::async_trait;
use axum::Router;
use axum::extract::State;
use axum::http::{HeaderMap, StatusCode};
use axum::response::IntoResponse;
use axum::routing::{get, post};
use secrecy::SecretString;
use serde_json::{Value, json};
use tokio::net::TcpListener;
use tokio_util::sync::CancellationToken;

use poolb_ai::providers::{LlmMessage, LlmRequest, LlmRouter, LlmToolDefinition, RouterTimeouts};
use poolb_ai::{AiEngine, AiEngineDeps};
use poolb_core::ipc::{
    AiApprovalDecisionRequest, AiChatSendRequest, AiSuggestRepliesRequest, TranslateMessageRequest,
};
use poolb_core::{
    AccountId, AccountNotificationMode, AccountStore, AccountSyncState, AiChatScope,
    AiChatSession, AiProviderKind, AppEvent, AppSettings, AuthMode, Calendar, CalendarEvent,
    CalendarId, CalendarStore, ChatSessionId, Draft, DraftId, EmailAddress, EventId, Folder,
    FolderId, InMemoryEventBus, InMemorySecretVault, LabelKey, MailAccount, MailCategory,
    MailLabel, MailProvider, MailSearchQuery, MailStore, MailboxRole, MemoryEntry, MemoryStore,
    Message, MessageFlagUpdate, MessageId, OutboxEntry, OutboxId, PageResponse, PoolbResult,
    RsvpStatus, SearchFolder, SecretScope, SecretVault, SettingsStore, SnoozedMessage,
    StorageStats, Thread, ThreadId, ThreadListQuery, TimestampMs, TlsMode, TransferJob,
    TranslationEngine, Workspace, WorkspaceId, WritingStyleProfile, now_ms,
};

// ---------------------------------------------------------------------------
// Minimal In-Memory Store Mocks for `poolb-core` Ports
// ---------------------------------------------------------------------------

#[derive(Default)]
struct MockMailStore {
    folders: Mutex<Vec<Folder>>,
    threads: Mutex<Vec<Thread>>,
    messages: Mutex<Vec<Message>>,
    drafts: Mutex<Vec<Draft>>,
    outbox: Mutex<Vec<OutboxEntry>>,
    snoozed: Mutex<Vec<SnoozedMessage>>,
    labels: Mutex<Vec<MailLabel>>,
}

#[async_trait]
impl MailStore for MockMailStore {
    async fn list_folders(&self, account_id: Option<&AccountId>) -> PoolbResult<Vec<Folder>> {
        let g = self.folders.lock().unwrap();
        Ok(g.iter()
            .filter(|f| account_id.is_none_or(|a| &f.account_id == a))
            .cloned()
            .collect())
    }
    async fn upsert_folder(&self, folder: &Folder) -> PoolbResult<()> {
        self.folders.lock().unwrap().push(folder.clone());
        Ok(())
    }
    async fn delete_folder(&self, folder_id: &FolderId) -> PoolbResult<()> {
        self.folders.lock().unwrap().retain(|f| &f.id != folder_id);
        Ok(())
    }
    async fn list_threads(&self, query: &ThreadListQuery) -> PoolbResult<PageResponse<Thread>> {
        let g = self.threads.lock().unwrap();
        let items: Vec<Thread> = g
            .iter()
            .filter(|t| {
                query
                    .account_ids
                    .as_ref()
                    .is_none_or(|ids| ids.contains(&t.account_id))
            })
            .take(query.limit.max(20) as usize)
            .cloned()
            .collect();
        Ok(PageResponse {
            total_estimate: Some(items.len() as u64),
            items,
            next_cursor: None,
        })
    }
    async fn get_thread(&self, thread_id: &ThreadId) -> PoolbResult<Option<Thread>> {
        Ok(self
            .threads
            .lock()
            .unwrap()
            .iter()
            .find(|t| &t.id == thread_id)
            .cloned())
    }
    async fn get_thread_messages(&self, thread_id: &ThreadId) -> PoolbResult<Vec<Message>> {
        Ok(self
            .messages
            .lock()
            .unwrap()
            .iter()
            .filter(|m| &m.thread_id == thread_id)
            .cloned()
            .collect())
    }
    async fn get_message(&self, message_id: &MessageId) -> PoolbResult<Option<Message>> {
        Ok(self
            .messages
            .lock()
            .unwrap()
            .iter()
            .find(|m| &m.id == message_id)
            .cloned())
    }
    async fn upsert_messages(&self, messages: &[Message]) -> PoolbResult<Vec<ThreadId>> {
        let mut g = self.messages.lock().unwrap();
        let mut tids = Vec::new();
        for m in messages {
            g.retain(|x| x.id != m.id);
            g.push(m.clone());
            tids.push(m.thread_id.clone());
        }
        Ok(tids)
    }
    async fn delete_messages(&self, message_ids: &[MessageId]) -> PoolbResult<()> {
        self.messages
            .lock()
            .unwrap()
            .retain(|m| !message_ids.contains(&m.id));
        Ok(())
    }
    async fn update_message_flags(&self, update: &MessageFlagUpdate) -> PoolbResult<()> {
        let mut g = self.messages.lock().unwrap();
        for m in g.iter_mut() {
            if update.message_ids.contains(&m.id) {
                if let Some(r) = update.is_read {
                    m.is_read = r;
                }
                if let Some(s) = update.is_starred {
                    m.is_starred = s;
                }
            }
        }
        Ok(())
    }
    async fn move_messages_local(
        &self,
        message_ids: &[MessageId],
        target_folder_id: &FolderId,
    ) -> PoolbResult<()> {
        let mut g = self.messages.lock().unwrap();
        for m in g.iter_mut() {
            if message_ids.contains(&m.id) {
                m.folder_id = target_folder_id.clone();
            }
        }
        Ok(())
    }
    async fn set_message_labels(
        &self,
        message_ids: &[MessageId],
        add: &[LabelKey],
        remove: &[LabelKey],
    ) -> PoolbResult<()> {
        let mut g = self.messages.lock().unwrap();
        for m in g.iter_mut() {
            if message_ids.contains(&m.id) {
                m.label_keys.retain(|k| !remove.contains(k));
                for a in add {
                    if !m.label_keys.contains(a) {
                        m.label_keys.push(a.clone());
                    }
                }
            }
        }
        Ok(())
    }
    async fn set_message_triage_group(
        &self,
        message_id: &MessageId,
        group_id: Option<&str>,
    ) -> PoolbResult<()> {
        if let Some(m) = self
            .messages
            .lock()
            .unwrap()
            .iter_mut()
            .find(|m| &m.id == message_id)
        {
            m.triage_group = group_id.map(ToString::to_string);
        }
        Ok(())
    }
    async fn set_message_ai_summary(
        &self,
        message_id: &MessageId,
        summary: &str,
    ) -> PoolbResult<()> {
        if let Some(m) = self
            .messages
            .lock()
            .unwrap()
            .iter_mut()
            .find(|m| &m.id == message_id)
        {
            m.ai_summary = Some(summary.to_string());
        }
        Ok(())
    }
    async fn search_messages(&self, query: &MailSearchQuery) -> PoolbResult<PageResponse<Thread>> {
        let g = self.threads.lock().unwrap();
        let needle = query.raw_query.to_ascii_lowercase();
        let items: Vec<Thread> = g
            .iter()
            .filter(|t| {
                needle.is_empty()
                    || t.subject.to_ascii_lowercase().contains(&needle)
                    || t.snippet.to_ascii_lowercase().contains(&needle)
            })
            .cloned()
            .collect();
        Ok(PageResponse {
            total_estimate: Some(items.len() as u64),
            items,
            next_cursor: None,
        })
    }
    async fn list_labels(&self) -> PoolbResult<Vec<MailLabel>> {
        Ok(self.labels.lock().unwrap().clone())
    }
    async fn upsert_label(&self, label: &MailLabel) -> PoolbResult<()> {
        self.labels.lock().unwrap().push(label.clone());
        Ok(())
    }
    async fn delete_label(&self, key: &LabelKey) -> PoolbResult<()> {
        self.labels.lock().unwrap().retain(|l| &l.key != key);
        Ok(())
    }
    async fn list_search_folders(&self) -> PoolbResult<Vec<SearchFolder>> {
        Ok(vec![])
    }
    async fn upsert_search_folder(&self, _folder: &SearchFolder) -> PoolbResult<()> {
        Ok(())
    }
    async fn delete_search_folder(&self, _id: &str) -> PoolbResult<()> {
        Ok(())
    }
    async fn list_drafts(&self, _account_id: Option<&AccountId>) -> PoolbResult<Vec<Draft>> {
        Ok(self.drafts.lock().unwrap().clone())
    }
    async fn get_draft(&self, draft_id: &DraftId) -> PoolbResult<Option<Draft>> {
        Ok(self
            .drafts
            .lock()
            .unwrap()
            .iter()
            .find(|d| &d.id == draft_id)
            .cloned())
    }
    async fn upsert_draft(&self, draft: &Draft) -> PoolbResult<()> {
        let mut g = self.drafts.lock().unwrap();
        g.retain(|d| d.id != draft.id);
        g.push(draft.clone());
        Ok(())
    }
    async fn delete_draft(&self, draft_id: &DraftId) -> PoolbResult<()> {
        self.drafts.lock().unwrap().retain(|d| &d.id != draft_id);
        Ok(())
    }
    async fn list_outbox(&self) -> PoolbResult<Vec<OutboxEntry>> {
        Ok(self.outbox.lock().unwrap().clone())
    }
    async fn get_outbox_entry(&self, id: &OutboxId) -> PoolbResult<Option<OutboxEntry>> {
        Ok(self
            .outbox
            .lock()
            .unwrap()
            .iter()
            .find(|e| &e.id == id)
            .cloned())
    }
    async fn upsert_outbox_entry(&self, entry: &OutboxEntry) -> PoolbResult<()> {
        let mut g = self.outbox.lock().unwrap();
        g.retain(|e| e.id != entry.id);
        g.push(entry.clone());
        Ok(())
    }
    async fn delete_outbox_entry(&self, id: &OutboxId) -> PoolbResult<()> {
        self.outbox.lock().unwrap().retain(|e| &e.id != id);
        Ok(())
    }
    async fn list_due_outbox_entries(&self, _now: TimestampMs) -> PoolbResult<Vec<OutboxEntry>> {
        Ok(vec![])
    }
    async fn list_snoozed(&self) -> PoolbResult<Vec<SnoozedMessage>> {
        Ok(self.snoozed.lock().unwrap().clone())
    }
    async fn upsert_snoozed(&self, item: &SnoozedMessage) -> PoolbResult<()> {
        self.snoozed.lock().unwrap().push(item.clone());
        Ok(())
    }
    async fn delete_snoozed(&self, id: &str) -> PoolbResult<()> {
        self.snoozed.lock().unwrap().retain(|s| s.id != id);
        Ok(())
    }
    async fn list_due_snoozed(&self, _now: TimestampMs) -> PoolbResult<Vec<SnoozedMessage>> {
        Ok(vec![])
    }
    async fn list_transfer_jobs(&self) -> PoolbResult<Vec<TransferJob>> {
        Ok(vec![])
    }
    async fn upsert_transfer_job(&self, _job: &TransferJob) -> PoolbResult<()> {
        Ok(())
    }
    async fn delete_transfer_job(&self, _id: &str) -> PoolbResult<()> {
        Ok(())
    }
    async fn put_blob(&self, _bytes: &[u8], _compress: bool) -> PoolbResult<String> {
        Ok(String::new())
    }
    async fn get_blob(&self, _blake3_hash: &str) -> PoolbResult<Option<Vec<u8>>> {
        Ok(None)
    }
    async fn storage_stats(&self) -> PoolbResult<StorageStats> {
        Ok(StorageStats::default())
    }
    async fn clear_cached_bodies(&self, _account_id: Option<&AccountId>) -> PoolbResult<u64> {
        Ok(0)
    }
}

#[derive(Default)]
struct MockAccountStore {
    accounts: Mutex<Vec<MailAccount>>,
    workspaces: Mutex<Vec<Workspace>>,
}

#[async_trait]
impl AccountStore for MockAccountStore {
    async fn list_accounts(&self) -> PoolbResult<Vec<MailAccount>> {
        Ok(self.accounts.lock().unwrap().clone())
    }
    async fn get_account(&self, id: &AccountId) -> PoolbResult<Option<MailAccount>> {
        Ok(self
            .accounts
            .lock()
            .unwrap()
            .iter()
            .find(|a| &a.id == id)
            .cloned())
    }
    async fn upsert_account(&self, account: &MailAccount) -> PoolbResult<()> {
        self.accounts.lock().unwrap().push(account.clone());
        Ok(())
    }
    async fn delete_account(&self, id: &AccountId) -> PoolbResult<()> {
        self.accounts.lock().unwrap().retain(|a| &a.id != id);
        Ok(())
    }
    async fn update_sync_state(
        &self,
        _account_id: &AccountId,
        _state: &AccountSyncState,
    ) -> PoolbResult<()> {
        Ok(())
    }
    async fn list_workspaces(&self) -> PoolbResult<Vec<Workspace>> {
        Ok(self.workspaces.lock().unwrap().clone())
    }
    async fn upsert_workspace(&self, workspace: &Workspace) -> PoolbResult<()> {
        self.workspaces.lock().unwrap().push(workspace.clone());
        Ok(())
    }
    async fn delete_workspace(&self, id: &WorkspaceId) -> PoolbResult<()> {
        self.workspaces.lock().unwrap().retain(|w| &w.id != id);
        Ok(())
    }
}

#[derive(Default)]
struct MockCalendarStore {
    events: Mutex<Vec<CalendarEvent>>,
}

#[async_trait]
impl CalendarStore for MockCalendarStore {
    async fn list_calendars(&self) -> PoolbResult<Vec<Calendar>> {
        Ok(vec![])
    }
    async fn upsert_calendar(&self, _calendar: &Calendar) -> PoolbResult<()> {
        Ok(())
    }
    async fn delete_calendar(&self, _id: &CalendarId) -> PoolbResult<()> {
        Ok(())
    }
    async fn list_events(
        &self,
        _start_ms: TimestampMs,
        _end_ms: TimestampMs,
        _calendar_ids: Option<&[CalendarId]>,
    ) -> PoolbResult<Vec<CalendarEvent>> {
        Ok(self.events.lock().unwrap().clone())
    }
    async fn get_event(&self, id: &EventId) -> PoolbResult<Option<CalendarEvent>> {
        Ok(self
            .events
            .lock()
            .unwrap()
            .iter()
            .find(|e| &e.id == id)
            .cloned())
    }
    async fn upsert_event(&self, event: &CalendarEvent) -> PoolbResult<()> {
        self.events.lock().unwrap().push(event.clone());
        Ok(())
    }
    async fn delete_event(&self, id: &EventId) -> PoolbResult<()> {
        self.events.lock().unwrap().retain(|e| &e.id != id);
        Ok(())
    }
    async fn update_rsvp(&self, _event_id: &EventId, _status: RsvpStatus) -> PoolbResult<()> {
        Ok(())
    }
}

#[derive(Default)]
struct MockMemoryStore {
    entries: Mutex<Vec<MemoryEntry>>,
    sessions: Mutex<Vec<AiChatSession>>,
}

#[async_trait]
impl MemoryStore for MockMemoryStore {
    async fn list_memory_entries(
        &self,
        _account_id: Option<&AccountId>,
        _limit: u32,
    ) -> PoolbResult<Vec<MemoryEntry>> {
        Ok(self.entries.lock().unwrap().clone())
    }
    async fn upsert_memory_entry(&self, entry: &MemoryEntry) -> PoolbResult<()> {
        let mut g = self.entries.lock().unwrap();
        g.retain(|e| e.key != entry.key);
        g.push(entry.clone());
        Ok(())
    }
    async fn forget_recipient(&self, email: &str) -> PoolbResult<u64> {
        let mut g = self.entries.lock().unwrap();
        let before = g.len();
        g.retain(|e| !e.recipients.iter().any(|r| r.eq_ignore_ascii_case(email)));
        Ok((before - g.len()) as u64)
    }
    async fn forget_account(&self, account_id: &AccountId) -> PoolbResult<u64> {
        let mut g = self.entries.lock().unwrap();
        let before = g.len();
        g.retain(|e| &e.account_id != account_id);
        Ok((before - g.len()) as u64)
    }
    async fn forget_all_memory(&self) -> PoolbResult<()> {
        self.entries.lock().unwrap().clear();
        Ok(())
    }
    async fn writing_style_profile(&self) -> PoolbResult<WritingStyleProfile> {
        Ok(WritingStyleProfile::default())
    }
    async fn list_chat_sessions(&self, _limit: u32) -> PoolbResult<Vec<AiChatSession>> {
        Ok(self.sessions.lock().unwrap().clone())
    }
    async fn get_chat_session(&self, id: &ChatSessionId) -> PoolbResult<Option<AiChatSession>> {
        Ok(self
            .sessions
            .lock()
            .unwrap()
            .iter()
            .find(|s| &s.id == id)
            .cloned())
    }
    async fn upsert_chat_session(&self, session: &AiChatSession) -> PoolbResult<()> {
        let mut g = self.sessions.lock().unwrap();
        g.retain(|s| s.id != session.id);
        g.push(session.clone());
        Ok(())
    }
    async fn delete_chat_session(&self, id: &ChatSessionId) -> PoolbResult<()> {
        self.sessions.lock().unwrap().retain(|s| &s.id != id);
        Ok(())
    }
}

struct MockSettingsStore {
    settings: Mutex<AppSettings>,
    kv: Mutex<BTreeMap<String, String>>,
}

impl Default for MockSettingsStore {
    fn default() -> Self {
        Self {
            settings: Mutex::new(AppSettings::default()),
            kv: Mutex::new(BTreeMap::new()),
        }
    }
}

#[async_trait]
impl SettingsStore for MockSettingsStore {
    async fn load_settings(&self) -> PoolbResult<AppSettings> {
        Ok(self.settings.lock().unwrap().clone())
    }
    async fn save_settings(&self, settings: &AppSettings) -> PoolbResult<()> {
        *self.settings.lock().unwrap() = settings.clone();
        Ok(())
    }
    async fn get_kv(&self, key: &str) -> PoolbResult<Option<String>> {
        Ok(self.kv.lock().unwrap().get(key).cloned())
    }
    async fn set_kv(&self, key: &str, value: &str) -> PoolbResult<()> {
        self.kv
            .lock()
            .unwrap()
            .insert(key.to_string(), value.to_string());
        Ok(())
    }
    async fn delete_kv(&self, key: &str) -> PoolbResult<()> {
        self.kv.lock().unwrap().remove(key);
        Ok(())
    }
}

fn sample_account() -> MailAccount {
    MailAccount {
        id: "acc1".into(),
        provider: MailProvider::Gmail,
        auth_mode: AuthMode::AppPassword,
        email: "alex@acme.io".into(),
        display_name: "Alex Rivera".into(),
        account_name: "Work".into(),
        username: "alex@acme.io".into(),
        imap_host: "imap.gmail.com".into(),
        imap_port: 993,
        imap_tls: TlsMode::ImplicitTls,
        smtp_host: "smtp.gmail.com".into(),
        smtp_port: 465,
        smtp_tls: TlsMode::ImplicitTls,
        use_graph: false,
        oauth_client_id_override: None,
        oauth_tenant_id_override: None,
        color_index: 0,
        avatar_url: None,
        enabled: true,
        sort_order: 0,
        workspace_ids: vec![],
        signature_id: None,
        reply_signature_id: None,
        default_alias_id: None,
        aliases: vec![],
        default_calendar_id: None,
        notification_mode: AccountNotificationMode::All,
        unread_count: 1,
        sync_state: AccountSyncState::default(),
        created_at: now_ms(),
    }
}

fn sample_message(id: &str, folder_id: &str, subject: &str, body: &str) -> Message {
    Message {
        id: id.into(),
        thread_id: format!("t_{id}"),
        account_id: "acc1".into(),
        folder_id: folder_id.into(),
        uid: 1,
        remote_id: None,
        rfc_message_id: None,
        in_reply_to: None,
        references: vec![],
        thread_key: format!("k_{id}"),
        from: EmailAddress::new("alice@acme.io", Some("Alice".into())),
        to: vec![EmailAddress::new("alex@acme.io", None)],
        cc: vec![],
        bcc: vec![],
        reply_to: vec![],
        subject: subject.into(),
        snippet: body.into(),
        sanitized_html: None,
        plain_text: Some(body.into()),
        headers: BTreeMap::new(),
        date: now_ms(),
        internal_date: now_ms(),
        size_bytes: body.len() as u64,
        is_read: false,
        is_starred: false,
        is_answered: false,
        is_forwarded: false,
        is_draft: false,
        has_attachments: false,
        list_unsubscribe: None,
        list_unsubscribe_post: None,
        list_id: None,
        precedence: None,
        category: MailCategory::Primary,
        triage_group: None,
        label_keys: vec![],
        tracking_blocked_count: 0,
        blocked_tracker_domains: vec![],
        remote_images_blocked: true,
        remote_images_count: 0,
        phishing_warnings: vec![],
        auth_status: None,
        inline_cids: vec![],
        attachments: vec![],
        calendar_invite: None,
        body_blob_hash: None,
        ai_summary: None,
    }
}

async fn spawn_mock_server(app: Router) -> String {
    let listener = TcpListener::bind(SocketAddr::from((Ipv4Addr::LOCALHOST, 0)))
        .await
        .unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });
    format!("http://127.0.0.1:{}", addr.port())
}

// ---------------------------------------------------------------------------
// Integration Tests
// ---------------------------------------------------------------------------

#[tokio::test]
async fn openai_anthropic_and_gemini_fallback_sse_streaming() {
    #[derive(Clone, Default)]
    struct MockState {
        gemini_calls: Arc<AtomicUsize>,
        seen_extra_content: Arc<Mutex<Option<Value>>>,
        anthropic_beta_header: Arc<Mutex<Option<String>>>,
    }

    let state = MockState::default();

    let app = Router::new()
        // OpenAI SSE streaming + tool call
        .route(
            "/openai/v1/chat/completions",
            post(|| async {
                let sse = concat!(
                    "data: {\"choices\":[{\"delta\":{\"content\":\"Hello \"}}]}\n\n",
                    "data: {\"choices\":[{\"delta\":{\"content\":\"from OpenAI!\"}}],\"usage\":{\"prompt_tokens\":12,\"completion_tokens\":4}}\n\n",
                    "data: [DONE]\n\n"
                );
                ([(axum::http::header::CONTENT_TYPE, "text/event-stream")], sse)
            }),
        )
        // Anthropic native /v1/messages SSE streaming + prompt caching verification
        .route(
            "/anthropic/v1/messages",
            post(|State(st): State<MockState>, headers: HeaderMap| async move {
                if let Some(beta) = headers.get("anthropic-beta").and_then(|v| v.to_str().ok()) {
                    *st.anthropic_beta_header.lock().unwrap() = Some(beta.to_string());
                }
                let sse = concat!(
                    "event: message_start\ndata: {\"type\":\"message_start\",\"message\":{\"usage\":{\"input_tokens\":10,\"cache_read_input_tokens\":5,\"output_tokens\":0}}}\n\n",
                    "event: content_block_start\ndata: {\"type\":\"content_block_start\",\"index\":0,\"content_block\":{\"type\":\"tool_use\",\"id\":\"toolu_1\",\"name\":\"list_labels\",\"input\":{}}}\n\n",
                    "event: content_block_delta\ndata: {\"type\":\"content_block_delta\",\"index\":0,\"delta\":{\"type\":\"input_json_delta\",\"partial_json\":\"{\\\"limit\\\":5}\"}}\n\n",
                    "event: content_block_delta\ndata: {\"type\":\"content_block_delta\",\"index\":1,\"delta\":{\"type\":\"text_delta\",\"text\":\"Claude checking labels.\"}}\n\n",
                    "event: message_delta\ndata: {\"type\":\"message_delta\",\"usage\":{\"output_tokens\":9}}\n\n",
                    "event: message_stop\ndata: {\"type\":\"message_stop\"}\n\n"
                );
                ([(axum::http::header::CONTENT_TYPE, "text/event-stream")], sse)
            }),
        )
        // Gemini: fails first model (gemini-2.5-pro) with HTTP 429, succeeds on fallback gemini-flash-latest with extra_content!
        .route(
            "/gemini/chat/completions",
            post(|State(st): State<MockState>, axum::Json(body): axum::Json<Value>| async move {
                let model = body["model"].as_str().unwrap_or("");
                st.gemini_calls.fetch_add(1, Ordering::SeqCst);

                if let Some(msgs) = body["messages"].as_array() {
                    for m in msgs {
                        if let Some(tcs) = m.get("tool_calls").and_then(Value::as_array) {
                            for tc in tcs {
                                if let Some(ec) = tc.get("extra_content") {
                                    *st.seen_extra_content.lock().unwrap() = Some(ec.clone());
                                }
                            }
                        }
                    }
                }

                if model == "gemini-2.5-pro" {
                    return (
                        StatusCode::TOO_MANY_REQUESTS,
                        "{\"error\":{\"message\":\"Model overloaded\"}}",
                    )
                        .into_response();
                }

                let sse = concat!(
                    "data: {\"choices\":[{\"delta\":{\"content\":\"Fallback ok\",\"tool_calls\":[{\"index\":0,\"id\":\"gcall_1\",\"extra_content\":{\"google\":{\"thought_signature\":\"sig_abc123\"}},\"function\":{\"name\":\"list_accounts\",\"arguments\":\"{}\"}}]}}],\"usage\":{\"prompt_tokens\":20,\"completion_tokens\":6}}\n\n",
                    "data: [DONE]\n\n"
                );
                ([(axum::http::header::CONTENT_TYPE, "text/event-stream")], sse).into_response()
            }),
        )
        // Gemini "Set Up Free AI" live validator endpoint
        .route(
            "/gemini/models",
            get(|| async {
                axum::Json(json!({
                    "data": [
                        { "id": "models/gemini-2.5-flash" },
                        { "id": "models/gemini-embedding-001" }
                    ]
                }))
            }),
        )
        .with_state(state.clone());

    let base = spawn_mock_server(app).await;

    let vault = Arc::new(InMemorySecretVault::new());
    vault
        .set_secret(
            &SecretScope::AiApiKey,
            AiProviderKind::OpenAi.raw_key(),
            SecretString::from("sk-test-openai-key-123456".to_string()),
        )
        .await
        .unwrap();
    vault
        .set_secret(
            &SecretScope::AiApiKey,
            AiProviderKind::Anthropic.raw_key(),
            SecretString::from("sk-ant-test-key-123456".to_string()),
        )
        .await
        .unwrap();
    vault
        .set_secret(
            &SecretScope::AiApiKey,
            AiProviderKind::Gemini.raw_key(),
            SecretString::from("AIzaTestGeminiKey1234567890".to_string()),
        )
        .await
        .unwrap();

    let router = LlmRouter::new(vault)
        .unwrap()
        .with_base_url_override(AiProviderKind::OpenAi, format!("{base}/openai/v1"))
        .with_base_url_override(AiProviderKind::Anthropic, format!("{base}/anthropic/v1"))
        .with_base_url_override(AiProviderKind::Gemini, format!("{base}/gemini"))
        .with_timeouts(RouterTimeouts {
            first_token_pro: Duration::from_secs(5),
            first_token_fast: Duration::from_secs(5),
            quiet_limit: Duration::from_secs(5),
            retry_base_ms: 0,
            max_attempts: 2,
        });

    let cancel = CancellationToken::new();

    // 1. OpenAI streaming test
    let mut settings = AppSettings::default();
    settings.ai.active_provider = AiProviderKind::OpenAi;
    let resolved_oai = router.resolve_provider(&settings, None, Some("gpt-5-mini")).await.unwrap();
    let req = LlmRequest {
        system: Some("Be concise".into()),
        messages: vec![LlmMessage::user("Hi")],
        ..LlmRequest::default()
    };
    let oai_resp = router
        .stream_chat(&resolved_oai, &req, None, None, &cancel)
        .await
        .unwrap();
    assert_eq!(oai_resp.text, "Hello from OpenAI!");
    assert_eq!(oai_resp.input_tokens, 12);
    assert_eq!(oai_resp.output_tokens, 4);

    // 2. Anthropic native streaming + tool_use + prompt caching header test
    let resolved_ant = router
        .resolve_provider(&settings, Some(AiProviderKind::Anthropic), Some("claude-haiku-4-5"))
        .await
        .unwrap();
    let ant_resp = router
        .stream_chat(&resolved_ant, &req, None, None, &cancel)
        .await
        .unwrap();
    assert_eq!(ant_resp.text, "Claude checking labels.");
    assert_eq!(ant_resp.input_tokens, 15); // 10 + 5 cache_read
    assert_eq!(ant_resp.output_tokens, 9);
    assert_eq!(ant_resp.tool_calls.len(), 1);
    assert_eq!(ant_resp.tool_calls[0].name, "list_labels");
    assert_eq!(
        state.anthropic_beta_header.lock().unwrap().as_deref(),
        Some("prompt-caching-2024-07-31")
    );

    // 3. Gemini 4-model fallback chain + extra_content thought signature capture & replay
    let resolved_gem = router
        .resolve_provider(&settings, Some(AiProviderKind::Gemini), Some("gemini-2.5-pro"))
        .await
        .unwrap();
    let gem_resp = router
        .stream_chat(&resolved_gem, &req, None, None, &cancel)
        .await
        .unwrap();
    assert_eq!(gem_resp.model_used, "gemini-flash-latest");
    assert_eq!(gem_resp.tool_calls.len(), 1);
    assert!(gem_resp.tool_calls[0].extra_content.is_some());

    // Replay round 2 with extra_content preserved on assistant tool_calls
    let req2 = LlmRequest {
        messages: vec![
            LlmMessage::user("List my accounts"),
            LlmMessage::assistant_with_tools("", gem_resp.tool_calls.clone()),
            LlmMessage::tool_result("gcall_1", "{\"accounts\":[]}"),
        ],
        tools: vec![LlmToolDefinition {
            name: "list_accounts".into(),
            description: "List".into(),
            parameters: json!({ "type": "object", "properties": {} }),
        }],
        ..LlmRequest::default()
    };
    let resolved_gem2 = router
        .resolve_provider(&settings, Some(AiProviderKind::Gemini), Some("gemini-flash-latest"))
        .await
        .unwrap();
    let _ = router
        .stream_chat(&resolved_gem2, &req2, None, None, &cancel)
        .await
        .unwrap();
    let replayed = state.seen_extra_content.lock().unwrap().clone().unwrap();
    assert_eq!(replayed["google"]["thought_signature"], "sig_abc123");

    // 4. Gemini "Set Up Free AI" live key validator
    let models = router
        .validate_gemini_key("AIzaTestGeminiKey1234567890")
        .await
        .unwrap();
    assert_eq!(models.len(), 1);
    assert_eq!(models[0].id, "gemini-2.5-flash");
}

#[tokio::test]
async fn ask_ai_chat_approval_hub_auto_suggest_and_translation_e2e() {
    let round_counter = Arc::new(AtomicUsize::new(0));
    let rc = round_counter.clone();

    let app = Router::new().route(
        "/v1/chat/completions",
        post(move |axum::Json(body): axum::Json<Value>| {
            let rc = rc.clone();
            async move {
                let sys = body["messages"][0]["content"].as_str().unwrap_or("");
                let sse = if sys.contains("suggest replies") {
                    concat!(
                        "data: {\"choices\":[{\"delta\":{\"content\":\"Yes, Tuesday works\\nInterested, tell me more\\nSorry, can't make it\"}}]}\n\n",
                        "data: [DONE]\n\n"
                    )
                    .to_string()
                } else if sys.contains("translate emails") {
                    concat!(
                        "data: {\"choices\":[{\"delta\":{\"content\":\"Hello Alice, thank you for the documents.\"}}]}\n\n",
                        "data: [DONE]\n\n"
                    )
                    .to_string()
                } else {
                    let n = rc.fetch_add(1, Ordering::SeqCst);
                    if n == 0 {
                        // Round 0: propose send_email -> triggers ApprovalHub pause/resume!
                        concat!(
                            "data: {\"choices\":[{\"delta\":{\"tool_calls\":[{\"index\":0,\"id\":\"call_send\",\"function\":{\"name\":\"send_email\",\"arguments\":\"{\\\"to\\\":\\\"alice@acme.io\\\",\\\"subject\\\":\\\"Re: Lunch\\\",\\\"body\\\":\\\"See you at noon!\\\"}\"}}]}}]}\n\n",
                            "data: [DONE]\n\n"
                        )
                        .to_string()
                    } else {
                        // Round 1: final response with email link and follow-ups
                        concat!(
                            "data: {\"choices\":[{\"delta\":{\"content\":\"Queued your reply for [Lunch tomorrow?](poolb-email:msg_ok).\\n\\n<follow-ups>\\nCheck my calendar\\nWhat else needs a reply?\\n</follow-ups>\"}}]}\n\n",
                            "data: [DONE]\n\n"
                        )
                        .to_string()
                    }
                };
                ([(axum::http::header::CONTENT_TYPE, "text/event-stream")], sse)
            }
        }),
    );

    let base = spawn_mock_server(app).await;

    let mail_store = Arc::new(MockMailStore::default());
    mail_store
        .upsert_folder(&Folder {
            id: "inbox".into(),
            account_id: "acc1".into(),
            path: "INBOX".into(),
            name: "Inbox".into(),
            delimiter: Some("/".into()),
            role: MailboxRole::Inbox,
            is_selectable: true,
            show_in_sidebar: true,
            uid_validity: 1,
            uid_next: 10,
            highest_modseq: None,
            delta_link: None,
            unread_count: 1,
            total_count: 1,
            sort_order: 0,
        })
        .await
        .unwrap();
    mail_store
        .upsert_messages(&[
            sample_message("msg_ok", "inbox", "Lunch tomorrow?", "Free for lunch at noon?"),
            sample_message(
                "msg_es",
                "inbox",
                "Documentos",
                "Hola Alice, muchas gracias por enviar los documentos para la reunión.",
            ),
        ])
        .await
        .unwrap();

    let account_store = Arc::new(MockAccountStore::default());
    account_store.upsert_account(&sample_account()).await.unwrap();
    let calendar_store = Arc::new(MockCalendarStore::default());
    let memory_store = Arc::new(MockMemoryStore::default());
    let settings_store = Arc::new(MockSettingsStore::default());
    let mut s = settings_store.load_settings().await.unwrap();
    s.ai.active_provider = AiProviderKind::OpenAi;
    s.translation.allow_ai_fallback = true;
    settings_store.save_settings(&s).await.unwrap();

    let secrets = Arc::new(InMemorySecretVault::new());
    secrets
        .set_secret(
            &SecretScope::AiApiKey,
            AiProviderKind::OpenAi.raw_key(),
            SecretString::from("sk-test-e2e-key-12345678".to_string()),
        )
        .await
        .unwrap();
    let event_bus = Arc::new(InMemoryEventBus::new());

    let router = Arc::new(
        LlmRouter::new(secrets.clone())
            .unwrap()
            .with_base_url_override(AiProviderKind::OpenAi, format!("{base}/v1")),
    );
    let engine = Arc::new(AiEngine::with_router(
        AiEngineDeps {
            mail_store: mail_store.clone(),
            account_store,
            calendar_store,
            memory_store,
            settings_store,
            secrets,
            event_bus: event_bus.clone(),
            translation_models_dir: None,
        },
        router,
    ));

    // 1. Ask AI Chat with Human-in-the-Loop approval pause/resume via oneshot
    let eng_for_task = engine.clone();
    let chat_task = tokio::spawn(async move {
        eng_for_task
            .send_chat(
                AiChatSendRequest {
                    session_id: None,
                    prompt: "Send a reply to Alice saying see you at noon".into(),
                    scope: AiChatScope::AllAccounts,
                    open_message_id: Some("msg_ok".into()),
                    attachments: vec![],
                    provider_override: None,
                    model_override: None,
                },
                CancellationToken::new(),
            )
            .await
    });

    // Wait until the approval request appears, then approve it!
    let mut approval_id = None;
    for _ in 0..50 {
        let pending = engine.pending_approvals();
        if let Some(req) = pending.first() {
            approval_id = Some(req.id.clone());
            break;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    let approval_id = approval_id.expect("expected pending SendEmail approval request");
    engine
        .resolve_approval(AiApprovalDecisionRequest {
            approval_id,
            approved: true,
            user_response: None,
            open_in_compose: false,
        })
        .unwrap();

    let session = chat_task.await.unwrap().unwrap();
    let last = session.messages.last().unwrap();
    assert!(last.content.contains("Queued your reply"));
    assert_eq!(last.follow_ups.len(), 2);
    assert_eq!(last.referenced_emails.len(), 1);
    assert_eq!(last.referenced_emails[0].message_id, "msg_ok");
    assert_eq!(mail_store.list_outbox().await.unwrap().len(), 1);

    // Verify AiApprovalRequested event was emitted
    let events = event_bus.drain();
    assert!(
        events
            .iter()
            .any(|e| matches!(e, AppEvent::AiApprovalRequested { .. }))
    );

    // 2. AutoSuggestEngine + moka cache hit
    let cancel = CancellationToken::new();
    let sugg_req = AiSuggestRepliesRequest {
        message_id: "msg_ok".into(),
        is_follow_up: false,
    };
    let s1 = engine.suggest_replies(&sugg_req, &cancel).await.unwrap();
    assert_eq!(s1.len(), 3);
    assert_eq!(engine.suggest().cached_entries_count(), 1);
    let s2 = engine.suggest_replies(&sugg_req, &cancel).await.unwrap();
    assert_eq!(s1[0].gist, s2[0].gist);

    // 3. TranslationService: zero-crash absent Bergamot -> seamless AI fallback + 60-entry cache
    let tr_req = TranslateMessageRequest {
        message_id: "msg_es".into(),
        target_language: "en".into(),
        allow_ai_fallback: true,
    };
    let tr1 = engine.translate_message(&tr_req, &cancel).await.unwrap();
    assert_eq!(tr1.source_language, "es");
    assert_eq!(tr1.engine, TranslationEngine::AiFallback);
    assert!(!tr1.cached);
    let tr2 = engine.translate_message(&tr_req, &cancel).await.unwrap();
    assert!(tr2.cached);
}
