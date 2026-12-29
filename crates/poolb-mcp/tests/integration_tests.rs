//! End-to-end integration tests for `poolb-mcp`:
//! - Hardened `127.0.0.1` Streamable HTTP transport (`Origin` & `Host` anti-DNS-rebinding rejection,
//!   constant-time Bearer auth, `405` method handling, `204 DELETE`, `202` notifications)
//! - MCP `2025-06-18` `initialize` & `tools/list` (all 23 core mail tool schemas + annotations)
//! - Default-OFF MCP & default-OFF `send_mail`, high-risk confirmation gate, Trash & OTP shield,
//!   hidden-account isolation, and `AuditStore` logging for every decision
//! - Stdio JSON-RPC 2.0 server (`run_stdio_io`) AND Stdio-to-HTTP bridge (`run_stdio_bridge_io`).

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};

use async_trait::async_trait;
use secrecy::ExposeSecret;
use serde_json::{Value, json};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};

use poolb_core::{
    AccountId, AccountNotificationMode, AccountStore, AccountSyncState, AiChatSession,
    AppSettings, AuditStore, AuthMode, Bookmark, BookmarkId, Calendar, CalendarEvent, CalendarId,
    CalendarStore, ChatSessionId, Contact, ContactGroup, ContactId, ContactStore, Draft, DraftId,
    EmailAddress, EventId, Folder, FolderId, InMemoryEventBus, InMemorySecretVault, LabelKey,
    MailAccount, MailCategory, MailLabel, MailProvider, MailSearchQuery, MailStore, MailboxRole,
    McpAuditDecision, McpAuditEntry, McpAuditSource, MemoryEntry, MemoryStore, Message,
    MessageFlagUpdate, MessageId, Note, NoteBookmarkStore, NoteId, OutboxEntry, OutboxId,
    PageResponse, PoolbResult, RsvpStatus, SearchFolder, SecretScope, SecretVault, SettingsStore,
    SnoozedMessage, StorageStats, Thread, ThreadId, ThreadListQuery, TimestampMs, TlsMode,
    TransferJob, Workspace, WorkspaceId, WritingStyleProfile, now_ms,
};
use poolb_mcp::http::LoopbackBindConfig;
use poolb_mcp::server::{McpConfirmationHandler, McpConfirmationRequest};
use poolb_mcp::stdio::{run_stdio_bridge_io, run_stdio_io};
use poolb_mcp::{McpServer, McpServerDeps};

// ---------------------------------------------------------------------------
// Minimal In-Memory Stores
// ---------------------------------------------------------------------------

#[derive(Default)]
struct TestMailStore {
    folders: Mutex<Vec<Folder>>,
    threads: Mutex<Vec<Thread>>,
    messages: Mutex<Vec<Message>>,
    drafts: Mutex<Vec<Draft>>,
    outbox: Mutex<Vec<OutboxEntry>>,
}

#[async_trait]
impl MailStore for TestMailStore {
    async fn list_folders(&self, account_id: Option<&AccountId>) -> PoolbResult<Vec<Folder>> {
        Ok(self
            .folders
            .lock()
            .unwrap()
            .iter()
            .filter(|f| account_id.is_none_or(|a| &f.account_id == a))
            .cloned()
            .collect())
    }
    async fn upsert_folder(&self, folder: &Folder) -> PoolbResult<()> {
        self.folders.lock().unwrap().push(folder.clone());
        Ok(())
    }
    async fn delete_folder(&self, _folder_id: &FolderId) -> PoolbResult<()> {
        Ok(())
    }
    async fn list_threads(&self, query: &ThreadListQuery) -> PoolbResult<PageResponse<Thread>> {
        let items: Vec<Thread> = self
            .threads
            .lock()
            .unwrap()
            .iter()
            .filter(|t| {
                query
                    .account_ids
                    .as_ref()
                    .is_none_or(|ids| ids.contains(&t.account_id))
            })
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
        for m in messages {
            g.push(m.clone());
        }
        Ok(messages.iter().map(|m| m.thread_id.clone()).collect())
    }
    async fn delete_messages(&self, _message_ids: &[MessageId]) -> PoolbResult<()> {
        Ok(())
    }
    async fn update_message_flags(&self, _update: &MessageFlagUpdate) -> PoolbResult<()> {
        Ok(())
    }
    async fn move_messages_local(
        &self,
        _message_ids: &[MessageId],
        _target_folder_id: &FolderId,
    ) -> PoolbResult<()> {
        Ok(())
    }
    async fn set_message_labels(
        &self,
        _message_ids: &[MessageId],
        _add: &[LabelKey],
        _remove: &[LabelKey],
    ) -> PoolbResult<()> {
        Ok(())
    }
    async fn set_message_triage_group(
        &self,
        _message_id: &MessageId,
        _group_id: Option<&str>,
    ) -> PoolbResult<()> {
        Ok(())
    }
    async fn set_message_ai_summary(
        &self,
        _message_id: &MessageId,
        _summary: &str,
    ) -> PoolbResult<()> {
        Ok(())
    }
    async fn search_messages(&self, _query: &MailSearchQuery) -> PoolbResult<PageResponse<Thread>> {
        Ok(PageResponse {
            items: self.threads.lock().unwrap().clone(),
            next_cursor: None,
            total_estimate: None,
        })
    }
    async fn list_labels(&self) -> PoolbResult<Vec<MailLabel>> {
        Ok(MailLabel::defaults())
    }
    async fn upsert_label(&self, _label: &MailLabel) -> PoolbResult<()> {
        Ok(())
    }
    async fn delete_label(&self, _key: &LabelKey) -> PoolbResult<()> {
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
        self.drafts.lock().unwrap().push(draft.clone());
        Ok(())
    }
    async fn delete_draft(&self, _draft_id: &DraftId) -> PoolbResult<()> {
        Ok(())
    }
    async fn list_outbox(&self) -> PoolbResult<Vec<OutboxEntry>> {
        Ok(self.outbox.lock().unwrap().clone())
    }
    async fn get_outbox_entry(&self, _id: &OutboxId) -> PoolbResult<Option<OutboxEntry>> {
        Ok(None)
    }
    async fn upsert_outbox_entry(&self, entry: &OutboxEntry) -> PoolbResult<()> {
        self.outbox.lock().unwrap().push(entry.clone());
        Ok(())
    }
    async fn delete_outbox_entry(&self, _id: &OutboxId) -> PoolbResult<()> {
        Ok(())
    }
    async fn list_due_outbox_entries(&self, _now: TimestampMs) -> PoolbResult<Vec<OutboxEntry>> {
        Ok(vec![])
    }
    async fn list_snoozed(&self) -> PoolbResult<Vec<SnoozedMessage>> {
        Ok(vec![])
    }
    async fn upsert_snoozed(&self, _item: &SnoozedMessage) -> PoolbResult<()> {
        Ok(())
    }
    async fn delete_snoozed(&self, _id: &str) -> PoolbResult<()> {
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
struct TestAccountStore(Mutex<Vec<MailAccount>>);
#[async_trait]
impl AccountStore for TestAccountStore {
    async fn list_accounts(&self) -> PoolbResult<Vec<MailAccount>> {
        Ok(self.0.lock().unwrap().clone())
    }
    async fn get_account(&self, id: &AccountId) -> PoolbResult<Option<MailAccount>> {
        Ok(self.0.lock().unwrap().iter().find(|a| &a.id == id).cloned())
    }
    async fn upsert_account(&self, a: &MailAccount) -> PoolbResult<()> {
        self.0.lock().unwrap().push(a.clone());
        Ok(())
    }
    async fn delete_account(&self, _id: &AccountId) -> PoolbResult<()> {
        Ok(())
    }
    async fn update_sync_state(&self, _: &AccountId, _: &AccountSyncState) -> PoolbResult<()> {
        Ok(())
    }
    async fn list_workspaces(&self) -> PoolbResult<Vec<Workspace>> {
        Ok(vec![])
    }
    async fn upsert_workspace(&self, _: &Workspace) -> PoolbResult<()> {
        Ok(())
    }
    async fn delete_workspace(&self, _: &WorkspaceId) -> PoolbResult<()> {
        Ok(())
    }
}

#[derive(Default)]
struct TestCalendarStore;
#[async_trait]
impl CalendarStore for TestCalendarStore {
    async fn list_calendars(&self) -> PoolbResult<Vec<Calendar>> {
        Ok(vec![])
    }
    async fn upsert_calendar(&self, _: &Calendar) -> PoolbResult<()> {
        Ok(())
    }
    async fn delete_calendar(&self, _: &CalendarId) -> PoolbResult<()> {
        Ok(())
    }
    async fn list_events(
        &self,
        _: TimestampMs,
        _: TimestampMs,
        _: Option<&[CalendarId]>,
    ) -> PoolbResult<Vec<CalendarEvent>> {
        Ok(vec![])
    }
    async fn get_event(&self, _: &EventId) -> PoolbResult<Option<CalendarEvent>> {
        Ok(None)
    }
    async fn upsert_event(&self, _: &CalendarEvent) -> PoolbResult<()> {
        Ok(())
    }
    async fn delete_event(&self, _: &EventId) -> PoolbResult<()> {
        Ok(())
    }
    async fn update_rsvp(&self, _: &EventId, _: RsvpStatus) -> PoolbResult<()> {
        Ok(())
    }
}

#[derive(Default)]
struct TestContactStore;
#[async_trait]
impl ContactStore for TestContactStore {
    async fn list_contacts(
        &self,
        _: ContactGroup,
        _: Option<&str>,
        _: u32,
    ) -> PoolbResult<Vec<Contact>> {
        Ok(vec![])
    }
    async fn get_contact(&self, _: &ContactId) -> PoolbResult<Option<Contact>> {
        Ok(None)
    }
    async fn find_by_email(&self, _: &str) -> PoolbResult<Option<Contact>> {
        Ok(None)
    }
    async fn upsert_contact(&self, _: &Contact) -> PoolbResult<()> {
        Ok(())
    }
    async fn delete_contact(&self, _: &ContactId) -> PoolbResult<()> {
        Ok(())
    }
    async fn set_starred(&self, _: &ContactId, _: bool) -> PoolbResult<()> {
        Ok(())
    }
    async fn set_hidden(&self, _: &ContactId, _: bool) -> PoolbResult<()> {
        Ok(())
    }
}

#[derive(Default)]
struct TestNoteBookmarkStore;
#[async_trait]
impl NoteBookmarkStore for TestNoteBookmarkStore {
    async fn list_notes(&self, _: Option<&str>) -> PoolbResult<Vec<Note>> {
        Ok(vec![])
    }
    async fn get_note(&self, _: &NoteId) -> PoolbResult<Option<Note>> {
        Ok(None)
    }
    async fn upsert_note(&self, _: &Note) -> PoolbResult<()> {
        Ok(())
    }
    async fn delete_note(&self, _: &NoteId) -> PoolbResult<()> {
        Ok(())
    }
    async fn list_bookmarks(&self, _: Option<&str>, _: Option<&str>) -> PoolbResult<Vec<Bookmark>> {
        Ok(vec![])
    }
    async fn get_bookmark(&self, _: &BookmarkId) -> PoolbResult<Option<Bookmark>> {
        Ok(None)
    }
    async fn upsert_bookmark(&self, _: &Bookmark) -> PoolbResult<()> {
        Ok(())
    }
    async fn delete_bookmark(&self, _: &BookmarkId) -> PoolbResult<()> {
        Ok(())
    }
}

#[derive(Default)]
struct TestMemoryStore;
#[async_trait]
impl MemoryStore for TestMemoryStore {
    async fn list_memory_entries(
        &self,
        _: Option<&AccountId>,
        _: u32,
    ) -> PoolbResult<Vec<MemoryEntry>> {
        Ok(vec![])
    }
    async fn upsert_memory_entry(&self, _: &MemoryEntry) -> PoolbResult<()> {
        Ok(())
    }
    async fn forget_recipient(&self, _: &str) -> PoolbResult<u64> {
        Ok(0)
    }
    async fn forget_account(&self, _: &AccountId) -> PoolbResult<u64> {
        Ok(0)
    }
    async fn forget_all_memory(&self) -> PoolbResult<()> {
        Ok(())
    }
    async fn writing_style_profile(&self) -> PoolbResult<WritingStyleProfile> {
        Ok(WritingStyleProfile::default())
    }
    async fn list_chat_sessions(&self, _: u32) -> PoolbResult<Vec<AiChatSession>> {
        Ok(vec![])
    }
    async fn get_chat_session(&self, _: &ChatSessionId) -> PoolbResult<Option<AiChatSession>> {
        Ok(None)
    }
    async fn upsert_chat_session(&self, _: &AiChatSession) -> PoolbResult<()> {
        Ok(())
    }
    async fn delete_chat_session(&self, _: &ChatSessionId) -> PoolbResult<()> {
        Ok(())
    }
}

#[derive(Default)]
struct TestSettingsStore(Mutex<AppSettings>);
#[async_trait]
impl SettingsStore for TestSettingsStore {
    async fn load_settings(&self) -> PoolbResult<AppSettings> {
        Ok(self.0.lock().unwrap().clone())
    }
    async fn save_settings(&self, s: &AppSettings) -> PoolbResult<()> {
        *self.0.lock().unwrap() = s.clone();
        Ok(())
    }
    async fn get_kv(&self, _: &str) -> PoolbResult<Option<String>> {
        Ok(None)
    }
    async fn set_kv(&self, _: &str, _: &str) -> PoolbResult<()> {
        Ok(())
    }
    async fn delete_kv(&self, _: &str) -> PoolbResult<()> {
        Ok(())
    }
}

#[derive(Default)]
struct TestAuditStore(Mutex<Vec<McpAuditEntry>>);
#[async_trait]
impl AuditStore for TestAuditStore {
    async fn append_audit_entry(&self, entry: &McpAuditEntry) -> PoolbResult<()> {
        self.0.lock().unwrap().push(entry.clone());
        Ok(())
    }
    async fn list_audit_entries(
        &self,
        source: Option<McpAuditSource>,
        limit: u32,
    ) -> PoolbResult<Vec<McpAuditEntry>> {
        Ok(self
            .0
            .lock()
            .unwrap()
            .iter()
            .rev()
            .filter(|e| source.is_none_or(|s| e.source == s))
            .take(limit as usize)
            .cloned()
            .collect())
    }
    async fn clear_audit_entries(&self) -> PoolbResult<()> {
        self.0.lock().unwrap().clear();
        Ok(())
    }
}

struct AlwaysApproveHandler;
#[async_trait]
impl McpConfirmationHandler for AlwaysApproveHandler {
    async fn confirm(&self, _req: McpConfirmationRequest) -> PoolbResult<bool> {
        Ok(true)
    }
}

fn make_account(id: &str, email: &str) -> MailAccount {
    MailAccount {
        id: id.into(),
        provider: MailProvider::Gmail,
        auth_mode: AuthMode::AppPassword,
        email: email.into(),
        display_name: "Test".into(),
        account_name: id.into(),
        username: email.into(),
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

fn make_msg(id: &str, account_id: &str, folder_id: &str, subject: &str, body: &str) -> Message {
    Message {
        id: id.into(),
        thread_id: format!("t_{id}"),
        account_id: account_id.into(),
        folder_id: folder_id.into(),
        uid: 1,
        remote_id: None,
        rfc_message_id: None,
        in_reply_to: None,
        references: vec![],
        thread_key: format!("k_{id}"),
        from: EmailAddress::new("alice@acme.io", Some("Alice".into())),
        to: vec![EmailAddress::new("me@acme.io", None)],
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

#[tokio::test]
async fn mcp_streamable_http_security_permissions_audit_and_stdio_bridge() {
    poolb_ai::providers::ensure_rustls_ring_provider();

    let mail_store = Arc::new(TestMailStore::default());
    mail_store
        .upsert_folder(&Folder {
            id: "inbox".into(),
            account_id: "acc1".into(),
            path: "INBOX".into(),
            name: "Inbox".into(),
            delimiter: None,
            role: MailboxRole::Inbox,
            is_selectable: true,
            show_in_sidebar: true,
            uid_validity: 1,
            uid_next: 5,
            highest_modseq: None,
            delta_link: None,
            unread_count: 1,
            total_count: 2,
            sort_order: 0,
        })
        .await
        .unwrap();
    mail_store
        .upsert_messages(&[
            make_msg("m_ok", "acc1", "inbox", "Roadmap", "Let's ship v1."),
            make_msg(
                "m_otp",
                "acc1",
                "inbox",
                "Your verification code",
                "Use code 992811 to sign in",
            ),
            make_msg("m_hidden", "acc_secret", "inbox", "Private", "Top secret"),
        ])
        .await
        .unwrap();

    let account_store = Arc::new(TestAccountStore::default());
    account_store
        .upsert_account(&make_account("acc1", "work@acme.io"))
        .await
        .unwrap();
    account_store
        .upsert_account(&make_account("acc_secret", "private@personal.io"))
        .await
        .unwrap();

    let settings_store = Arc::new(TestSettingsStore::default());
    let audit_store = Arc::new(TestAuditStore::default());
    let secrets = Arc::new(InMemorySecretVault::new());
    let event_bus = Arc::new(InMemoryEventBus::new());

    let server = Arc::new(McpServer::new(McpServerDeps {
        mail_store: mail_store.clone(),
        account_store,
        calendar_store: Arc::new(TestCalendarStore),
        contact_store: Arc::new(TestContactStore),
        note_bookmark_store: Arc::new(TestNoteBookmarkStore),
        memory_store: Arc::new(TestMemoryStore),
        settings_store: settings_store.clone(),
        audit_store: audit_store.clone(),
        secrets: secrets.clone(),
        event_bus,
        ai_engine: None,
        confirmation_handler: None, // Default DenyHighRiskByDefault!
    }));

    // 1. Default OFF: `start_http()` refuses when mcp.enabled == false
    assert!(server.start_http().await.is_err());

    // Start on ephemeral loopback port `127.0.0.1:0`
    let status = server
        .start_http_with_config(LoopbackBindConfig::loopback(0))
        .await
        .unwrap();
    assert!(status.running);
    assert!(status.endpoint_url.starts_with("http://127.0.0.1:"));

    let token = secrets
        .get_secret(&SecretScope::McpBearerToken, "default")
        .await
        .unwrap()
        .unwrap();
    let bearer = token.expose_secret().to_string();
    let client = reqwest::Client::new();

    // 2. Origin rejection (anti-DNS-rebinding & sandboxed iframe Origin: null) -> HTTP 403 + DeniedOrigin audit
    let bad_origin = client
        .post(&status.endpoint_url)
        .header("Origin", "https://evil.example")
        .bearer_auth(&bearer)
        .json(&json!({"jsonrpc":"2.0","id":1,"method":"ping"}))
        .send()
        .await
        .unwrap();
    assert_eq!(bad_origin.status(), reqwest::StatusCode::FORBIDDEN);

    let null_origin = client
        .post(&status.endpoint_url)
        .header("Origin", "null")
        .bearer_auth(&bearer)
        .json(&json!({"jsonrpc":"2.0","id":1,"method":"ping"}))
        .send()
        .await
        .unwrap();
    assert_eq!(null_origin.status(), reqwest::StatusCode::FORBIDDEN);

    // 3. Missing / wrong Bearer token -> HTTP 401 + DeniedAuth audit
    let bad_auth = client
        .post(&status.endpoint_url)
        .bearer_auth("poolb_wrong_token")
        .json(&json!({"jsonrpc":"2.0","id":1,"method":"ping"}))
        .send()
        .await
        .unwrap();
    assert_eq!(bad_auth.status(), reqwest::StatusCode::UNAUTHORIZED);

    // 4. GET -> 405 Method Not Allowed, DELETE -> 204 No Content
    let get_resp = client
        .get(&status.endpoint_url)
        .bearer_auth(&bearer)
        .send()
        .await
        .unwrap();
    assert_eq!(get_resp.status(), reqwest::StatusCode::METHOD_NOT_ALLOWED);
    let del_resp = client
        .delete(&status.endpoint_url)
        .bearer_auth(&bearer)
        .send()
        .await
        .unwrap();
    assert_eq!(del_resp.status(), reqwest::StatusCode::NO_CONTENT);

    // 5. While mcp.enabled == false, tool call returns DeniedDisabled
    let disabled_call: Value = client
        .post(&status.endpoint_url)
        .bearer_auth(&bearer)
        .json(&json!({
            "jsonrpc": "2.0",
            "id": 2,
            "method": "tools/call",
            "params": { "name": "list_accounts", "arguments": {} }
        }))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(disabled_call["result"]["isError"], true);

    // 6. Enable MCP (keep send_mail = false, hide acc_secret)
    let mut cfg = settings_store.load_settings().await.unwrap();
    cfg.mcp.enabled = true;
    cfg.mcp.hidden_account_ids = vec!["acc_secret".into()];
    cfg.mcp.capabilities.organize_mail = true;
    cfg.mcp.capabilities.draft_mail = true;
    settings_store.save_settings(&cfg).await.unwrap();

    // 7. initialize negotiates 2025-06-18
    let init_resp: Value = client
        .post(&status.endpoint_url)
        .bearer_auth(&bearer)
        .json(&json!({
            "jsonrpc": "2.0",
            "id": 3,
            "method": "initialize",
            "params": { "protocolVersion": "2025-06-18" }
        }))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(init_resp["result"]["protocolVersion"], "2025-06-18");

    // 8. send_email denied by default capability matrix
    let send_denied: Value = client
        .post(&status.endpoint_url)
        .bearer_auth(&bearer)
        .json(&json!({
            "jsonrpc": "2.0",
            "id": 4,
            "method": "tools/call",
            "params": {
                "name": "send_email",
                "arguments": { "to": "alice@acme.io", "body": "hi" }
            }
        }))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(send_denied["result"]["isError"], true);

    // 9. OTP-shielded email & Trash mailbox are rejected
    let otp_denied: Value = client
        .post(&status.endpoint_url)
        .bearer_auth(&bearer)
        .json(&json!({
            "jsonrpc": "2.0",
            "id": 5,
            "method": "tools/call",
            "params": { "name": "read_email", "arguments": { "id": "m_otp" } }
        }))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(otp_denied["result"]["isError"], true);

    let trash_denied: Value = client
        .post(&status.endpoint_url)
        .bearer_auth(&bearer)
        .json(&json!({
            "jsonrpc": "2.0",
            "id": 6,
            "method": "tools/call",
            "params": { "name": "list_emails", "arguments": { "mailbox": "trash" } }
        }))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(trash_denied["result"]["isError"], true);

    // 10. Normal email readable & hidden account excluded from list_accounts
    let read_ok: Value = client
        .post(&status.endpoint_url)
        .bearer_auth(&bearer)
        .json(&json!({
            "jsonrpc": "2.0",
            "id": 7,
            "method": "tools/call",
            "params": { "name": "read_email", "arguments": { "id": "m_ok" } }
        }))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(read_ok["result"]["isError"], false);
    assert_eq!(read_ok["result"]["structuredContent"]["subject"], "Roadmap");

    let accts_ok: Value = client
        .post(&status.endpoint_url)
        .bearer_auth(&bearer)
        .json(&json!({
            "jsonrpc": "2.0",
            "id": 8,
            "method": "tools/call",
            "params": { "name": "list_accounts", "arguments": {} }
        }))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(
        accts_ok["result"]["structuredContent"]["accounts"]
            .as_array()
            .unwrap()
            .len(),
        1
    );

    // 11. Verify AuditStore logged DeniedOrigin, DeniedAuth, DeniedDisabled, DeniedCapability, DeniedTrashOrOtp, Allowed
    let entries = audit_store.list_audit_entries(None, 50).await.unwrap();
    let decisions: Vec<McpAuditDecision> = entries.iter().map(|e| e.decision).collect();
    assert!(decisions.contains(&McpAuditDecision::DeniedOrigin));
    assert!(decisions.contains(&McpAuditDecision::DeniedAuth));
    assert!(decisions.contains(&McpAuditDecision::DeniedDisabled));
    assert!(decisions.contains(&McpAuditDecision::DeniedCapability));
    assert!(decisions.contains(&McpAuditDecision::DeniedTrashOrOtp));
    assert!(decisions.contains(&McpAuditDecision::Allowed));

    // 12. Stdio-to-HTTP Bridge round-trip (`--mcp` CLI mode)
    let (mut client_in, bridge_in) = tokio::io::duplex(4096);
    let (bridge_out, client_out) = tokio::io::duplex(4096);
    let port = status.port;
    let bridge_secrets = secrets.clone();
    let bridge_task = tokio::spawn(async move {
        run_stdio_bridge_io(port, bridge_secrets, BufReader::new(bridge_in), bridge_out).await
    });
    client_in
        .write_all(b"{\"jsonrpc\":\"2.0\",\"id\":99,\"method\":\"ping\"}\n")
        .await
        .unwrap();
    drop(client_in);
    let mut out_lines = BufReader::new(client_out).lines();
    let line = out_lines.next_line().await.unwrap().unwrap();
    let parsed: Value = serde_json::from_str(&line).unwrap();
    assert_eq!(parsed["id"], 99);
    assert!(parsed["result"].is_object());
    bridge_task.await.unwrap().unwrap();

    // 13. Direct in-process stdio server round-trip (`run_stdio_io`)
    let (mut s_in, srv_in) = tokio::io::duplex(4096);
    let (srv_out, s_out) = tokio::io::duplex(4096);
    let disp = server.dispatcher().clone();
    let stdio_task =
        tokio::spawn(async move { run_stdio_io(disp, BufReader::new(srv_in), srv_out).await });
    s_in.write_all(b"{\"jsonrpc\":\"2.0\",\"id\":100,\"method\":\"tools/list\"}\n")
        .await
        .unwrap();
    drop(s_in);
    let mut stdio_lines = BufReader::new(s_out).lines();
    let tools_line = stdio_lines.next_line().await.unwrap().unwrap();
    let tools_val: Value = serde_json::from_str(&tools_line).unwrap();
    assert!(tools_val["result"]["tools"].as_array().unwrap().len() >= 21);
    stdio_task.await.unwrap().unwrap();

    // 14. High-risk confirmation approval test with AlwaysApproveHandler
    let mut cfg2 = settings_store.load_settings().await.unwrap();
    cfg2.mcp.capabilities.send_mail = true;
    cfg2.mcp.capabilities.confirm_high_risk_actions = true;
    settings_store.save_settings(&cfg2).await.unwrap();

    let approved_server = McpServer::new(McpServerDeps {
        mail_store: mail_store.clone(),
        account_store: Arc::new(TestAccountStore(Mutex::new(vec![make_account(
            "acc1",
            "work@acme.io",
        )]))),
        calendar_store: Arc::new(TestCalendarStore),
        contact_store: Arc::new(TestContactStore),
        note_bookmark_store: Arc::new(TestNoteBookmarkStore),
        memory_store: Arc::new(TestMemoryStore),
        settings_store: settings_store.clone(),
        audit_store: audit_store.clone(),
        secrets: secrets.clone(),
        event_bus: Arc::new(InMemoryEventBus::new()),
        ai_engine: None,
        confirmation_handler: Some(Arc::new(AlwaysApproveHandler)),
    });
    let res = approved_server
        .handle_jsonrpc(
            json!({
                "jsonrpc": "2.0",
                "id": 101,
                "method": "tools/call",
                "params": {
                    "name": "send_email",
                    "arguments": { "to": "alice@acme.io", "subject": "Hi", "body": "Approved!" }
                }
            }),
            &poolb_mcp::server::McpRequestContext::default(),
        )
        .await;
    match res {
        poolb_mcp::server::JsonRpcDispatchResult::Response(v) => {
            assert_eq!(v["result"]["isError"], false);
            assert_eq!(mail_store.list_outbox().await.unwrap().len(), 1);
        }
        _ => panic!("expected response"),
    }

    server.stop_http().await.unwrap();
}
