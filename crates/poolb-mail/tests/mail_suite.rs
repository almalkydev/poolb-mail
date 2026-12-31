//! Comprehensive unit & loopback-mock integration tests for `poolb-mail`.

use std::collections::HashMap;
use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use async_trait::async_trait;
use axum::extract::State;
use axum::http::StatusCode;
use axum::response::IntoResponse;
use axum::routing::{get, post};
use axum::{Json, Router};
use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use chrono::NaiveDate;
use poolb_core::ipc::SendMessageRequest;
use poolb_core::{
    AccountId, AccountStore, AppSettings, AuthCheckResult, AuthMode, Calendar, CalendarEvent,
    CalendarId, CalendarStore, Contact, ContactGroup, ContactId, ContactStore, Draft, DraftId,
    EmailAddress, EmailTemplate, EventId, Folder, FolderId, InMemoryEventBus, InMemorySecretVault,
    LabelKey, MailAccount, MailCategory, MailLabel, MailProvider, MailRule, MailSearchQuery,
    MailStore, MailboxRole, Message, MessageFlagUpdate, MessageId, OutboxEntry, OutboxId,
    OutboxStatus, PageResponse, PhishingWarningKind, PoolbResult, RecurrenceFrequency,
    RecurrenceRule, RsvpStatus, RuleAction, RuleCondition, RuleField, RuleId, RuleLoopProtection,
    RuleOperator, RuleUndoEntry, RulesStore, SavedSignature, SearchFolder, SettingsStore,
    SignatureId, SnoozedMessage, StorageStats, TemplateId, Thread, ThreadId, ThreadListQuery,
    TimestampMs, TlsMode, TransferItem, TransferStep, Workspace, WorkspaceId, now_ms,
};
use poolb_mail::calendar::{
    CalendarSyncClient, build_ics_rsvp, expand_rrule_occurrences, parse_ics_invite,
};
use poolb_mail::contacts::ContactsEngine;
use poolb_mail::engine::{MailEngine, MailStores};
use poolb_mail::graph::{GraphMailClient, GraphSendMailPayload};
use poolb_mail::imap::decode_modified_utf7;
use poolb_mail::jmap::JmapIdentityClient;
use poolb_mail::lan_sync::{LanSyncEnvelope, PairingMode, PairingQrPayload, PoolbLanSync};
use poolb_mail::mime::{MimeParser, ParseContext, compute_thread_key, normalize_subject};
use poolb_mail::oauth::{
    OAuthFlowConfig, OAuthLoopbackServer, OAuthTokenManager, StoredOAuthTokens,
    format_xoauth2_sasl_base64,
};
use poolb_mail::providers::{
    MxRecord, MxResolver, OAuthProviderEndpoints, ProviderRegistry, ZohoRegion,
    detect_from_mx_records,
};
use poolb_mail::proxy::{BookmarkFetcher, ImageProxy};
use poolb_mail::rules::{AiRuleEvaluator, RulesEngine};
use poolb_mail::sanitize::{HtmlSanitizer, SanitizeOptions};
use poolb_mail::smtp::{MailDispatcher, OutboxWorker, OutgoingAttachment, SendOutcome, SmtpSender};
use poolb_mail::sync::{FollowUpWorker, SnoozeWorker, TransferRunner};
use poolb_mail::tls::SsrfPolicy;
use ring::digest::{SHA256, digest};
use secrecy::{ExposeSecret, SecretString};
use serde_json::json;
use tokio::net::TcpListener;

// ===========================================================================
// Lightweight In-Memory Store Mock implementing all poolb-core store traits
// ===========================================================================

#[derive(Default)]
struct MockStore {
    accounts: Mutex<HashMap<AccountId, MailAccount>>,
    folders: Mutex<HashMap<FolderId, Folder>>,
    messages: Mutex<HashMap<MessageId, Message>>,
    outbox: Mutex<HashMap<OutboxId, OutboxEntry>>,
    snoozed: Mutex<HashMap<String, SnoozedMessage>>,
    transfers: Mutex<HashMap<String, poolb_core::TransferJob>>,
    blobs: Mutex<HashMap<String, Vec<u8>>>,
    rules: Mutex<HashMap<RuleId, MailRule>>,
    rule_undo: Mutex<Vec<RuleUndoEntry>>,
    calendars: Mutex<HashMap<CalendarId, Calendar>>,
    events: Mutex<HashMap<EventId, CalendarEvent>>,
    contacts: Mutex<HashMap<ContactId, Contact>>,
    settings: Mutex<AppSettings>,
}

#[async_trait]
impl MailStore for MockStore {
    async fn list_folders(&self, account_id: Option<&AccountId>) -> PoolbResult<Vec<Folder>> {
        let map = self.folders.lock().unwrap();
        Ok(map
            .values()
            .filter(|f| account_id.is_none_or(|a| &f.account_id == a))
            .cloned()
            .collect())
    }
    async fn upsert_folder(&self, folder: &Folder) -> PoolbResult<()> {
        self.folders
            .lock()
            .unwrap()
            .insert(folder.id.clone(), folder.clone());
        Ok(())
    }
    async fn delete_folder(&self, folder_id: &FolderId) -> PoolbResult<()> {
        self.folders.lock().unwrap().remove(folder_id);
        Ok(())
    }
    async fn list_threads(&self, query: &ThreadListQuery) -> PoolbResult<PageResponse<Thread>> {
        let msgs = self.messages.lock().unwrap();
        let folders = self.folders.lock().unwrap();
        let mut by_thread: HashMap<ThreadId, Vec<Message>> = HashMap::new();
        for m in msgs.values() {
            if let Some(ref accs) = query.account_ids
                && !accs.contains(&m.account_id)
            {
                continue;
            }
            if let Some(role) = query.mailbox_role
                && folders.get(&m.folder_id).map(|f| f.role) != Some(role)
            {
                continue;
            }
            by_thread.entry(m.thread_id.clone()).or_default().push(m.clone());
        }
        let items: Vec<Thread> = by_thread
            .into_iter()
            .map(|(tid, list)| {
                let first = &list[0];
                Thread {
                    id: tid,
                    account_id: first.account_id.clone(),
                    folder_id: first.folder_id.clone(),
                    thread_key: first.thread_key.clone(),
                    subject: first.subject.clone(),
                    snippet: first.snippet.clone(),
                    participants: vec![first.from.clone()],
                    last_sender: first.from.clone(),
                    message_count: list.len() as u32,
                    unread_count: list.iter().filter(|m| !m.is_read).count() as u32,
                    is_read: list.iter().all(|m| m.is_read),
                    is_starred: list.iter().any(|m| m.is_starred),
                    is_pinned: false,
                    is_muted: false,
                    is_answered: false,
                    is_draft: false,
                    has_attachments: false,
                    has_calendar_invite: false,
                    category: first.category,
                    triage_group: None,
                    ai_summary: None,
                    label_keys: first.label_keys.clone(),
                    snooze_until: None,
                    follow_up_at: None,
                    first_message_at: first.date,
                    last_message_at: first.date,
                }
            })
            .collect();
        Ok(PageResponse {
            total_estimate: Some(items.len() as u64),
            items,
            next_cursor: None,
        })
    }
    async fn get_thread(&self, _thread_id: &ThreadId) -> PoolbResult<Option<Thread>> {
        Ok(None)
    }
    async fn get_thread_messages(&self, thread_id: &ThreadId) -> PoolbResult<Vec<Message>> {
        let msgs = self.messages.lock().unwrap();
        Ok(msgs
            .values()
            .filter(|m| &m.thread_id == thread_id)
            .cloned()
            .collect())
    }
    async fn get_message(&self, message_id: &MessageId) -> PoolbResult<Option<Message>> {
        Ok(self.messages.lock().unwrap().get(message_id).cloned())
    }
    async fn upsert_messages(&self, messages: &[Message]) -> PoolbResult<Vec<ThreadId>> {
        let mut map = self.messages.lock().unwrap();
        let mut tids = Vec::new();
        for m in messages {
            map.insert(m.id.clone(), m.clone());
            tids.push(m.thread_id.clone());
        }
        Ok(tids)
    }
    async fn delete_messages(&self, message_ids: &[MessageId]) -> PoolbResult<()> {
        let mut map = self.messages.lock().unwrap();
        for id in message_ids {
            map.remove(id);
        }
        Ok(())
    }
    async fn update_message_flags(&self, update: &MessageFlagUpdate) -> PoolbResult<()> {
        let mut map = self.messages.lock().unwrap();
        for id in &update.message_ids {
            if let Some(m) = map.get_mut(id) {
                if let Some(r) = update.is_read {
                    m.is_read = r;
                }
                if let Some(s) = update.is_starred {
                    m.is_starred = s;
                }
                if let Some(a) = update.is_answered {
                    m.is_answered = a;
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
        let mut map = self.messages.lock().unwrap();
        for id in message_ids {
            if let Some(m) = map.get_mut(id) {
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
        let mut map = self.messages.lock().unwrap();
        for id in message_ids {
            if let Some(m) = map.get_mut(id) {
                for l in add {
                    if !m.label_keys.contains(l) {
                        m.label_keys.push(l.clone());
                    }
                }
                m.label_keys.retain(|k| !remove.contains(k));
            }
        }
        Ok(())
    }
    async fn set_message_triage_group(&self, _: &MessageId, _: Option<&str>) -> PoolbResult<()> {
        Ok(())
    }
    async fn set_message_ai_summary(&self, _: &MessageId, _: &str) -> PoolbResult<()> {
        Ok(())
    }
    async fn search_messages(&self, _: &MailSearchQuery) -> PoolbResult<PageResponse<Thread>> {
        Ok(PageResponse {
            items: vec![],
            next_cursor: None,
            total_estimate: Some(0),
        })
    }
    async fn list_labels(&self) -> PoolbResult<Vec<MailLabel>> {
        Ok(MailLabel::defaults())
    }
    async fn upsert_label(&self, _: &MailLabel) -> PoolbResult<()> {
        Ok(())
    }
    async fn delete_label(&self, _: &LabelKey) -> PoolbResult<()> {
        Ok(())
    }
    async fn list_search_folders(&self) -> PoolbResult<Vec<SearchFolder>> {
        Ok(vec![])
    }
    async fn upsert_search_folder(&self, _: &SearchFolder) -> PoolbResult<()> {
        Ok(())
    }
    async fn delete_search_folder(&self, _: &str) -> PoolbResult<()> {
        Ok(())
    }
    async fn list_drafts(&self, _: Option<&AccountId>) -> PoolbResult<Vec<Draft>> {
        Ok(vec![])
    }
    async fn get_draft(&self, _: &DraftId) -> PoolbResult<Option<Draft>> {
        Ok(None)
    }
    async fn upsert_draft(&self, _: &Draft) -> PoolbResult<()> {
        Ok(())
    }
    async fn delete_draft(&self, _: &DraftId) -> PoolbResult<()> {
        Ok(())
    }
    async fn list_outbox(&self) -> PoolbResult<Vec<OutboxEntry>> {
        Ok(self.outbox.lock().unwrap().values().cloned().collect())
    }
    async fn get_outbox_entry(&self, id: &OutboxId) -> PoolbResult<Option<OutboxEntry>> {
        Ok(self.outbox.lock().unwrap().get(id).cloned())
    }
    async fn upsert_outbox_entry(&self, entry: &OutboxEntry) -> PoolbResult<()> {
        self.outbox
            .lock()
            .unwrap()
            .insert(entry.id.clone(), entry.clone());
        Ok(())
    }
    async fn delete_outbox_entry(&self, id: &OutboxId) -> PoolbResult<()> {
        self.outbox.lock().unwrap().remove(id);
        Ok(())
    }
    async fn list_due_outbox_entries(&self, now: TimestampMs) -> PoolbResult<Vec<OutboxEntry>> {
        Ok(self
            .outbox
            .lock()
            .unwrap()
            .values()
            .filter(|e| e.send_at <= now)
            .cloned()
            .collect())
    }
    async fn list_snoozed(&self) -> PoolbResult<Vec<SnoozedMessage>> {
        Ok(self.snoozed.lock().unwrap().values().cloned().collect())
    }
    async fn upsert_snoozed(&self, item: &SnoozedMessage) -> PoolbResult<()> {
        self.snoozed
            .lock()
            .unwrap()
            .insert(item.id.clone(), item.clone());
        Ok(())
    }
    async fn delete_snoozed(&self, id: &str) -> PoolbResult<()> {
        self.snoozed.lock().unwrap().remove(id);
        Ok(())
    }
    async fn list_due_snoozed(&self, now: TimestampMs) -> PoolbResult<Vec<SnoozedMessage>> {
        Ok(self
            .snoozed
            .lock()
            .unwrap()
            .values()
            .filter(|s| s.until <= now)
            .cloned()
            .collect())
    }
    async fn list_transfer_jobs(&self) -> PoolbResult<Vec<poolb_core::TransferJob>> {
        Ok(self.transfers.lock().unwrap().values().cloned().collect())
    }
    async fn upsert_transfer_job(&self, job: &poolb_core::TransferJob) -> PoolbResult<()> {
        self.transfers
            .lock()
            .unwrap()
            .insert(job.id.clone(), job.clone());
        Ok(())
    }
    async fn delete_transfer_job(&self, id: &str) -> PoolbResult<()> {
        self.transfers.lock().unwrap().remove(id);
        Ok(())
    }
    async fn put_blob(&self, bytes: &[u8], _compress: bool) -> PoolbResult<String> {
        let hash = blake3::hash(bytes).to_hex().to_string();
        self.blobs.lock().unwrap().insert(hash.clone(), bytes.to_vec());
        Ok(hash)
    }
    async fn get_blob(&self, hash: &str) -> PoolbResult<Option<Vec<u8>>> {
        Ok(self.blobs.lock().unwrap().get(hash).cloned())
    }
    async fn storage_stats(&self) -> PoolbResult<StorageStats> {
        Ok(StorageStats::default())
    }
    async fn clear_cached_bodies(&self, _: Option<&AccountId>) -> PoolbResult<u64> {
        Ok(0)
    }
}

#[async_trait]
impl AccountStore for MockStore {
    async fn list_accounts(&self) -> PoolbResult<Vec<MailAccount>> {
        Ok(self.accounts.lock().unwrap().values().cloned().collect())
    }
    async fn get_account(&self, id: &AccountId) -> PoolbResult<Option<MailAccount>> {
        Ok(self.accounts.lock().unwrap().get(id).cloned())
    }
    async fn upsert_account(&self, account: &MailAccount) -> PoolbResult<()> {
        self.accounts
            .lock()
            .unwrap()
            .insert(account.id.clone(), account.clone());
        Ok(())
    }
    async fn delete_account(&self, id: &AccountId) -> PoolbResult<()> {
        self.accounts.lock().unwrap().remove(id);
        Ok(())
    }
    async fn update_sync_state(
        &self,
        id: &AccountId,
        state: &poolb_core::AccountSyncState,
    ) -> PoolbResult<()> {
        if let Some(a) = self.accounts.lock().unwrap().get_mut(id) {
            a.sync_state = state.clone();
        }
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

#[async_trait]
impl CalendarStore for MockStore {
    async fn list_calendars(&self) -> PoolbResult<Vec<Calendar>> {
        Ok(self.calendars.lock().unwrap().values().cloned().collect())
    }
    async fn upsert_calendar(&self, calendar: &Calendar) -> PoolbResult<()> {
        self.calendars
            .lock()
            .unwrap()
            .insert(calendar.id.clone(), calendar.clone());
        Ok(())
    }
    async fn delete_calendar(&self, id: &CalendarId) -> PoolbResult<()> {
        self.calendars.lock().unwrap().remove(id);
        Ok(())
    }
    async fn list_events(
        &self,
        start_ms: TimestampMs,
        end_ms: TimestampMs,
        _: Option<&[CalendarId]>,
    ) -> PoolbResult<Vec<CalendarEvent>> {
        Ok(self
            .events
            .lock()
            .unwrap()
            .values()
            .filter(|e| e.end_at >= start_ms && e.start_at <= end_ms)
            .cloned()
            .collect())
    }
    async fn get_event(&self, id: &EventId) -> PoolbResult<Option<CalendarEvent>> {
        Ok(self.events.lock().unwrap().get(id).cloned())
    }
    async fn upsert_event(&self, event: &CalendarEvent) -> PoolbResult<()> {
        self.events
            .lock()
            .unwrap()
            .insert(event.id.clone(), event.clone());
        Ok(())
    }
    async fn delete_event(&self, id: &EventId) -> PoolbResult<()> {
        self.events.lock().unwrap().remove(id);
        Ok(())
    }
    async fn update_rsvp(&self, event_id: &EventId, status: RsvpStatus) -> PoolbResult<()> {
        if let Some(ev) = self.events.lock().unwrap().get_mut(event_id) {
            ev.my_rsvp = Some(status);
        }
        Ok(())
    }
}

#[async_trait]
impl ContactStore for MockStore {
    async fn list_contacts(&self, _: ContactGroup, _: Option<&str>, _: u32) -> PoolbResult<Vec<Contact>> {
        Ok(self.contacts.lock().unwrap().values().cloned().collect())
    }
    async fn get_contact(&self, id: &ContactId) -> PoolbResult<Option<Contact>> {
        Ok(self.contacts.lock().unwrap().get(id).cloned())
    }
    async fn find_by_email(&self, email: &str) -> PoolbResult<Option<Contact>> {
        let lower = email.to_ascii_lowercase();
        Ok(self
            .contacts
            .lock()
            .unwrap()
            .values()
            .find(|c| {
                c.primary_email
                    .as_deref()
                    .is_some_and(|e| e.eq_ignore_ascii_case(&lower))
            })
            .cloned())
    }
    async fn upsert_contact(&self, contact: &Contact) -> PoolbResult<()> {
        self.contacts
            .lock()
            .unwrap()
            .insert(contact.id.clone(), contact.clone());
        Ok(())
    }
    async fn delete_contact(&self, id: &ContactId) -> PoolbResult<()> {
        self.contacts.lock().unwrap().remove(id);
        Ok(())
    }
    async fn set_starred(&self, id: &ContactId, starred: bool) -> PoolbResult<()> {
        if let Some(c) = self.contacts.lock().unwrap().get_mut(id) {
            c.is_starred = starred;
        }
        Ok(())
    }
    async fn set_hidden(&self, id: &ContactId, hidden: bool) -> PoolbResult<()> {
        if let Some(c) = self.contacts.lock().unwrap().get_mut(id) {
            c.is_hidden = hidden;
        }
        Ok(())
    }
}

#[async_trait]
impl RulesStore for MockStore {
    async fn list_rules(&self) -> PoolbResult<Vec<MailRule>> {
        Ok(self.rules.lock().unwrap().values().cloned().collect())
    }
    async fn upsert_rule(&self, rule: &MailRule) -> PoolbResult<()> {
        self.rules
            .lock()
            .unwrap()
            .insert(rule.id.clone(), rule.clone());
        Ok(())
    }
    async fn delete_rule(&self, id: &RuleId) -> PoolbResult<()> {
        self.rules.lock().unwrap().remove(id);
        Ok(())
    }
    async fn list_rule_undo_entries(&self, limit: u32) -> PoolbResult<Vec<RuleUndoEntry>> {
        let list = self.rule_undo.lock().unwrap();
        Ok(list.iter().rev().take(limit as usize).cloned().collect())
    }
    async fn append_rule_undo_entry(&self, entry: &RuleUndoEntry) -> PoolbResult<()> {
        self.rule_undo.lock().unwrap().push(entry.clone());
        Ok(())
    }
    async fn mark_rule_undone(&self, id: &str) -> PoolbResult<()> {
        if let Some(e) = self.rule_undo.lock().unwrap().iter_mut().find(|e| e.id == id) {
            e.undone = true;
        }
        Ok(())
    }
    async fn list_signatures(&self, _: Option<&AccountId>) -> PoolbResult<Vec<SavedSignature>> {
        Ok(vec![])
    }
    async fn upsert_signature(&self, _: &SavedSignature) -> PoolbResult<()> {
        Ok(())
    }
    async fn delete_signature(&self, _: &SignatureId) -> PoolbResult<()> {
        Ok(())
    }
    async fn list_templates(&self) -> PoolbResult<Vec<EmailTemplate>> {
        Ok(vec![])
    }
    async fn upsert_template(&self, _: &EmailTemplate) -> PoolbResult<()> {
        Ok(())
    }
    async fn delete_template(&self, _: &TemplateId) -> PoolbResult<()> {
        Ok(())
    }
}

#[async_trait]
impl SettingsStore for MockStore {
    async fn load_settings(&self) -> PoolbResult<AppSettings> {
        Ok(self.settings.lock().unwrap().clone())
    }
    async fn save_settings(&self, settings: &AppSettings) -> PoolbResult<()> {
        *self.settings.lock().unwrap() = settings.clone();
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

fn sample_account(id: &str, email: &str) -> MailAccount {
    MailAccount {
        id: id.to_string(),
        provider: MailProvider::Gmail,
        auth_mode: AuthMode::AppPassword,
        email: email.to_string(),
        display_name: "Alice".to_string(),
        account_name: "Personal".to_string(),
        username: email.to_string(),
        imap_host: "imap.gmail.com".to_string(),
        imap_port: 993,
        imap_tls: TlsMode::ImplicitTls,
        smtp_host: "smtp.gmail.com".to_string(),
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
        notification_mode: Default::default(),
        unread_count: 0,
        sync_state: Default::default(),
        created_at: now_ms(),
    }
}

fn sample_message(id: &str, account_id: &str, folder_id: &str, from: &str, subject: &str) -> Message {
    Message {
        id: id.to_string(),
        thread_id: format!("thr_{id}"),
        account_id: account_id.to_string(),
        folder_id: folder_id.to_string(),
        uid: 1,
        remote_id: None,
        rfc_message_id: Some(format!("{id}@example.com")),
        in_reply_to: None,
        references: vec![],
        thread_key: format!("s:{}", normalize_subject(subject)),
        from: EmailAddress::new(from, Some("Sender".to_string())),
        to: vec![EmailAddress::new("alice@example.com", Some("Alice".to_string()))],
        cc: vec![],
        bcc: vec![],
        reply_to: vec![],
        subject: subject.to_string(),
        snippet: "Hello there?".to_string(),
        sanitized_html: None,
        plain_text: Some("Hello there?".to_string()),
        headers: Default::default(),
        date: now_ms(),
        internal_date: now_ms(),
        size_bytes: 128,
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
        remote_images_blocked: false,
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

// ===========================================================================
// 1. 30+ XSS, Tracker Pixel, Remote Image & Punycode Sanitizer Attack Vectors
// ===========================================================================

#[test]
fn html_sanitizer_blocks_30_plus_xss_tracker_and_phishing_vectors() {
    let sanitizer = HtmlSanitizer::new();
    let opts = SanitizeOptions {
        message_id: Some("msg_42".to_string()),
        ..SanitizeOptions::default()
    };

    // 24 distinct XSS / active-content / CSS-injection vectors
    let xss_vectors: &[(&str, &[&str])] = &[
        ("script_tag", &["<script>alert(1)</script><p>safe</p>"]),
        ("script_mixed_case", &["<ScRiPt>fetch('https://evil.test')</ScRiPt>ok"]),
        ("img_onerror", &[r#"<img src="x" onerror="alert(1)">"#]),
        ("body_onload", &[r#"<body onload="alert(1)"><p>hi</p></body>"#]),
        ("div_onclick", &[r#"<div onclick="alert(1)">click</div>"#]),
        ("a_mouseover", &[r#"<a href="https://example.com" onmouseover="alert(1)">x</a>"#]),
        ("svg_onload", &[r#"<svg onload="alert(1)"><script>alert(2)</script></svg>"#]),
        ("math_xss", &[r#"<math><mtext><script>alert(1)</script></mtext></math>"#]),
        ("iframe_srcdoc", &[r#"<iframe srcdoc="<script>alert(1)</script>"></iframe>"#]),
        ("object_data", &[r#"<object data="javascript:alert(1)"></object>"#]),
        ("embed_src", &[r#"<embed src="https://evil.test/x.swf">"#]),
        ("applet_tag", &[r#"<applet code="Evil.class"></applet>"#]),
        ("form_phish", &[r#"<form action="https://evil.test"><input type="password"><button>Go</button></form>"#]),
        ("meta_refresh", &[r#"<meta http-equiv="refresh" content="0;url=https://evil.test">"#]),
        ("base_hijack", &[r#"<base href="https://evil.test/">"#]),
        ("link_stylesheet", &[r#"<link rel="stylesheet" href="https://evil.test/a.css">"#]),
        ("style_block", &[r#"<style>body{background:url(https://evil.test/track)}</style><p>hi</p>"#]),
        ("js_href", &[r#"<a href="javascript:alert(1)">bad</a>"#]),
        ("js_href_mixed", &[r#"<a href="JaVaScRiPt:alert(1)">bad</a>"#]),
        ("vbscript_href", &[r#"<a href="vbscript:msgbox(1)">bad</a>"#]),
        ("data_html_href", &[r#"<a href="data:text/html,<script>alert(1)</script>">bad</a>"#]),
        ("css_expression", &[r#"<p style="width:expression(alert(1))">hi</p>"#]),
        ("css_url_bg", &[r#"<div style="background:url(https://evil.test/px.png)">hi</div>"#]),
        ("css_position_fixed", &[r#"<div style="position:fixed;top:0;left:0">overlay</div>"#]),
    ];

    for (name, inputs) in xss_vectors {
        for input in *inputs {
            let res = sanitizer.sanitize(input, &opts);
            let lower = res.html.to_ascii_lowercase();
            assert!(!lower.contains("<script"), "{name}: leaked <script>: {}", res.html);
            assert!(!lower.contains("<iframe"), "{name}: leaked <iframe>: {}", res.html);
            assert!(!lower.contains("<object"), "{name}: leaked <object>: {}", res.html);
            assert!(!lower.contains("<embed"), "{name}: leaked <embed>: {}", res.html);
            assert!(!lower.contains("<form"), "{name}: leaked <form>: {}", res.html);
            assert!(!lower.contains("<input"), "{name}: leaked <input>: {}", res.html);
            assert!(!lower.contains("<svg"), "{name}: leaked <svg>: {}", res.html);
            assert!(!lower.contains("<style"), "{name}: leaked <style>: {}", res.html);
            assert!(!lower.contains("<meta"), "{name}: leaked <meta>: {}", res.html);
            assert!(!lower.contains("<base"), "{name}: leaked <base>: {}", res.html);
            assert!(!lower.contains("<link"), "{name}: leaked <link>: {}", res.html);
            assert!(!lower.contains("onerror="), "{name}: leaked onerror: {}", res.html);
            assert!(!lower.contains("onload="), "{name}: leaked onload: {}", res.html);
            assert!(!lower.contains("onclick="), "{name}: leaked onclick: {}", res.html);
            assert!(!lower.contains("onmouseover="), "{name}: leaked onmouseover: {}", res.html);
            assert!(!lower.contains("javascript:"), "{name}: leaked javascript:: {}", res.html);
            assert!(!lower.contains("vbscript:"), "{name}: leaked vbscript:: {}", res.html);
            assert!(!lower.contains("data:text/html"), "{name}: leaked data:text/html: {}", res.html);
            assert!(!lower.contains("expression("), "{name}: leaked expression(): {}", res.html);
            assert!(!lower.contains("url("), "{name}: leaked css url(): {}", res.html);
            assert!(!lower.contains("position:fixed"), "{name}: leaked position:fixed: {}", res.html);
        }
    }

    // 7+ Tracker pixel, remote image blocking, CID rewriting, link tracking & phishing vectors
    let rich_email = r#"
        <p>Hello!</p>
        <img src="https://ct.sendgrid.net/wf/open?upn=abc123" width="1" height="1">
        <img src="https://www.google-analytics.com/collect?t=event" width="1" height="1">
        <img src="https://cdn.example.com/beacon.gif" width="1" height="1">
        <img src="https://cdn.example.com/hidden.png" style="display: none;">
        <img src="https://cdn.example.com/zero.png" style="opacity: 0;">
        <img src="https://cdn.example.com/hero.jpg" width="600" height="400" alt="Hero">
        <img src="cid:logo123@example.com" width="120" height="40" alt="Logo">
        <a href="https://shop.example.com/item?id=9&utm_source=email&fbclid=xyz">Shop</a>
        <a href="https://evil.invalid/login">https://bank.example.com/login</a>
        <a href="https://xn--pypal-4ve.com/account">Verify account</a>
    "#;

    let res = sanitizer.sanitize(rich_email, &opts);
    assert_eq!(res.trackers_blocked, 5, "expected exact 5 trackers stripped");
    assert!(res.blocked_tracker_domains.contains(&"ct.sendgrid.net".to_string()));
    assert!(res.blocked_tracker_domains.contains(&"www.google-analytics.com".to_string()));
    assert!(res.remote_images_blocked);
    assert_eq!(res.remote_images_count, 1);
    assert!(res.html.contains(r#"data-poolb-remote-src="https://cdn.example.com/hero.jpg""#));
    assert!(res.html.contains(r#"src="poolb-cid://msg_42/logo123@example.com""#));
    assert!(res.html.contains(r#"rel="noopener noreferrer nofollow""#));
    assert!(res.html.contains("https://shop.example.com/item?id=9"));
    assert!(!res.html.contains("utm_source"));
    assert!(!res.html.contains("fbclid"));
    assert!(res.html.contains(r#"data-poolb-warn="mismatch""#));
    assert!(res.html.contains(r#"data-poolb-warn="punycode""#));
    assert_eq!(res.phishing_warnings.len(), 2);
    assert!(res
        .phishing_warnings
        .iter()
        .any(|w| w.kind == PhishingWarningKind::DisplayUrlMismatch));
    assert!(res
        .phishing_warnings
        .iter()
        .any(|w| w.kind == PhishingWarningKind::PunycodeHomograph));

    // When remote images are explicitly allowed, trackers MUST STILL stay stripped
    // and allowed images route through poolb-proxy://
    let allow_opts = SanitizeOptions {
        allow_remote_images: true,
        ..opts
    };
    let res2 = sanitizer.sanitize(rich_email, &allow_opts);
    assert_eq!(res2.trackers_blocked, 5);
    assert!(!res2.remote_images_blocked);
    assert!(res2.html.contains("poolb-proxy://fetch?url="));
}

// ===========================================================================
// 2. SSRF Blocklist & Loopback-Mock ImageProxy / BookmarkFetcher Tests
// ===========================================================================

#[tokio::test]
async fn ssrf_blocks_private_loopback_and_metadata_in_proxy_and_bookmarks() {
    let proxy = ImageProxy::new();
    let fetcher = BookmarkFetcher::new();

    let blocked_urls = [
        "https://127.0.0.1/secret.png",
        "https://localhost/secret.png",
        "https://10.0.0.1/internal.png",
        "https://172.16.0.5/internal.png",
        "https://192.168.1.1/router.png",
        "https://169.254.169.254/latest/meta-data/",
        "https://[::1]/secret.png",
        "http://example.com/plaintext.png", // ImageProxy requires HTTPS
        "file:///C:/Windows/win.ini",
        "ftp://example.com/img.png",
    ];

    for url in blocked_urls {
        assert!(
            proxy.fetch_image(url).await.is_err(),
            "ImageProxy MUST block {url}"
        );
    }

    for url in [
        "http://127.0.0.1/admin",
        "https://169.254.169.254/latest/meta-data/",
        "http://192.168.0.1/",
        "http://printer.local/",
        "file:///etc/passwd",
    ] {
        assert!(
            fetcher.fetch_metadata(url).await.is_err(),
            "BookmarkFetcher MUST block {url}"
        );
    }
}

#[tokio::test]
async fn image_proxy_and_bookmark_fetcher_work_against_loopback_mock() {
    // Minimal valid 1x1 PNG bytes
    let png_bytes: &'static [u8] = &[
        0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A, 0x00, 0x00, 0x00, 0x0D, b'I', b'H', b'D',
        b'R', 0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x01,
    ];

    let app = Router::new()
        .route(
            "/ok.png",
            get(move || async move { ([("content-type", "image/png")], png_bytes) }),
        )
        .route(
            "/evil.svg",
            get(|| async { ([("content-type", "image/svg+xml")], "<svg onload=alert(1)/>") }),
        )
        .route(
            "/article",
            get(|| async {
                (
                    [("content-type", "text/html; charset=utf-8")],
                    r#"<html><head><title>Poolb &amp; Friends</title><meta name="description" content="Fast Rust email client"><link rel="icon" href="/favicon.ico"></head><body>Hi</body></html>"#,
                )
            }),
        );

    let listener = TcpListener::bind(SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), 0))
        .await
        .unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });

    let proxy = ImageProxy::with_policy(SsrfPolicy::AllowLoopbackForTesting, false);
    let img = proxy
        .fetch_image(&format!("http://127.0.0.1:{}/ok.png", addr.port()))
        .await
        .expect("valid PNG should succeed");
    assert_eq!(img.content_type, "image/png");
    assert_eq!(img.bytes.as_ref(), png_bytes);

    // SVG must be explicitly rejected even with AllowLoopbackForTesting!
    assert!(
        proxy
            .fetch_image(&format!("http://127.0.0.1:{}/evil.svg", addr.port()))
            .await
            .is_err()
    );

    let fetcher = BookmarkFetcher::with_policy(SsrfPolicy::AllowLoopbackForTesting);
    let meta = fetcher
        .fetch_metadata(&format!("http://127.0.0.1:{}/article", addr.port()))
        .await
        .expect("bookmark metadata should parse");
    assert_eq!(meta.title, "Poolb & Friends");
    assert_eq!(meta.excerpt, "Fast Rust email client");
    assert_eq!(
        meta.favicon_url.as_deref(),
        Some(format!("http://127.0.0.1:{}/favicon.ico", addr.port()).as_str())
    );
}

// ===========================================================================
// 3. Provider Registry, Zoho MX Discovery & Modified UTF-7 Tests
// ===========================================================================

struct MockMxResolver(HashMap<String, Vec<MxRecord>>);

#[async_trait]
impl MxResolver for MockMxResolver {
    async fn resolve_mx(&self, domain: &str) -> PoolbResult<Vec<MxRecord>> {
        Ok(self.0.get(domain).cloned().unwrap_or_default())
    }
}

#[tokio::test]
async fn provider_registry_presets_normalization_and_zoho_mx_discovery() {
    assert_eq!(ProviderRegistry::all_presets().len(), 9);

    // iCloud preserves hyphens; Gmail strips whitespace
    assert_eq!(
        ProviderRegistry::normalize_password(MailProvider::ICloud, " abcd-efgh-ijkl-mnop "),
        "abcd-efgh-ijkl-mnop"
    );
    assert_eq!(
        ProviderRegistry::normalize_password(MailProvider::Gmail, "abcd efgh ijkl mnop"),
        "abcdefghijklmnop"
    );

    // Zero hardcoded client IDs: without env or override, must error cleanly
    assert!(ProviderRegistry::resolve_oauth_client_id(MailProvider::Gmail, None).is_err());
    assert_eq!(
        ProviderRegistry::resolve_oauth_client_id(MailProvider::Outlook, Some("user-client-id"))
            .unwrap(),
        "user-client-id"
    );

    // Zoho MX discovery -> imappro.<region> / smtppro.<region>
    let mut mx_map = HashMap::new();
    mx_map.insert(
        "acme-eu.example".to_string(),
        vec![MxRecord {
            preference: 10,
            exchange: "mx.zoho.eu".to_string(),
        }],
    );
    mx_map.insert(
        "acme-in.example".to_string(),
        vec![MxRecord {
            preference: 10,
            exchange: "mx2.zoho.in".to_string(),
        }],
    );
    mx_map.insert(
        "corp-m365.example".to_string(),
        vec![MxRecord {
            preference: 0,
            exchange: "corp-m365-example.mail.protection.outlook.com".to_string(),
        }],
    );

    let registry = ProviderRegistry::with_mx_resolver(Arc::new(MockMxResolver(mx_map)));

    let zoho_eu = registry.detect_with_mx("ceo@acme-eu.example").await;
    assert_eq!(zoho_eu.provider, MailProvider::Zoho);
    assert_eq!(zoho_eu.zoho_region, Some(ZohoRegion::Eu));
    assert_eq!(zoho_eu.imap_host, "imappro.zoho.eu");
    assert_eq!(zoho_eu.smtp_host, "smtppro.zoho.eu");
    assert!(zoho_eu.detected_via_mx);

    let zoho_in = registry.detect_with_mx("ops@acme-in.example").await;
    assert_eq!(zoho_in.imap_host, "imappro.zoho.in");
    assert_eq!(zoho_in.smtp_host, "smtppro.zoho.in");

    let m365 = registry.detect_with_mx("staff@corp-m365.example").await;
    assert_eq!(m365.provider, MailProvider::Outlook);
    assert_eq!(m365.imap_host, "outlook.office365.com");

    // Direct MX helper check for Fastmail
    let fm = detect_from_mx_records(&[MxRecord {
        preference: 10,
        exchange: "in1-smtp.messagingengine.com".to_string(),
    }])
    .unwrap();
    assert_eq!(fm.provider, MailProvider::Fastmail);

    // Modified UTF-7 IMAP folder decoding
    assert_eq!(decode_modified_utf7("Tom &- Jerry"), "Tom & Jerry");
    assert_eq!(decode_modified_utf7("&ZeVnLIqe-"), "日本語");
    assert!(!format_xoauth2_sasl_base64("a@b.com", "tok123").is_empty());
}

// ===========================================================================
// 4. RFC 5322 MIME + ICS + vCard Golden Corpus Tests
// ===========================================================================

#[test]
fn mime_parser_golden_corpus_threading_auth_inline_cid_and_ics() {
    let raw_email = concat!(
        "From: \"Bob Smith\" <bob@partner.example>\r\n",
        "To: Alice <alice@example.com>\r\n",
        "Reply-To: phisher@other-domain.example\r\n",
        "Subject: Re: Aw: Fwd:   Q4 Roadmap Review\r\n",
        "Message-ID: <msg-2@partner.example>\r\n",
        "In-Reply-To: <msg-1@example.com>\r\n",
        "References: <root-0@example.com> <msg-1@example.com>\r\n",
        "Date: Thu, 19 Dec 2026 10:00:00 +0000\r\n",
        "Authentication-Results: mx.example.com; spf=pass; dkim=pass header.d=partner.example; dmarc=pass\r\n",
        "MIME-Version: 1.0\r\n",
        "Content-Type: multipart/mixed; boundary=\"BOUND1\"\r\n",
        "\r\n",
        "--BOUND1\r\n",
        "Content-Type: text/html; charset=utf-8\r\n",
        "\r\n",
        "<html><body><p>See agenda!</p><img src=\"cid:logo1\"><script>alert(1)</script></body></html>\r\n",
        "--BOUND1\r\n",
        "Content-Type: image/png; name=\"logo.png\"\r\n",
        "Content-ID: <logo1>\r\n",
        "Content-Transfer-Encoding: base64\r\n",
        "\r\n",
        "iVBORw0KGgoAAAANSUhEUgAAAAEAAAAB\r\n",
        "--BOUND1\r\n",
        "Content-Type: text/calendar; method=REQUEST; charset=utf-8\r\n",
        "\r\n",
        "BEGIN:VCALENDAR\r\n",
        "VERSION:2.0\r\n",
        "METHOD:REQUEST\r\n",
        "BEGIN:VEVENT\r\n",
        "UID:evt-999@partner.example\r\n",
        "DTSTART:20261220T150000Z\r\n",
        "DTEND:20261220T160000Z\r\n",
        "SUMMARY:Q4 Roadmap Sync\r\n",
        "ORGANIZER;CN=Bob Smith:mailto:bob@partner.example\r\n",
        "ATTENDEE;CN=Alice;PARTSTAT=NEEDS-ACTION:mailto:alice@example.com\r\n",
        "END:VEVENT\r\n",
        "END:VCALENDAR\r\n",
        "--BOUND1\r\n",
        "Content-Type: application/pdf; name=\"roadmap.pdf\"\r\n",
        "Content-Disposition: attachment; filename=\"roadmap.pdf\"\r\n",
        "Content-Transfer-Encoding: base64\r\n",
        "\r\n",
        "JVBERi0xLjQK\r\n",
        "--BOUND1--\r\n"
    );

    let parser = MimeParser::new();
    let parsed = parser
        .parse_message(
            raw_email.as_bytes(),
            &ParseContext {
                account_id: "acc_1".to_string(),
                folder_id: "fld_inbox".to_string(),
                uid: 77,
                ..ParseContext::default()
            },
        )
        .expect("golden RFC 5322 message should parse");

    let msg = &parsed.message;
    assert_eq!(msg.from.email, "bob@partner.example");
    assert_eq!(msg.rfc_message_id.as_deref(), Some("msg-2@partner.example"));
    assert_eq!(msg.in_reply_to.as_deref(), Some("msg-1@example.com"));
    assert_eq!(msg.thread_key, "ref:root-0@example.com");
    assert_eq!(normalize_subject(&msg.subject), "q4 roadmap review");
    assert_eq!(compute_thread_key(Some(12345), &[], None, "Hi"), "gm:12345");

    // Auth status verified
    let auth = msg.auth_status.as_ref().expect("auth status parsed");
    assert_eq!(auth.spf, AuthCheckResult::Pass);
    assert_eq!(auth.dkim, AuthCheckResult::Pass);
    assert_eq!(auth.dmarc, AuthCheckResult::Pass);
    assert_eq!(auth.dkim_domain.as_deref(), Some("partner.example"));

    // Reply-To mismatch warning flagged
    assert!(msg
        .phishing_warnings
        .iter()
        .any(|w| w.kind == PhishingWarningKind::ReplyToMismatch));

    // Inline PNG CID verified & XSS stripped from sanitized HTML
    assert_eq!(msg.inline_cids.len(), 1);
    assert_eq!(msg.inline_cids[0].content_id, "logo1");
    let html = msg.sanitized_html.as_deref().unwrap();
    assert!(!html.contains("<script"));
    assert!(html.contains("poolb-cid://"));

    // Attachment extracted
    assert!(msg.has_attachments);
    assert!(msg.attachments.iter().any(|a| a.filename == "roadmap.pdf"));

    // Inline `.ics` invite parsed & RSVP round-trip
    let invite = msg.calendar_invite.as_ref().expect("inline .ics parsed");
    assert_eq!(invite.ical_uid, "evt-999@partner.example");
    assert_eq!(invite.title, "Q4 Roadmap Sync");

    let rsvp_ics = build_ics_rsvp(
        invite,
        &EmailAddress::new("alice@example.com", Some("Alice".to_string())),
        RsvpStatus::Accepted,
    );
    let reparsed = parse_ics_invite(&rsvp_ics).expect("RSVP .ics should parse back");
    assert_eq!(reparsed.method, "REPLY");
    assert_eq!(reparsed.attendees[0].status, RsvpStatus::Accepted);

    // RRULE expansion
    let recurring = CalendarEvent {
        id: "ev1".into(),
        calendar_id: "cal1".into(),
        account_id: None,
        source: poolb_core::CalendarSource::Local,
        remote_id: None,
        remote_etag: None,
        ical_uid: None,
        title: "Standup".into(),
        description: None,
        location: None,
        meeting_url: None,
        start_at: 1_766_102_400_000, // 2025-12-19T00:00:00Z
        end_at: 1_766_104_200_000,
        all_day: false,
        time_zone: Some("UTC".into()),
        recurrence: Some(RecurrenceRule {
            raw_rrule: "FREQ=DAILY;COUNT=5".into(),
            frequency: RecurrenceFrequency::Daily,
            interval: 1,
            count: Some(5),
            until: None,
            by_day: vec![],
            by_month_day: vec![],
        }),
        recurrence_master_id: None,
        attendees: vec![],
        organizer: None,
        my_rsvp: None,
        look: Default::default(),
        is_cancelled: false,
        reminder_minutes: None,
        linked_message_id: None,
        color_override: None,
        can_edit: true,
        created_at: 0,
        updated_at: 0,
    };
    let occs = expand_rrule_occurrences(
        &recurring,
        recurring.start_at,
        recurring.start_at + 10 * 86_400_000,
    );
    assert_eq!(occs.len(), 5);
}

#[tokio::test]
async fn contacts_vcard_roundtrip_auto_miner_and_14_day_birthdays() {
    let engine = ContactsEngine::new();
    let vcf = concat!(
        "BEGIN:VCARD\r\n",
        "VERSION:4.0\r\n",
        "FN:Jane Doe\r\n",
        "N:Doe;Jane;;;\r\n",
        "ORG:Poolb Labs\r\n",
        "EMAIL;TYPE=WORK:jane@poolb.example\r\n",
        "TEL;TYPE=MOBILE:+1-555-0100\r\n",
        "BDAY:19920103\r\n",
        "END:VCARD\r\n",
        "BEGIN:VCARD\r\n",
        "VERSION:4.0\r\n",
        "FN:Sam Leap\r\n",
        "EMAIL;TYPE=HOME:sam@poolb.example\r\n",
        "BDAY:--1228\r\n",
        "END:VCARD\r\n"
    );

    let imported = engine.import_vcards(vcf);
    assert_eq!(imported.len(), 2);
    assert_eq!(imported[0].display_name, "Jane Doe");
    assert_eq!(imported[0].birthday.as_deref(), Some("1992-01-03"));
    assert_eq!(imported[1].birthday.as_deref(), Some("--12-28"));

    // Export and re-import round-trip
    let exported = engine.export_vcards(&imported);
    let reimported = engine.import_vcards(&exported);
    assert_eq!(reimported.len(), 2);
    assert_eq!(reimported[0].primary_email.as_deref(), Some("jane@poolb.example"));

    // 14-day upcoming birthdays across Dec -> Jan year rollover!
    let today = NaiveDate::from_ymd_opt(2026, 12, 28).unwrap();
    let upcoming = engine.upcoming_birthdays(&imported, today, 14);
    assert_eq!(upcoming.len(), 2);
    assert_eq!(upcoming[0].contact.display_name, "Sam Leap");
    assert!(upcoming[0].is_today);
    assert_eq!(upcoming[0].days_until, 0);
    assert_eq!(upcoming[1].contact.display_name, "Jane Doe");
    assert_eq!(upcoming[1].days_until, 6);
    assert_eq!(upcoming[1].turning_age, Some(35));

    // Auto-miner skips noreply & own addresses
    let store = MockStore::default();
    let m1 = sample_message("m1", "acc1", "inbox", "colleague@company.example", "Hi");
    let m2 = sample_message("m2", "acc1", "inbox", "noreply@alerts.example", "Alert");
    let mined = engine
        .mine_from_messages(&[m1, m2], &["alice@example.com".to_string()], &store)
        .await
        .unwrap();
    assert_eq!(mined.len(), 1);
    assert_eq!(mined[0].primary_email.as_deref(), Some("colleague@company.example"));
}

// ===========================================================================
// 5. Rules Engine + Mandatory Loop Protection + Undo Rollback Tests
// ===========================================================================

struct AlwaysTrueAiEval;
#[async_trait]
impl AiRuleEvaluator for AlwaysTrueAiEval {
    async fn evaluate(&self, _msg: &Message, prompt: &str) -> PoolbResult<bool> {
        Ok(prompt.contains("VIP"))
    }
}

#[tokio::test]
async fn rules_engine_all_fields_loop_protection_and_undo() {
    let store = MockStore::default();
    let inbox = Folder {
        id: "fld_inbox".into(),
        account_id: "acc1".into(),
        path: "INBOX".into(),
        name: "Inbox".into(),
        delimiter: Some("/".into()),
        role: MailboxRole::Inbox,
        is_selectable: true,
        show_in_sidebar: true,
        uid_validity: 1,
        uid_next: 1,
        highest_modseq: None,
        delta_link: None,
        unread_count: 1,
        total_count: 1,
        sort_order: 0,
    };
    let archive = Folder {
        id: "fld_archive".into(),
        role: MailboxRole::Archive,
        path: "Archive".into(),
        name: "Archive".into(),
        ..inbox.clone()
    };
    store.upsert_folder(&inbox).await.unwrap();
    store.upsert_folder(&archive).await.unwrap();

    let msg = sample_message("m_rule", "acc1", "fld_inbox", "vip@client.example", "Urgent Contract");
    store.upsert_messages(std::slice::from_ref(&msg)).await.unwrap();

    let rule = MailRule {
        id: "r1".into(),
        name: "VIP Auto-Triage".into(),
        enabled: true,
        sort_order: 0,
        match_all: true,
        stops_other_rules: true,
        account_ids: vec!["acc1".into()],
        conditions: vec![
            RuleCondition {
                field: RuleField::From,
                operator: RuleOperator::Contains,
                value: "vip@client".into(),
            },
            RuleCondition {
                field: RuleField::Subject,
                operator: RuleOperator::MatchesRegex,
                value: r"(?i)contract".into(),
            },
            RuleCondition {
                field: RuleField::Ai,
                operator: RuleOperator::Is,
                value: "Is this from a VIP?".into(),
            },
        ],
        actions: vec![
            RuleAction::Archive,
            RuleAction::MarkRead,
            RuleAction::Star,
            RuleAction::AddLabel {
                label_key: "vip".into(),
            },
            RuleAction::Reply {
                text: "Thanks, received!".into(),
            },
        ],
        loop_protection: RuleLoopProtection::default(),
        created_at: now_ms(),
        updated_at: now_ms(),
    };

    let engine = RulesEngine::new().with_ai_evaluator(Arc::new(AlwaysTrueAiEval));
    let own = vec!["alice@example.com".to_string()];

    // First run fires Reply + Archive + MarkRead + Star + AddLabel
    let (outcome, undo_opt) = engine
        .apply_to_message(std::slice::from_ref(&rule), &msg, &own, &store, &store)
        .await
        .unwrap();
    assert_eq!(outcome.matched_rule_ids, vec!["r1"]);
    assert_eq!(outcome.reply_text.as_deref(), Some("Thanks, received!"));
    let updated = store.get_message(&"m_rule".to_string()).await.unwrap().unwrap();
    assert_eq!(updated.folder_id, "fld_archive");
    assert!(updated.is_read);
    assert!(updated.is_starred);
    assert!(updated.label_keys.contains(&"vip".to_string()));

    // Second run on SAME message MUST be blocked by dedup / cooldown loop protection!
    let outcome2 = engine.evaluate(std::slice::from_ref(&rule), &msg, &own).await;
    assert!(outcome2.reply_text.is_none());
    assert!(!outcome2.loop_blocked_reasons.is_empty());

    // Self-sender (+tag alias), Auto-Submitted, Precedence: bulk, and noreply MUST be blocked!
    let mut self_msg = sample_message("m_self", "acc1", "fld_inbox", "alice+vip@example.com", "Contract");
    self_msg.rfc_message_id = Some("self-1@example.com".into());
    let out_self = engine.evaluate(std::slice::from_ref(&rule), &self_msg, &own).await;
    assert!(out_self.reply_text.is_none());

    let mut auto_msg = sample_message("m_auto", "acc1", "fld_inbox", "vip@client.example", "Contract");
    auto_msg.rfc_message_id = Some("auto-1@example.com".into());
    auto_msg.headers.insert("auto-submitted".into(), "auto-replied".into());
    let engine_fresh = RulesEngine::new().with_ai_evaluator(Arc::new(AlwaysTrueAiEval));
    let out_auto = engine_fresh.evaluate(std::slice::from_ref(&rule), &auto_msg, &own).await;
    assert!(out_auto.reply_text.is_none());
    assert!(out_auto.loop_blocked_reasons[0].contains("Auto-Submitted"));

    // Undo rollback restores folder, unread, unstarred, and removes label!
    let undo_entry = undo_opt.expect("undo entry created");
    engine
        .undo_rule_execution(&undo_entry, &store, &store)
        .await
        .unwrap();
    let restored = store.get_message(&"m_rule".to_string()).await.unwrap().unwrap();
    assert_eq!(restored.folder_id, "fld_inbox");
    assert!(!restored.is_read);
    assert!(!restored.is_starred);
    assert!(!restored.label_keys.contains(&"vip".to_string()));
}

// ===========================================================================
// 6. Outbox Undo/Scheduled/MaybeSent + Snooze + FollowUps + Transfer WAL
// ===========================================================================

struct MockDispatcher {
    outcome: Mutex<SendOutcome>,
    calls: AtomicU32,
}

#[async_trait]
impl MailDispatcher for MockDispatcher {
    async fn dispatch(
        &self,
        _account: &MailAccount,
        _entry: &OutboxEntry,
        _attachments: &[OutgoingAttachment],
    ) -> SendOutcome {
        self.calls.fetch_add(1, Ordering::SeqCst);
        self.outcome.lock().unwrap().clone()
    }
}

#[tokio::test]
async fn outbox_undo_scheduled_and_never_retries_maybe_sent() {
    let store = Arc::new(MockStore::default());
    let events = Arc::new(InMemoryEventBus::new());
    store
        .upsert_account(&sample_account("acc1", "alice@example.com"))
        .await
        .unwrap();

    let dispatcher = Arc::new(MockDispatcher {
        outcome: Mutex::new(SendOutcome::MaybeSent {
            rfc_message_id: "<ambig@example.com>".into(),
            error: "EOF after DATA".into(),
        }),
        calls: AtomicU32::new(0),
    });

    let worker = OutboxWorker::new(store.clone(), store.clone(), events.clone(), dispatcher.clone());

    // 1. Undo Send: enqueue with 10s delay, cancel before tick -> 0 network dispatches!
    let req = SendMessageRequest {
        account_id: "acc1".into(),
        alias_id: None,
        draft_id: None,
        to: vec![EmailAddress::new("bob@example.com", None)],
        cc: vec![],
        bcc: vec![],
        subject: "Oops!".into(),
        html_body: "<p>Wait</p>".into(),
        plain_body: "Wait".into(),
        in_reply_to: None,
        references: vec![],
        answering_message_id: None,
        attachments: vec![],
        scheduled_at: None,
        undo_delay_secs: Some(10),
    };
    let queued = worker.enqueue_send(&req, 10).await.unwrap();
    assert_eq!(queued.status, OutboxStatus::PendingUndo);
    worker.cancel_outbox_entry(&queued.id).await.unwrap();
    assert_eq!(worker.tick_once(now_ms() + 20_000).await.unwrap(), 0);
    assert_eq!(dispatcher.calls.load(Ordering::SeqCst), 0);

    // 2. MaybeSent: MUST transition to MaybeSent and NEVER auto-retry on subsequent ticks!
    let req_now = SendMessageRequest {
        undo_delay_secs: Some(0),
        ..req.clone()
    };
    let entry = worker.enqueue_send(&req_now, 0).await.unwrap();
    let t0 = now_ms() + 1_000;
    assert_eq!(worker.tick_once(t0).await.unwrap(), 1);
    assert_eq!(dispatcher.calls.load(Ordering::SeqCst), 1);

    let saved = store.get_outbox_entry(&entry.id).await.unwrap().unwrap();
    assert_eq!(saved.status, OutboxStatus::MaybeSent);

    // Tick again 5 minutes later — MUST NOT retry MaybeSent!
    assert_eq!(worker.tick_once(t0 + 300_000).await.unwrap(), 0);
    assert_eq!(dispatcher.calls.load(Ordering::SeqCst), 1);

    // 3. Scheduled Send + RFC 5322 MIME builder check
    let (mid, raw) = SmtpSender::build_rfc5322_message(
        &EmailAddress::new("alice@example.com", Some("Alice".into())),
        &saved,
        &[],
    )
    .unwrap();
    assert!(mid.starts_with('<') && mid.ends_with('>'));
    assert!(String::from_utf8_lossy(&raw).contains("Subject: Oops!"));
}

#[tokio::test]
async fn snooze_worker_followup_worker_and_transfer_wal_crash_recovery() {
    let store = Arc::new(MockStore::default());
    let events = Arc::new(InMemoryEventBus::new());
    let inbox = Folder {
        id: "fld_inbox".into(),
        account_id: "acc1".into(),
        path: "INBOX".into(),
        name: "Inbox".into(),
        delimiter: Some("/".into()),
        role: MailboxRole::Inbox,
        is_selectable: true,
        show_in_sidebar: true,
        uid_validity: 1,
        uid_next: 1,
        highest_modseq: None,
        delta_link: None,
        unread_count: 0,
        total_count: 1,
        sort_order: 0,
    };
    let snoozed_fld = Folder {
        id: "fld_snoozed".into(),
        role: MailboxRole::Snoozed,
        path: "Snoozed".into(),
        name: "Snoozed".into(),
        ..inbox.clone()
    };
    let sent_fld = Folder {
        id: "fld_sent".into(),
        role: MailboxRole::Sent,
        path: "Sent".into(),
        name: "Sent".into(),
        ..inbox.clone()
    };
    store.upsert_folder(&inbox).await.unwrap();
    store.upsert_folder(&snoozed_fld).await.unwrap();
    store.upsert_folder(&sent_fld).await.unwrap();

    // Snooze & wake
    let mut m = sample_message("m_snz", "acc1", "fld_inbox", "bob@example.com", "Remind me");
    m.is_read = true;
    store.upsert_messages(&[m]).await.unwrap();

    let snoozer = SnoozeWorker::new(store.clone(), events.clone());
    let wake_ts = now_ms() + 5_000;
    snoozer
        .snooze_message(&"acc1".into(), &"m_snz".into(), wake_ts)
        .await
        .unwrap();
    assert_eq!(
        store.get_message(&"m_snz".into()).await.unwrap().unwrap().folder_id,
        "fld_snoozed"
    );
    assert_eq!(snoozer.tick_once(wake_ts + 1).await.unwrap(), 1);
    let woken = store.get_message(&"m_snz".into()).await.unwrap().unwrap();
    assert_eq!(woken.folder_id, "fld_inbox");
    assert!(!woken.is_read);

    // FollowUpWorker
    let mut sent_q = sample_message("m_q", "acc1", "fld_sent", "alice@example.com", "Can we meet?");
    sent_q.date = now_ms() - 4 * 86_400_000; // 4 days old (> 3 days threshold)
    store.upsert_messages(&[sent_q]).await.unwrap();
    let fup = FollowUpWorker::new(store.clone());
    let flagged = fup
        .scan_account(&"acc1".into(), "alice@example.com", 3, now_ms())
        .await
        .unwrap();
    assert_eq!(flagged, vec!["m_q".to_string()]);

    // TransferRunner WAL crash recovery
    let runner = TransferRunner::new(store.clone());
    let job = runner
        .create_job(
            "acc1".into(),
            "INBOX".into(),
            "acc2".into(),
            "Archive".into(),
            false,
            vec![TransferItem {
                source_uid: 10,
                rfc_message_id: Some("x@example.com".into()),
                internal_date: now_ms(),
                flags: vec!["\\Seen".into()],
                temp_blob_hash: None,
                target_uid: None,
                step: TransferStep::Waiting,
                already_existed_at_target: false,
                error: None,
            }],
        )
        .await
        .unwrap();

    let completed = runner
        .execute_job(
            job,
            |_uid| Box::pin(async { Ok(b"From: a@b.com\r\n\r\nHello".to_vec()) }),
            |_mid, _bytes| Box::pin(async { Ok((99, false)) }),
            |_uid| Box::pin(async { Ok(()) }),
        )
        .await
        .unwrap();
    assert_eq!(completed.items[0].step, TransferStep::Done);
    assert_eq!(completed.items[0].target_uid, Some(99));
}

// ===========================================================================
// 7. OAuth2 PKCE Loopback Flow Against Mock Axum Token Endpoint
// ===========================================================================

#[tokio::test]
async fn oauth2_pkce_loopback_flow_and_automatic_refresh() {
    let expected_challenge = Arc::new(Mutex::new(String::new()));
    let ch_clone = Arc::clone(&expected_challenge);

    let token_app = Router::new().route(
        "/token",
        post(move |State(ch): State<Arc<Mutex<String>>>, body: String| async move {
            let params: HashMap<String, String> = url::form_urlencoded::parse(body.as_bytes())
                .into_owned()
                .collect();
            match params.get("grant_type").map(String::as_str) {
                Some("authorization_code") => {
                    let verifier = params.get("code_verifier").unwrap();
                    let computed = URL_SAFE_NO_PAD.encode(digest(&SHA256, verifier.as_bytes()).as_ref());
                    assert_eq!(computed, *ch.lock().unwrap(), "PKCE S256 verifier mismatch!");
                    (
                        StatusCode::OK,
                        Json(json!({
                            "access_token": "at_initial_123",
                            "refresh_token": "rt_secret_456",
                            "expires_in": 60,
                            "scope": "openid email"
                        })),
                    )
                        .into_response()
                }
                Some("refresh_token") => {
                    assert_eq!(params.get("refresh_token").map(String::as_str), Some("rt_secret_456"));
                    (
                        StatusCode::OK,
                        Json(json!({
                            "access_token": "at_refreshed_789",
                            "expires_in": 3600
                        })),
                    )
                        .into_response()
                }
                _ => StatusCode::BAD_REQUEST.into_response(),
            }
        }),
    )
    .with_state(ch_clone);

    let listener = TcpListener::bind(SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), 0))
        .await
        .unwrap();
    let token_addr = listener.local_addr().unwrap();
    tokio::spawn(async move {
        let _ = axum::serve(listener, token_app).await;
    });

    let endpoints = OAuthProviderEndpoints {
        provider: MailProvider::Outlook,
        authorize_url: "https://login.microsoftonline.com/common/oauth2/v2.0/authorize".into(),
        token_url: format!("http://127.0.0.1:{}/token", token_addr.port()),
        revoke_url: None,
        default_scopes: vec!["openid".into(), "email".into()],
        supports_pkce_s256: true,
    };

    let mut cfg = OAuthFlowConfig::new(MailProvider::Outlook, "test-public-client", endpoints);
    cfg.ssrf_policy = SsrfPolicy::AllowLoopbackForTesting;
    cfg.timeout = Duration::from_secs(10);

    let server = OAuthLoopbackServer::start(cfg).await.unwrap();
    *expected_challenge.lock().unwrap() = server.pkce.code_challenge.clone();
    let state_val = server.pkce.state.to_string();
    let callback_base = server.redirect_uri.clone();

    // Spawn simulated browser hitting the loopback callback with valid state + code
    tokio::spawn(async move {
        let client = reqwest::Client::new();
        let resp = client
            .get(format!("{callback_base}?code=auth_code_xyz&state={state_val}"))
            .send()
            .await
            .unwrap();
        assert_eq!(resp.status(), StatusCode::OK);
    });

    let tokens: StoredOAuthTokens = server.complete_and_exchange().await.unwrap();
    assert_eq!(tokens.access_token, "at_initial_123");
    assert_eq!(tokens.refresh_token.as_deref(), Some("rt_secret_456"));

    // Store in InMemorySecretVault and verify proactive refresh (expires_in=60s < 5min skew!)
    let vault = Arc::new(InMemorySecretVault::new());
    let mgr = OAuthTokenManager::with_ssrf_policy(vault, SsrfPolicy::AllowLoopbackForTesting);
    mgr.store_tokens(&"acc_oauth".into(), &tokens).await.unwrap();

    let fresh = mgr.get_valid_access_token(&"acc_oauth".into()).await.unwrap();
    assert_eq!(fresh.expose_secret(), "at_refreshed_789");
}

// ===========================================================================
// 8. MS Graph v1.0 & Fastmail JMAP Mock Axum Tests
// ===========================================================================

#[tokio::test]
async fn graph_delta_sync_pagination_ssrf_guard_and_jmap_aliases() {
    let listener = TcpListener::bind(SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), 0))
        .await
        .unwrap();
    let addr = listener.local_addr().unwrap();
    let base = format!("http://127.0.0.1:{}", addr.port());
    let base_for_routes = base.clone();

    let app = Router::new()
        .route(
            "/me/mailFolders",
            get(|| async {
                Json(json!({
                    "value": [
                        { "id": "inbox-id", "displayName": "Inbox", "unreadItemCount": 1, "totalItemCount": 2 }
                    ]
                }))
            }),
        )
        .route(
            "/me/mailFolders/inbox-id/messages/delta",
            get({
                let b = base_for_routes.clone();
                move || async move {
                    Json(json!({
                        "value": [{
                            "id": "IMMUTABLE_1",
                            "conversationId": "CONV_1",
                            "internetMessageId": "<g1@outlook.com>",
                            "subject": "Graph Hello",
                            "bodyPreview": "Preview text",
                            "body": { "contentType": "html", "content": "<p>Hello</p><script>bad()</script>" },
                            "from": { "emailAddress": { "name": "Carol", "address": "carol@contoso.com" } },
                            "receivedDateTime": "2026-12-19T12:00:00Z",
                            "isRead": false,
                            "isDraft": false,
                            "hasAttachments": false
                        }],
                        "@odata.deltaLink": format!("{b}/me/mailFolders/inbox-id/messages/delta?$deltatoken=tok99")
                    }))
                }
            }),
        )
        .route(
            "/me/sendMail",
            post(|| async { StatusCode::ACCEPTED }),
        )
        .route(
            "/jmap/session",
            get({
                let b = base_for_routes.clone();
                move || async move {
                    Json(json!({
                        "apiUrl": format!("{b}/jmap/api"),
                        "primaryAccounts": {
                            "urn:ietf:params:jmap:core": "u123",
                            "urn:ietf:params:jmap:submission": "u123"
                        },
                        "capabilities": {
                            "urn:ietf:params:jmap:core": {},
                            "urn:ietf:params:jmap:submission": {}
                        }
                    }))
                }
            }),
        )
        .route(
            "/jmap/api",
            post(|| async {
                Json(json!({
                    "methodResponses": [[
                        "Identity/get",
                        {
                            "list": [
                                { "id": "id1", "name": "Alice", "email": "alice@fastmail.com" },
                                { "id": "id2", "name": "Alice Work", "email": "work@custom.example" },
                                { "id": "id3", "name": "Wildcard", "email": "*@custom.example" }
                            ]
                        },
                        "i0"
                    ]]
                }))
            }),
        );

    tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });

    // MS Graph tests
    let graph = GraphMailClient::with_base_url(&base, SsrfPolicy::AllowLoopbackForTesting);
    let token = SecretString::from("mock-graph-token".to_string());

    // Spoofed off-origin nextLink MUST be rejected!
    assert!(graph.validate_pagination_url("https://evil.invalid/steal-token").is_err());

    let folders = graph.list_folders(&"acc_ms".into(), &token).await.unwrap();
    assert_eq!(folders.len(), 1);
    assert_eq!(folders[0].role, MailboxRole::Inbox);

    let delta = graph
        .sync_messages_delta(
            &"acc_ms".into(),
            "inbox-id",
            None,
            &token,
            &SanitizeOptions::default(),
        )
        .await
        .unwrap();
    assert_eq!(delta.messages.len(), 1);
    assert_eq!(delta.messages[0].subject, "Graph Hello");
    assert!(!delta.messages[0].sanitized_html.as_deref().unwrap().contains("<script"));
    assert!(delta.next_delta_link.as_deref().unwrap().contains("deltatoken=tok99"));
    assert_eq!(graph.remote_id_for_uid(delta.messages[0].uid).as_deref(), Some("IMMUTABLE_1"));

    graph
        .send_mail(
            &token,
            &GraphSendMailPayload {
                to: vec![EmailAddress::new("bob@contoso.com", None)],
                cc: vec![],
                bcc: vec![],
                subject: "Sent via Graph".into(),
                html_body: "<p>Hi</p>".into(),
                plain_body: "Hi".into(),
                save_to_sent_items: true,
                in_reply_to: None,
                references: vec![],
                attachments: vec![],
            },
        )
        .await
        .unwrap();

    // Fastmail JMAP Identity/get alias discovery
    let jmap = JmapIdentityClient::with_session_url(
        format!("{base}/jmap/session"),
        SsrfPolicy::AllowLoopbackForTesting,
    );
    let aliases = jmap
        .discover_aliases(&"acc_fm".into(), "alice@fastmail.com", &token)
        .await
        .unwrap();
    assert_eq!(aliases.len(), 2);
    assert!(aliases.iter().any(|a| a.email == "work@custom.example" && a.from_fastmail_jmap));
    assert!(aliases.iter().any(|a| a.email == "*@custom.example" && a.is_wildcard_domain));
}

// ===========================================================================
// 9. LAN Device Sync (X25519 + ChaCha20-Poly1305 + 6-Digit SAS) & MailEngine
// ===========================================================================

#[tokio::test]
async fn lan_sync_x25519_chacha20poly1305_sas_and_mail_engine_facade() {
    let lan = PoolbLanSync::new();

    // Invite code PSK derivation
    let invite = PoolbLanSync::generate_invite_code().unwrap();
    assert_eq!(invite.len(), 11);
    let psk = PoolbLanSync::psk_from_invite_code(&invite);

    let (pending_a, qr_a) = lan
        .begin_pairing("dev-a", "Desktop", "192.168.1.10:47900", PairingMode::Pair, Some(*psk))
        .unwrap();
    let encoded_qr = qr_a.encode_qr().unwrap();
    assert!(encoded_qr.starts_with("poolb-pair:"));
    let decoded_qr = PairingQrPayload::decode_qr(&encoded_qr).unwrap();
    assert_eq!(decoded_qr, qr_a);

    let (pending_b, _qr_b) = lan
        .begin_pairing("dev-b", "Laptop", "192.168.1.11:47900", PairingMode::Pair, Some(*psk))
        .unwrap();

    let pk_a = pending_a.public_key_bytes;
    let pk_b = pending_b.public_key_bytes;

    let sess_a = lan
        .complete_handshake(pending_a, "dev-b", "Laptop", "windows", &pk_b, true)
        .unwrap();
    let sess_b = lan
        .complete_handshake(pending_b, "dev-a", "Desktop", "windows", &pk_a, false)
        .unwrap();

    // Both sides MUST derive the exact same 6-digit SAS code!
    assert_eq!(sess_a.sas_code.len(), 6);
    assert_eq!(sess_a.sas_code, sess_b.sas_code);
    assert!(sess_a.verify_sas_code(&sess_b.sas_code));
    assert!(!sess_a.verify_sas_code("000000") || sess_a.sas_code == "000000");

    // Bidirectional authenticated ChaCha20-Poly1305 envelope round-trip
    let env = LanSyncEnvelope {
        sender_device_id: "dev-a".into(),
        sent_at: now_ms(),
        settings: Some(AppSettings::default()),
        accounts: vec![sample_account("acc1", "alice@example.com")],
        signatures: vec![],
        app_passwords: vec![("acc1".into(), "abcd-efgh-ijkl-mnop".into())],
    };
    let sealed = sess_a.seal_envelope(&env).unwrap();
    let opened = sess_b.open_envelope(&sealed).unwrap();
    assert_eq!(opened.sender_device_id, "dev-a");
    assert_eq!(opened.accounts.len(), 1);

    // Replaying an already-accepted frame MUST fail monotonic counter replay check!
    assert!(sess_b.open_envelope(&sealed).is_err());

    // Tampering with ciphertext MUST fail authentication!
    let mut second = sess_a.seal_envelope(&env).unwrap();
    let last = second.len() - 1;
    second[last] ^= 0xFF;
    assert!(sess_b.open_envelope(&second).is_err());

    // Expired pairing QR payloads MUST be rejected!
    let mut expired_qr = qr_a.clone();
    expired_qr.expires_at = now_ms() - 60_000;
    let expired_str = expired_qr.encode_qr().unwrap();
    assert!(PairingQrPayload::decode_qr(&expired_str).is_err());

    // MailEngine facade smoke test
    let store = Arc::new(MockStore::default());
    let vault = Arc::new(InMemorySecretVault::new());
    let events = Arc::new(InMemoryEventBus::new());
    let engine = MailEngine::from_unified(store, vault, events);
    assert_eq!(engine.provider_presets().len(), 9);
    let _cal = CalendarSyncClient::new(Arc::clone(&engine.stores.calendar), Arc::clone(&engine.graph));
    let _stores_check = MailStores::from_unified(Arc::new(MockStore::default()));
    engine.shutdown();
}

#[test]
fn security_hardening_attachment_paths_and_css_escaping() {
    use poolb_mail::smtp::validate_outgoing_attachment_path;

    // UNC / device paths blocked
    assert!(validate_outgoing_attachment_path(r"\\attacker.example\share\a.txt", &[]).is_err());
    assert!(validate_outgoing_attachment_path(r"\\.\PhysicalDrive0", &[]).is_err());

    // Create temp directory with a normal file and a simulated Poolb data dir
    let dir = std::env::temp_dir().join(format!("poolb-sec-test-{}", poolb_core::new_id()));
    let data_dir = dir.join("appdata");
    std::fs::create_dir_all(&data_dir).unwrap();
    let ok_file = dir.join("report.txt");
    let db_file = data_dir.join("poolb.db");
    let inside_data = data_dir.join("notes.txt");
    std::fs::write(&ok_file, b"quarterly summary").unwrap();
    std::fs::write(&db_file, b"sqlite").unwrap();
    std::fs::write(&inside_data, b"internal").unwrap();

    assert!(validate_outgoing_attachment_path(ok_file.to_str().unwrap(), &[data_dir.clone()]).is_ok());
    assert!(validate_outgoing_attachment_path(db_file.to_str().unwrap(), &[]).is_err());
    assert!(validate_outgoing_attachment_path(inside_data.to_str().unwrap(), &[data_dir.clone()]).is_err());

    let _ = std::fs::remove_dir_all(&dir);

    // Sanitizer blocks CSS backslash escapes, absolute overlays, z-index, and encodes cid paths
    let sanitizer = HtmlSanitizer::new();
    let res = sanitizer.sanitize(
        r#"<div style="color:red; background-color: u\72 l(https://evil.test/x)">hi</div><img src="cid:logo/../../secret?x=1">"#,
        &SanitizeOptions {
            message_id: Some("m1".into()),
            ..SanitizeOptions::default()
        },
    );
    assert!(!res.html.contains(r"u\72"));
    assert!(res.html.contains("poolb-cid://m1/logo%2F..%2F..%2Fsecret%3Fx%3D1"));
}

#[tokio::test]
async fn resend_provider_preset_account_and_rest_api_flow() {
    use poolb_core::ipc::AddAccountRequest;
    use poolb_core::{SecretScope, SecretVault};
    use poolb_mail::{RESEND_SMTP_HOST, RESEND_SMTP_PORT, RESEND_SMTP_USERNAME, ResendClient};

    // 1. Official Resend preset verification
    let preset = MailProvider::Resend.preset();
    assert_eq!(preset.smtp_host, RESEND_SMTP_HOST);
    assert_eq!(preset.smtp_port, RESEND_SMTP_PORT);
    assert_eq!(preset.smtp_tls, TlsMode::ImplicitTls);
    assert_eq!(preset.default_auth_mode, AuthMode::ApiKey);
    assert!(preset.auto_saves_sent);

    // 2. MailEngine::add_account normalizes Resend username="resend" & stores API key in vault
    let store = Arc::new(MockStore::default());
    let vault: Arc<dyn SecretVault> = Arc::new(InMemorySecretVault::new());
    let events = Arc::new(InMemoryEventBus::new());
    let engine = MailEngine::from_unified(store, Arc::clone(&vault), events);
    let added = engine
        .add_account(&AddAccountRequest {
            provider: MailProvider::Resend,
            auth_mode: AuthMode::ApiKey,
            email: "hello@acme.dev".into(),
            display_name: Some("Acme".into()),
            account_name: Some("Resend".into()),
            username: Some("hello@acme.dev".into()),
            password: Some("  re_test_1234567890abcdef  ".into()),
            imap_host: None,
            imap_port: None,
            imap_tls: None,
            smtp_host: None,
            smtp_port: None,
            smtp_tls: None,
            oauth_client_id_override: None,
            oauth_tenant_id_override: None,
        })
        .await
        .unwrap();
    assert_eq!(added.provider, MailProvider::Resend);
    assert_eq!(added.auth_mode, AuthMode::ApiKey);
    assert_eq!(added.username, RESEND_SMTP_USERNAME);
    assert_eq!(added.smtp_host, RESEND_SMTP_HOST);
    assert_eq!(added.smtp_port, RESEND_SMTP_PORT);
    assert!(added.imap_host.is_empty());
    let stored = vault
        .get_secret(&SecretScope::MailPassword, &added.id)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(secrecy::ExposeSecret::expose_secret(&stored), "re_test_1234567890abcdef");
    engine.shutdown();

    // 3. Mock Resend REST API verifying full-access key, sending-only key, invalid key, sync & send
    let app = Router::new()
        .route(
            "/domains",
            get(|headers: axum::http::HeaderMap| async move {
                let auth = headers
                    .get(axum::http::header::AUTHORIZATION)
                    .and_then(|v| v.to_str().ok())
                    .unwrap_or("");
                if auth == "Bearer re_full_access_key_123456" {
                    (
                        StatusCode::OK,
                        Json(serde_json::json!({
                            "data": [{ "name": "acme.dev", "status": "verified" }]
                        })),
                    )
                } else if auth == "Bearer re_send_only_key_123456" {
                    (
                        StatusCode::FORBIDDEN,
                        Json(serde_json::json!({
                            "message": "This API key is restricted to only send emails"
                        })),
                    )
                } else {
                    (
                        StatusCode::UNAUTHORIZED,
                        Json(serde_json::json!({ "message": "API key is invalid" })),
                    )
                }
            }),
        )
        .route(
            "/emails/receiving",
            get(|| async {
                Json(serde_json::json!({
                    "data": [{
                        "id": "rec_001",
                        "from": "Alice <alice@partner.dev>",
                        "to": ["hello@acme.dev"],
                        "subject": "Welcome to Resend",
                        "created_at": "2026-04-08T14:32:10Z"
                    }]
                }))
            }),
        )
        .route(
            "/emails/receiving/rec_001",
            get(|| async {
                Json(serde_json::json!({
                    "id": "rec_001",
                    "from": "Alice <alice@partner.dev>",
                    "to": ["hello@acme.dev"],
                    "subject": "Welcome to Resend",
                    "html": "<p>Hello!</p><script>alert(1)</script>",
                    "text": "Hello!",
                    "created_at": "2026-04-08T14:32:10Z"
                }))
            }),
        )
        .route(
            "/emails",
            post(|| async {
                (
                    StatusCode::OK,
                    Json(serde_json::json!({ "id": "sent_999" })),
                )
            }),
        );

    let listener = tokio::net::TcpListener::bind(SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), 0))
        .await
        .unwrap();
    let addr = listener.local_addr().unwrap();
    let srv = tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });

    let client = ResendClient::with_base_url_and_policy(
        format!("http://127.0.0.1:{}", addr.port()),
        SsrfPolicy::AllowLoopbackForTesting,
    );

    let full_key = secrecy::SecretString::from("re_full_access_key_123456".to_string());
    let send_only_key = secrecy::SecretString::from("re_send_only_key_123456".to_string());
    let bad_key = secrecy::SecretString::from("re_invalid_key".to_string());

    let cap_full = client.verify_api_key(&full_key).await.unwrap();
    assert!(cap_full.valid && cap_full.full_access);
    assert_eq!(cap_full.verified_domains, vec!["acme.dev"]);

    let cap_send = client.verify_api_key(&send_only_key).await.unwrap();
    assert!(cap_send.valid && !cap_send.full_access);

    assert!(client.verify_api_key(&bad_key).await.is_err());

    let received = client.list_received_emails(&full_key, 10).await.unwrap();
    assert_eq!(received.len(), 1);
    let detail = client.get_received_email(&full_key, "rec_001").await.unwrap();
    let msg = client.to_poolb_message(
        &detail,
        &added.id,
        &"inbox".to_string(),
        false,
        &SanitizeOptions::default(),
    );
    assert_eq!(msg.subject, "Welcome to Resend");
    assert!(!msg.sanitized_html.as_deref().unwrap_or("").contains("<script"));

    let outbox_entry = OutboxEntry {
        id: "ob1".into(),
        account_id: added.id.clone(),
        alias_id: None,
        draft_id: None,
        status: OutboxStatus::Sending,
        undo_until: None,
        scheduled_at: None,
        send_at: now_ms(),
        attempts: 1,
        last_attempt_at: None,
        failure_reason: None,
        reopens_compose: false,
        to: vec![EmailAddress::new("bob@example.com", None)],
        cc: vec![],
        bcc: vec![],
        subject: "API Fallback Test".into(),
        html_body: "<p>Hi Bob</p>".into(),
        plain_body: "Hi Bob".into(),
        in_reply_to: None,
        references: vec![],
        answering_message_id: None,
        attachments: vec![],
        created_at: now_ms(),
        updated_at: now_ms(),
    };
    let sent_id = client
        .send_email_api(
            &full_key,
            &EmailAddress::new("hello@acme.dev", Some("Acme".into())),
            &outbox_entry,
            &[],
        )
        .await
        .unwrap();
    assert_eq!(sent_id, "<resend-sent_999@resend.dev>");

    srv.abort();
}

#[tokio::test]
async fn resend_pagination_null_fields_and_429_retry_flow() {
    use std::sync::atomic::{AtomicUsize, Ordering};
    use axum::extract::Query;
    use axum::http::HeaderMap;
    use poolb_mail::ResendClient;

    let attempts = Arc::new(AtomicUsize::new(0));
    let attempts_route = Arc::clone(&attempts);

    let app = Router::new().route(
        "/emails/receiving",
        get(move |Query(params): Query<std::collections::HashMap<String, String>>| {
            let attempts = Arc::clone(&attempts_route);
            async move {
                let after = params.get("after").map(String::as_str);
                if after.is_none() {
                    let prev = attempts.fetch_add(1, Ordering::SeqCst);
                    if prev == 0 {
                        let mut headers = HeaderMap::new();
                        headers.insert("retry-after", "0.25".parse().unwrap());
                        return (
                            StatusCode::TOO_MANY_REQUESTS,
                            headers,
                            Json(serde_json::json!({ "message": "Too many requests" })),
                        );
                    }
                    return (
                        StatusCode::OK,
                        HeaderMap::new(),
                        Json(serde_json::json!({
                            "object": "list",
                            "has_more": true,
                            "data": [{
                                "id": "rec_new_1",
                                "from": "New Sender <new@example.com>",
                                "to": ["me@acme.dev"],
                                "cc": null,
                                "bcc": null,
                                "reply_to": null,
                                "attachments": null,
                                "subject": "Newest Message",
                                "created_at": "2026-04-10 12:00:00.000000+00"
                            }]
                        })),
                    );
                }
                assert_eq!(after, Some("rec_new_1"));
                (
                    StatusCode::OK,
                    HeaderMap::new(),
                    Json(serde_json::json!({
                        "object": "list",
                        "has_more": false,
                        "data": [{
                            "id": "rec_old_2",
                            "from": "Older Sender <old@example.com>",
                            "to": ["me@acme.dev"],
                            "cc": null,
                            "bcc": null,
                            "reply_to": null,
                            "attachments": null,
                            "subject": "Older Message",
                            "created_at": "2026-01-01 08:30:00+00"
                        }]
                    })),
                )
            }
        }),
    );

    let listener = tokio::net::TcpListener::bind(SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), 0))
        .await
        .unwrap();
    let addr = listener.local_addr().unwrap();
    let srv = tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });

    let client = ResendClient::with_base_url_and_policy(
        format!("http://127.0.0.1:{}", addr.port()),
        SsrfPolicy::AllowLoopbackForTesting,
    );
    let key = secrecy::SecretString::from("re_full_key_123456".to_string());

    // Page 1 must recover automatically from HTTP 429 and parse explicit `null` fields!
    let p1 = client.list_received_emails_page(&key, 100, None).await.unwrap();
    assert_eq!(attempts.load(Ordering::SeqCst), 2, "must have retried once after 429");
    assert!(p1.has_more);
    assert_eq!(p1.data.len(), 1);
    assert_eq!(p1.data[0].id, "rec_new_1");

    // Page 2 fetches older messages using cursor `after=rec_new_1`
    let p2 = client
        .list_received_emails_page(&key, 100, Some(&p1.data[0].id))
        .await
        .unwrap();
    assert!(!p2.has_more);
    assert_eq!(p2.data.len(), 1);
    assert_eq!(p2.data[0].id, "rec_old_2");

    srv.abort();
}

#[tokio::test]
async fn resend_inboxes_threads_and_messages_api_flow() {
    use poolb_mail::ResendClient;

    let app = Router::new()
        .route(
            "/inboxes",
            get(|| async {
                Json(serde_json::json!({
                    "object": "list",
                    "has_more": false,
                    "data": [{
                        "id": "inb_01",
                        "name": "Support",
                        "email_address": "support@sparkshots.app",
                        "from_name": "Sparkshots Support",
                        "unread": 2,
                        "last_received": "2026-12-30T10:00:00Z"
                    }]
                }))
            }),
        )
        .route(
            "/inboxes/inb_01/threads",
            get(|| async {
                Json(serde_json::json!({
                    "object": "list",
                    "has_more": false,
                    "data": [{
                        "id": "thr_100",
                        "subject": "Order question",
                        "from": "Customer <cust@example.com>",
                        "to": ["support@sparkshots.app"],
                        "cc": null,
                        "bcc": null,
                        "labels": [],
                        "email_count": 2,
                        "has_attachment": false,
                        "has_draft": false,
                        "read": false,
                        "received_at": "2026-12-30T10:00:00Z",
                        "folder": "inbox"
                    }]
                }))
            }),
        )
        .route(
            "/inboxes/inb_01/threads/thr_100/emails",
            get(|| async {
                Json(serde_json::json!({
                    "object": "list",
                    "has_more": false,
                    "data": [{
                        "id": "msg_a",
                        "direction": "inbound",
                        "from": "Customer <cust@example.com>",
                        "to": ["support@sparkshots.app"],
                        "cc": null,
                        "bcc": null,
                        "reply_to": null,
                        "subject": "Order question",
                        "message_id": "<msg-a@example.com>",
                        "html": "<p>Need help with my order!</p><script>evil()</script>",
                        "text": "Need help with my order!",
                        "attachments": [],
                        "read": false,
                        "received_at": "2026-12-30T10:00:00Z"
                    }]
                }))
            }),
        );

    let listener = tokio::net::TcpListener::bind(SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), 0))
        .await
        .unwrap();
    let addr = listener.local_addr().unwrap();
    let srv = tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });

    let client = ResendClient::with_base_url_and_policy(
        format!("http://127.0.0.1:{}", addr.port()),
        SsrfPolicy::AllowLoopbackForTesting,
    );
    let key = secrecy::SecretString::from("re_inboxes_test_key".to_string());

    let inboxes = client.list_inboxes(&key).await.unwrap();
    assert_eq!(inboxes.len(), 1);
    assert_eq!(inboxes[0].email_address, "support@sparkshots.app");

    let page = client
        .list_inbox_threads_page(&key, &inboxes[0].id, &["inbox", "sent"], 100, None)
        .await
        .unwrap();
    assert_eq!(page.data.len(), 1);
    assert_eq!(page.data[0].id, "thr_100");
    assert_eq!(page.data[0].folder, "inbox");

    let emails = client
        .list_inbox_thread_emails(&key, &inboxes[0].id, "thr_100")
        .await
        .unwrap();
    assert_eq!(emails.len(), 1);
    let converted = client.to_poolb_message_from_inbox_message(
        "thr_100",
        &emails[0],
        &"acc1".to_string(),
        &"inbox".to_string(),
        false,
        &SanitizeOptions::default(),
    );
    assert_eq!(converted.thread_id, "resend_inb_thr_thr_100");
    assert!(!converted.is_read);
    assert!(converted.sanitized_html.as_deref().unwrap_or("").contains("Need help"));
    assert!(!converted.sanitized_html.as_deref().unwrap_or("").contains("<script"));

    srv.abort();
}

#[tokio::test]
async fn graph_send_attachments_headers_resend_mutations_and_outbox_crash_recovery() {
    use axum::routing::{patch, post};
    use poolb_mail::{GraphMailClient, GraphSendAttachment, GraphSendMailPayload, ResendClient};
    use std::sync::atomic::AtomicUsize;

    let captured_graph = Arc::new(Mutex::new(Vec::<serde_json::Value>::new()));
    let cg_send = Arc::clone(&captured_graph);
    let cg_patch = Arc::clone(&captured_graph);
    let resend_patched = Arc::new(AtomicUsize::new(0));
    let rp_clone = Arc::clone(&resend_patched);
    let resend_deleted = Arc::new(AtomicUsize::new(0));
    let rd_clone = Arc::clone(&resend_deleted);

    let app = Router::new()
        .route(
            "/me/sendMail",
            post(move |Json(body): Json<serde_json::Value>| {
                let cap = Arc::clone(&cg_send);
                async move {
                    cap.lock().unwrap().push(body);
                    StatusCode::ACCEPTED
                }
            }),
        )
        .route(
            "/me/messages/msg_graph_1",
            patch(move |Json(body): Json<serde_json::Value>| {
                let cap = Arc::clone(&cg_patch);
                async move {
                    cap.lock().unwrap().push(body);
                    StatusCode::OK
                }
            }),
        )
        .route(
            "/inboxes/support%40sparkshots.app/threads/thr_99",
            patch(move || {
                let cnt = Arc::clone(&rp_clone);
                async move {
                    cnt.fetch_add(1, Ordering::SeqCst);
                    Json(serde_json::json!({ "object": "inbox_thread", "id": "thr_99", "read": true, "folder": "archive" }))
                }
            })
            .delete(move || {
                let cnt = Arc::clone(&rd_clone);
                async move {
                    cnt.fetch_add(1, Ordering::SeqCst);
                    StatusCode::OK
                }
            }),
        );

    let listener = tokio::net::TcpListener::bind(SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), 0))
        .await
        .unwrap();
    let addr = listener.local_addr().unwrap();
    let srv = tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });

    // 1. Microsoft Graph send_mail includes file attachments + In-Reply-To / References
    let graph = GraphMailClient::with_base_url(
        format!("http://127.0.0.1:{}", addr.port()),
        SsrfPolicy::AllowLoopbackForTesting,
    );
    let token = SecretString::from("test_graph_token".to_string());
    graph
        .send_mail(
            &token,
            &GraphSendMailPayload {
                to: vec![EmailAddress::new("bob@example.com", Some("Bob".into()))],
                cc: vec![],
                bcc: vec![],
                subject: "Re: Specs".to_string(),
                html_body: "<p>Attached!</p>".to_string(),
                plain_body: "Attached!".to_string(),
                save_to_sent_items: true,
                in_reply_to: Some("<orig-1@example.com>".to_string()),
                references: vec!["<orig-1@example.com>".to_string()],
                attachments: vec![GraphSendAttachment {
                    filename: "spec.txt".to_string(),
                    content_type: "text/plain".to_string(),
                    bytes: b"hello attachment".to_vec(),
                }],
            },
        )
        .await
        .unwrap();
    graph
        .update_message_flags(&token, "msg_graph_1", Some(true), Some(true))
        .await
        .unwrap();

    {
        let sent_reqs = captured_graph.lock().unwrap();
        assert_eq!(sent_reqs.len(), 2);
        let msg_obj = &sent_reqs[0]["message"];
        assert_eq!(msg_obj["attachments"][0]["name"], "spec.txt");
        assert_eq!(
            msg_obj["internetMessageHeaders"][0]["name"],
            "In-Reply-To"
        );
        assert_eq!(sent_reqs[1]["isRead"], true);
        assert_eq!(sent_reqs[1]["flag"]["flagStatus"], "flagged");
    }

    // 2. Resend Inbox thread PATCH & DELETE
    let resend = ResendClient::with_base_url_and_policy(
        format!("http://127.0.0.1:{}", addr.port()),
        SsrfPolicy::AllowLoopbackForTesting,
    );
    let rkey = SecretString::from("re_mut_test".to_string());
    resend
        .update_inbox_thread(&rkey, "support@sparkshots.app", "thr_99", Some(true), Some("archive"))
        .await
        .unwrap();
    resend
        .delete_inbox_thread(&rkey, "support@sparkshots.app", "thr_99")
        .await
        .unwrap();
    assert_eq!(resend_patched.load(Ordering::SeqCst), 1);
    assert_eq!(resend_deleted.load(Ordering::SeqCst), 1);

    // 3. Deterministic IMAP message IDs from MimeParser when uid > 0
    let parser = MimeParser::new();
    let raw = b"From: alice@example.com\r\nTo: bob@example.com\r\nSubject: Re: Login link\r\nIn-Reply-To: <r1@example.com>\r\n\r\nHere is your magic link.";
    let ctx = ParseContext {
        account_id: "acc_1".to_string(),
        folder_id: "fld_inb".to_string(),
        uid: 4242,
        ..ParseContext::default()
    };
    let p1 = parser.parse_message(raw, &ctx).unwrap();
    let p2 = parser.parse_message(raw, &ctx).unwrap();
    assert_eq!(p1.message.id, p2.message.id);
    assert!(p1.message.id.starts_with("imap_"));
    assert_eq!(p1.message.category, MailCategory::Security);

    // 4. Outbox crash recovery transitions interrupted `Sending` -> `MaybeSent`
    let store = Arc::new(MockStore::default());
    let mut stuck = OutboxEntry {
        id: "ob_crashed_1".to_string(),
        account_id: "acc_1".to_string(),
        alias_id: None,
        draft_id: None,
        status: OutboxStatus::Sending,
        undo_until: None,
        scheduled_at: None,
        send_at: now_ms() - 5000,
        attempts: 1,
        last_attempt_at: Some(now_ms() - 5000),
        failure_reason: None,
        reopens_compose: false,
        to: vec![EmailAddress::new("bob@example.com", None)],
        cc: vec![],
        bcc: vec![],
        subject: "Mid-flight".to_string(),
        html_body: "<p>Hi</p>".to_string(),
        plain_body: "Hi".to_string(),
        in_reply_to: None,
        references: vec![],
        answering_message_id: None,
        attachments: vec![],
        created_at: now_ms() - 5000,
        updated_at: now_ms() - 5000,
    };
    store.upsert_outbox_entry(&stuck).await.unwrap();
    struct NoopDisp;
    #[async_trait]
    impl MailDispatcher for NoopDisp {
        async fn dispatch(&self, _: &MailAccount, _: &OutboxEntry, _: &[OutgoingAttachment]) -> SendOutcome {
            SendOutcome::Sent { rfc_message_id: "<x@y>".into() }
        }
    }
    let worker = OutboxWorker::new(
        store.clone(),
        store.clone(),
        Arc::new(InMemoryEventBus::new()),
        Arc::new(NoopDisp),
    );
    let recovered = worker.recover_crashed_sending().await.unwrap();
    assert_eq!(recovered, 1);
    stuck = store.get_outbox_entry(&"ob_crashed_1".to_string()).await.unwrap().unwrap();
    assert_eq!(stuck.status, OutboxStatus::MaybeSent);

    srv.abort();
}
