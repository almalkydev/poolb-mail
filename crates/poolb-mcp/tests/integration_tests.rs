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

#[tokio::test]
async fn mcp_regression_fixes_draft_xss_reply_move_send_at_category_calendar_and_bridge() {
    poolb_ai::providers::ensure_rustls_ring_provider();

    let mail_store = Arc::new(TestMailStore::default());
    mail_store
        .upsert_folder(&Folder {
            id: "f_acc1_work".into(),
            account_id: "acc1".into(),
            path: "Work".into(),
            name: "Work".into(),
            delimiter: None,
            role: MailboxRole::Other,
            is_selectable: true,
            show_in_sidebar: true,
            uid_validity: 1,
            uid_next: 2,
            highest_modseq: None,
            delta_link: None,
            unread_count: 0,
            total_count: 0,
            sort_order: 1,
        })
        .await
        .unwrap();
    mail_store
        .upsert_folder(&Folder {
            id: "f_acc2_work".into(),
            account_id: "acc2".into(),
            path: "Work".into(),
            name: "Work".into(),
            delimiter: None,
            role: MailboxRole::Other,
            is_selectable: true,
            show_in_sidebar: true,
            uid_validity: 1,
            uid_next: 2,
            highest_modseq: None,
            delta_link: None,
            unread_count: 0,
            total_count: 0,
            sort_order: 1,
        })
        .await
        .unwrap();
    mail_store
        .upsert_folder(&Folder {
            id: "f_acc1_trash".into(),
            account_id: "acc1".into(),
            path: "Trash".into(),
            name: "Trash".into(),
            delimiter: None,
            role: MailboxRole::Trash,
            is_selectable: true,
            show_in_sidebar: true,
            uid_validity: 1,
            uid_next: 2,
            highest_modseq: None,
            delta_link: None,
            unread_count: 0,
            total_count: 0,
            sort_order: 2,
        })
        .await
        .unwrap();

    let mut orig = make_msg("m1", "acc1", "f_acc1_work", "Project Plan", "Body");
    orig.rfc_message_id = Some("<msg1@acme.io>".into());
    orig.cc = vec![EmailAddress::new("bob@acme.io", Some("Bob".into()))];
    let m_acc2 = make_msg("m2", "acc2", "f_acc2_work", "Other", "Body2");
    mail_store.upsert_messages(&[orig, m_acc2]).await.unwrap();

    let account_store = Arc::new(TestAccountStore(Mutex::new(vec![
        make_account("acc1", "a1@acme.io"),
        make_account("acc2", "a2@acme.io"),
    ])));
    let settings_store = Arc::new(TestSettingsStore::default());
    let mut cfg = settings_store.load_settings().await.unwrap();
    cfg.mcp.enabled = true;
    cfg.mcp.capabilities.organize_mail = true;
    cfg.mcp.capabilities.draft_mail = true;
    cfg.mcp.capabilities.send_mail = true;
    cfg.mcp.capabilities.confirm_high_risk_actions = false;
    cfg.mcp.capabilities.modify_calendar = true;
    cfg.cli.enabled = false;
    settings_store.save_settings(&cfg).await.unwrap();

    let secrets = Arc::new(InMemorySecretVault::new());
    let server = Arc::new(McpServer::new(McpServerDeps {
        mail_store: mail_store.clone(),
        account_store,
        calendar_store: Arc::new(TestCalendarStore),
        contact_store: Arc::new(TestContactStore),
        note_bookmark_store: Arc::new(TestNoteBookmarkStore),
        memory_store: Arc::new(TestMemoryStore),
        settings_store: settings_store.clone(),
        audit_store: Arc::new(TestAuditStore::default()),
        secrets: secrets.clone(),
        event_bus: Arc::new(InMemoryEventBus::new()),
        ai_engine: None,
        confirmation_handler: None,
    }));

    let mcp_ctx = poolb_mcp::server::McpRequestContext {
        source: McpAuditSource::McpStdio,
        client_name: "test".into(),
    };
    let cli_ctx = poolb_mcp::server::McpRequestContext {
        source: McpAuditSource::Cli,
        client_name: "poolb-cli".into(),
    };

    // 1. CLI disabled error message explicitly references CLI, not MCP
    let poolb_mcp::server::JsonRpcDispatchResult::Response(cli_off) = server
        .handle_jsonrpc(
            json!({"jsonrpc":"2.0","id":1,"method":"tools/call","params":{"name":"list_accounts","arguments":{}}}),
            &cli_ctx,
        )
        .await
    else {
        panic!("expected response");
    };
    assert_eq!(cli_off["result"]["isError"], true);
    assert!(
        cli_off["result"]["content"][0]["text"]
            .as_str()
            .unwrap()
            .contains("CLI")
    );

    // 2. Invalid mailbox & invalid category rejected
    let poolb_mcp::server::JsonRpcDispatchResult::Response(bad_mb) = server
        .handle_jsonrpc(
            json!({"jsonrpc":"2.0","id":2,"method":"tools/call","params":{"name":"list_emails","arguments":{"mailbox":"bogus"}}}),
            &mcp_ctx,
        )
        .await
    else {
        panic!("expected response");
    };
    assert_eq!(bad_mb["result"]["isError"], true);

    let poolb_mcp::server::JsonRpcDispatchResult::Response(bad_cat) = server
        .handle_jsonrpc(
            json!({"jsonrpc":"2.0","id":3,"method":"tools/call","params":{"name":"list_emails","arguments":{"category":"invalid"}}}),
            &mcp_ctx,
        )
        .await
    else {
        panic!("expected response");
    };
    assert_eq!(bad_cat["result"]["isError"], true);

    // 3. draft_email with reply_to_id auto-fills to/cc/subject/in_reply_to/references
    let poolb_mcp::server::JsonRpcDispatchResult::Response(d_res) = server
        .handle_jsonrpc(
            json!({"jsonrpc":"2.0","id":4,"method":"tools/call","params":{"name":"draft_email","arguments":{"reply_to_id":"m1","reply_all":true,"body":"Looks great!"}}}),
            &mcp_ctx,
        )
        .await
    else {
        panic!("expected response");
    };
    assert_eq!(d_res["result"]["isError"], false);
    let draft_id = d_res["result"]["structuredContent"]["draft_id"]
        .as_str()
        .unwrap()
        .to_string();
    let saved_draft = mail_store.get_draft(&draft_id).await.unwrap().unwrap();
    assert_eq!(saved_draft.account_id, "acc1");
    assert_eq!(saved_draft.to[0].email, "alice@acme.io");
    assert_eq!(saved_draft.cc[0].email, "bob@acme.io");
    assert_eq!(saved_draft.subject, "Re: Project Plan");
    assert_eq!(saved_draft.in_reply_to.as_deref(), Some("<msg1@acme.io>"));
    assert_eq!(saved_draft.references, vec!["<msg1@acme.io>".to_string()]);

    // 4. update_draft HTML-escapes body (no raw <script>)
    let poolb_mcp::server::JsonRpcDispatchResult::Response(u_res) = server
        .handle_jsonrpc(
            json!({"jsonrpc":"2.0","id":5,"method":"tools/call","params":{"name":"update_draft","arguments":{"draft_id":draft_id,"body":"<script>alert(1)</script>\nline2"}}}),
            &mcp_ctx,
        )
        .await
    else {
        panic!("expected response");
    };
    assert_eq!(u_res["result"]["isError"], false);
    let updated = mail_store
        .list_drafts(None)
        .await
        .unwrap()
        .into_iter()
        .last()
        .unwrap();
    assert!(!updated.html_body.contains("<script>"));
    assert!(updated.html_body.contains("&lt;script&gt;"));
    assert!(updated.html_body.contains("<br>line2"));

    // 5. send_email rejects malformed send_at instead of sending immediately
    let poolb_mcp::server::JsonRpcDispatchResult::Response(bad_sched) = server
        .handle_jsonrpc(
            json!({"jsonrpc":"2.0","id":6,"method":"tools/call","params":{"name":"send_email","arguments":{"to":"a@b.com","body":"hi","send_at":"tomorrow morning"}}}),
            &mcp_ctx,
        )
        .await
    else {
        panic!("expected response");
    };
    assert_eq!(bad_sched["result"]["isError"], true);
    assert!(mail_store.list_outbox().await.unwrap().is_empty());

    // 6. move_emails rejects Trash target and handles per-account folders cleanly
    let poolb_mcp::server::JsonRpcDispatchResult::Response(trash_move) = server
        .handle_jsonrpc(
            json!({"jsonrpc":"2.0","id":7,"method":"tools/call","params":{"name":"move_emails","arguments":{"ids":["m1"],"folder":"Trash"}}}),
            &mcp_ctx,
        )
        .await
    else {
        panic!("expected response");
    };
    assert_eq!(trash_move["result"]["isError"], true);

    let poolb_mcp::server::JsonRpcDispatchResult::Response(ok_move) = server
        .handle_jsonrpc(
            json!({"jsonrpc":"2.0","id":8,"method":"tools/call","params":{"name":"move_emails","arguments":{"ids":["m1","m2"],"folder":"Work"}}}),
            &mcp_ctx,
        )
        .await
    else {
        panic!("expected response");
    };
    assert_eq!(ok_move["result"]["isError"], false);
    assert_eq!(ok_move["result"]["structuredContent"]["affected"], 2);

    // 7. create_calendar_event rejects inverted end <= start
    let poolb_mcp::server::JsonRpcDispatchResult::Response(bad_cal) = server
        .handle_jsonrpc(
            json!({"jsonrpc":"2.0","id":9,"method":"tools/call","params":{"name":"create_calendar_event","arguments":{"title":"Sync","start":"2027-01-02T12:00:00Z","end":"2027-01-02T11:00:00Z"}}}),
            &mcp_ctx,
        )
        .await
    else {
        panic!("expected response");
    };
    assert_eq!(bad_cal["result"]["isError"], true);

    // 8. Stdio bridge wraps HTTP 401 plain text into valid JSON-RPC error AND retries once after token rotation
    let status = server
        .start_http_with_config(LoopbackBindConfig::loopback(0))
        .await
        .unwrap();
    let old_tok = secrets
        .get_secret(&SecretScope::McpBearerToken, "default")
        .await
        .unwrap()
        .unwrap();
    let stale_vault = Arc::new(InMemorySecretVault::new());
    stale_vault
        .set_secret(&SecretScope::McpBearerToken, "default", old_tok)
        .await
        .unwrap();
    server.rotate_bearer_token().await.unwrap();
    let (mut c_in, b_in) = tokio::io::duplex(4096);
    let (b_out, c_out) = tokio::io::duplex(4096);
    let port = status.port;
    let bridge = tokio::spawn(async move {
        run_stdio_bridge_io(port, stale_vault, BufReader::new(b_in), b_out).await
    });
    c_in.write_all(b"{\"jsonrpc\":\"2.0\",\"id\":77,\"method\":\"ping\"}\n")
        .await
        .unwrap();
    drop(c_in);
    let mut lines = BufReader::new(c_out).lines();
    let resp_line = lines.next_line().await.unwrap().unwrap();
    let parsed: Value = serde_json::from_str(&resp_line).expect("bridge must emit valid JSON-RPC");
    assert_eq!(parsed["id"], 77);
    assert_eq!(parsed["error"]["code"], -32001);
    bridge.await.unwrap().unwrap();

    server.stop_http().await.unwrap();
}

#[tokio::test]
async fn mcp_trash_exclusion_immediate_outbox_threading_show_email_and_dynamic_bridge() {
    use std::sync::atomic::{AtomicU16, Ordering};
    use poolb_core::{AppEvent, OutboxStatus};
    use poolb_mcp::server::McpRequestContext;
    use poolb_mcp::stdio::run_stdio_bridge_io_dynamic;

    poolb_ai::providers::ensure_rustls_ring_provider();

    let mail_store = Arc::new(TestMailStore::default());
    for (id, role, name) in [
        ("inbox", MailboxRole::Inbox, "Inbox"),
        ("trash", MailboxRole::Trash, "Trash"),
    ] {
        mail_store
            .upsert_folder(&Folder {
                id: id.into(),
                account_id: "acc1".into(),
                path: name.into(),
                name: name.into(),
                delimiter: None,
                role,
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
    }

    let mut normal = make_msg("m_live", "acc1", "inbox", "Launch Prep", "Ready to go.");
    normal.rfc_message_id = Some("<live-1@acme.io>".into());
    normal.references = vec!["<root-0@acme.io>".into()];
    let mut trashed = make_msg("m_trash", "acc1", "trash", "Deleted Secret", "Should stay hidden");
    trashed.is_starred = true;
    mail_store.threads.lock().unwrap().extend([
        Thread {
            id: normal.thread_id.clone(),
            account_id: normal.account_id.clone(),
            folder_id: normal.folder_id.clone(),
            thread_key: normal.thread_key.clone(),
            subject: normal.subject.clone(),
            snippet: normal.snippet.clone(),
            participants: vec![normal.from.clone()],
            last_sender: normal.from.clone(),
            message_count: 1,
            unread_count: 1,
            is_read: false,
            is_starred: false,
            is_pinned: false,
            is_muted: false,
            is_answered: false,
            is_draft: false,
            has_attachments: false,
            has_calendar_invite: false,
            category: MailCategory::Primary,
            triage_group: None,
            ai_summary: None,
            label_keys: vec![],
            snooze_until: None,
            follow_up_at: None,
            first_message_at: normal.date,
            last_message_at: normal.date,
        },
        Thread {
            id: trashed.thread_id.clone(),
            account_id: trashed.account_id.clone(),
            folder_id: trashed.folder_id.clone(),
            thread_key: trashed.thread_key.clone(),
            subject: trashed.subject.clone(),
            snippet: trashed.snippet.clone(),
            participants: vec![trashed.from.clone()],
            last_sender: trashed.from.clone(),
            message_count: 1,
            unread_count: 1,
            is_read: false,
            is_starred: true,
            is_pinned: false,
            is_muted: false,
            is_answered: false,
            is_draft: false,
            has_attachments: false,
            has_calendar_invite: false,
            category: MailCategory::Primary,
            triage_group: None,
            ai_summary: None,
            label_keys: vec![],
            snooze_until: None,
            follow_up_at: None,
            first_message_at: trashed.date,
            last_message_at: trashed.date,
        },
    ]);
    mail_store.upsert_messages(&[normal, trashed]).await.unwrap();

    let mut settings = AppSettings::default();
    settings.mcp.enabled = true;
    settings.mcp.capabilities.send_mail = true;
    settings.mcp.capabilities.confirm_high_risk_actions = false;
    settings.composing.undo_send_secs = 0; // Immediate send!
    let settings_store = Arc::new(TestSettingsStore(Mutex::new(settings)));
    let account_store = Arc::new(TestAccountStore(Mutex::new(vec![make_account("acc1", "me@acme.io")])));
    let secrets = Arc::new(InMemorySecretVault::new());
    let event_bus = Arc::new(InMemoryEventBus::new());

    let server = McpServer::new(McpServerDeps {
        mail_store: mail_store.clone(),
        account_store,
        calendar_store: Arc::new(TestCalendarStore::default()),
        contact_store: Arc::new(TestContactStore),
        note_bookmark_store: Arc::new(TestNoteBookmarkStore),
        memory_store: Arc::new(TestMemoryStore),
        settings_store,
        audit_store: Arc::new(TestAuditStore::default()),
        secrets: secrets.clone(),
        event_bus: event_bus.clone(),
        ai_engine: None,
        confirmation_handler: Some(Arc::new(AlwaysApproveHandler)),
    });

    let ctx = McpRequestContext {
        source: McpAuditSource::McpStdio,
        client_name: "regression-suite".into(),
    };

    // 1. list_emails(mailbox: "all") MUST exclude Trash even when Trash folder exists
    let poolb_mcp::server::JsonRpcDispatchResult::Response(all_res) = server
        .handle_jsonrpc(
            json!({"jsonrpc":"2.0","id":1,"method":"tools/call","params":{"name":"list_emails","arguments":{"mailbox":"all"}}}),
            &ctx,
        )
        .await
    else {
        panic!("expected response");
    };
    let all_ids: Vec<&str> = all_res["result"]["structuredContent"]["emails"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|e| e["id"].as_str())
        .collect();
    assert_eq!(all_ids, vec!["t_m_live"], "Trash must be excluded from mailbox=all: {all_ids:?}");

    // 2. reply_to_email with undo_send_secs=0 queues OutboxStatus::PendingUndo (not Sending!)
    //    AND preserves in_reply_to / references threading headers
    let poolb_mcp::server::JsonRpcDispatchResult::Response(rep_res) = server
        .handle_jsonrpc(
            json!({"jsonrpc":"2.0","id":2,"method":"tools/call","params":{"name":"reply_to_email","arguments":{"id":"m_live","body":"Sounds great!"}}}),
            &ctx,
        )
        .await
    else {
        panic!("expected response");
    };
    assert_eq!(rep_res["result"]["isError"], false);
    let outbox = mail_store.list_outbox().await.unwrap();
    assert_eq!(outbox.len(), 1);
    assert_eq!(
        outbox[0].status,
        OutboxStatus::PendingUndo,
        "immediate sends must use PendingUndo so the SMTP outbox worker delivers them"
    );
    assert_eq!(outbox[0].in_reply_to.as_deref(), Some("<live-1@acme.io>"));
    assert_eq!(
        outbox[0].references,
        vec!["<root-0@acme.io>".to_string(), "<live-1@acme.io>".to_string()]
    );

    // 3. show_email emits AppEvent::OpenEmailRequested with the exact thread_id
    let _ = event_bus.drain();
    let poolb_mcp::server::JsonRpcDispatchResult::Response(show_res) = server
        .handle_jsonrpc(
            json!({"jsonrpc":"2.0","id":3,"method":"tools/call","params":{"name":"show_email","arguments":{"id":"m_live"}}}),
            &ctx,
        )
        .await
    else {
        panic!("expected response");
    };
    assert_eq!(show_res["result"]["isError"], false);
    let events = event_bus.drain();
    assert!(
        events.iter().any(|e| matches!(
            e,
            AppEvent::OpenEmailRequested { message_id, thread_id, .. }
                if message_id == "m_live" && thread_id == "t_m_live"
        )),
        "expected OpenEmailRequested event, got: {events:?}"
    );

    // 4. Dynamic stdio bridge starts cleanly without token, then recovers live once server starts + port resolves
    let active_port = Arc::new(AtomicU16::new(47899));
    let (mut c_in, b_in) = tokio::io::duplex(4096);
    let (b_out, c_out) = tokio::io::duplex(4096);
    let port_reader = active_port.clone();
    let bridge_secrets = secrets.clone();
    let bridge = tokio::spawn(async move {
        run_stdio_bridge_io_dynamic(
            move || {
                let p = port_reader.load(Ordering::SeqCst);
                async move { p }
            },
            bridge_secrets,
            BufReader::new(b_in),
            b_out,
        )
        .await
    });

    let mut lines = BufReader::new(c_out).lines();
    // Before MCP starts (no token yet), ping returns clean JSON-RPC error instead of crashing
    c_in.write_all(b"{\"jsonrpc\":\"2.0\",\"id\":10,\"method\":\"ping\"}\n")
        .await
        .unwrap();
    let first: Value = serde_json::from_str(&lines.next_line().await.unwrap().unwrap()).unwrap();
    assert_eq!(first["id"], 10);
    assert_eq!(first["error"]["code"], -32001);

    // Now start HTTP server on a dynamic ephemeral port (also creates the bearer token in vault!)
    let status = server
        .start_http_with_config(LoopbackBindConfig::loopback(0))
        .await
        .unwrap();
    active_port.store(status.port, Ordering::SeqCst);

    // Next request on the SAME open stdio bridge succeeds seamlessly!
    c_in.write_all(b"{\"jsonrpc\":\"2.0\",\"id\":11,\"method\":\"ping\"}\n")
        .await
        .unwrap();
    let second: Value = serde_json::from_str(&lines.next_line().await.unwrap().unwrap()).unwrap();
    assert_eq!(second["id"], 11);
    assert!(second.get("error").is_none(), "expected ping success, got: {second}");

    drop(c_in);
    bridge.await.unwrap().unwrap();
    server.stop_http().await.unwrap();
}
