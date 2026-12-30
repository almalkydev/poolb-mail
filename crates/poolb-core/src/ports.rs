//! Hexagonal async trait ports and coalescable real-time `AppEvent` bus.
//!
//! `poolb-mail`, `poolb-ai`, `poolb-mcp`, and `poolb-cli` depend ONLY on these traits
//! (never directly on `poolb-db`), enabling parallel builds and fast in-memory tests.

use std::collections::{BTreeSet, HashMap};

use async_trait::async_trait;
use serde::{Deserialize, Serialize};
use ts_rs::TS;

use crate::error::PoolbResult;
use crate::models::*;

pub use crate::secrets::{InMemorySecretVault, SecretHint, SecretScope, SecretVault, WindowsCredentialVault};

/// Query parameters for paginated thread list fetching.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct ThreadListQuery {
    pub account_ids: Option<Vec<AccountId>>,
    pub folder_id: Option<FolderId>,
    pub mailbox_role: Option<MailboxRole>,
    pub category: Option<MailCategory>,
    pub categories: Option<Vec<MailCategory>>,
    pub label_key: Option<LabelKey>,
    pub triage_group: Option<String>,
    pub unread_only: bool,
    pub starred_only: bool,
    pub with_attachments: bool,
    pub cursor: Option<String>,
    pub limit: u32,
}

/// Structured FTS5 + operator search query.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct MailSearchQuery {
    pub raw_query: String,
    pub account_ids: Option<Vec<AccountId>>,
    pub include_trash: bool,
    pub include_junk: bool,
    pub unread_only: bool,
    pub starred_only: bool,
    pub with_attachments: bool,
    pub from: Option<String>,
    pub to: Option<String>,
    pub subject: Option<String>,
    pub category: Option<MailCategory>,
    pub label_key: Option<LabelKey>,
    #[ts(type = "number | null")]
    pub after_ts: Option<TimestampMs>,
    #[ts(type = "number | null")]
    pub before_ts: Option<TimestampMs>,
    pub cursor: Option<String>,
    pub limit: u32,
}

/// Atomic flag mutation batch for messages/threads.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct MessageFlagUpdate {
    pub message_ids: Vec<MessageId>,
    pub is_read: Option<bool>,
    pub is_starred: Option<bool>,
    pub is_answered: Option<bool>,
    pub is_muted: Option<bool>,
}

/// Per-account disk storage breakdown reported in Settings -> Storage.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct AccountStorageUsage {
    pub account_id: AccountId,
    pub email: String,
    #[ts(type = "number")]
    pub message_count: u64,
    #[ts(type = "number")]
    pub body_bytes: u64,
    #[ts(type = "number")]
    pub attachment_bytes: u64,
}

/// Aggregate local SQLite & CAS blob storage telemetry.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct StorageStats {
    #[ts(type = "number")]
    pub database_bytes: u64,
    #[ts(type = "number")]
    pub blobs_bytes: u64,
    #[ts(type = "number")]
    pub total_bytes: u64,
    #[ts(type = "number")]
    pub total_messages: u64,
    pub per_account: Vec<AccountStorageUsage>,
}

/// Undo snackbar action category.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
pub enum UndoToastKind {
    Send,
    Archive,
    Delete,
    Move,
    Label,
    Snooze,
    Rule,
}

/// Real-time backend-to-frontend events emitted over Tauri / EventBus (coalescable over 50ms).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(tag = "event", content = "payload", rename_all = "snake_case")]
pub enum AppEvent {
    ThreadsDelta {
        #[serde(rename = "accountId")]
        account_id: AccountId,
        #[serde(rename = "folderId")]
        folder_id: FolderId,
        #[serde(rename = "upsertedIds")]
        upserted_ids: Vec<ThreadId>,
        #[serde(rename = "removedIds")]
        removed_ids: Vec<ThreadId>,
        #[serde(rename = "unreadCount")]
        unread_count: u32,
    },
    MessageUpdated {
        #[serde(rename = "accountId")]
        account_id: AccountId,
        #[serde(rename = "messageId")]
        message_id: MessageId,
        #[serde(rename = "threadId")]
        thread_id: ThreadId,
    },
    FoldersChanged {
        #[serde(rename = "accountId")]
        account_id: AccountId,
    },
    AccountSyncStatus {
        #[serde(rename = "accountId")]
        account_id: AccountId,
        state: AccountSyncState,
    },
    OutboxUpdated {
        entry: Box<OutboxEntry>,
    },
    AiStreamChunk {
        #[serde(rename = "sessionId")]
        session_id: ChatSessionId,
        #[serde(rename = "messageId")]
        message_id: ChatMessageId,
        #[serde(rename = "deltaText")]
        delta_text: String,
        done: bool,
        #[serde(rename = "inputTokens")]
        input_tokens: u32,
        #[serde(rename = "outputTokens")]
        output_tokens: u32,
    },
    AiToolCallUpdated {
        #[serde(rename = "sessionId")]
        session_id: ChatSessionId,
        #[serde(rename = "messageId")]
        message_id: ChatMessageId,
        #[serde(rename = "toolCall")]
        tool_call: AiToolCall,
    },
    AiApprovalRequested {
        request: Box<AiApprovalRequest>,
    },
    NotificationTriggered {
        id: String,
        #[serde(rename = "accountId")]
        account_id: AccountId,
        #[serde(rename = "messageId")]
        message_id: MessageId,
        title: String,
        body: String,
        #[serde(rename = "senderEmail")]
        sender_email: String,
        actions: Vec<NotchAction>,
    },
    NotificationWithdrawn {
        #[serde(rename = "messageIds")]
        message_ids: Vec<MessageId>,
    },
    SettingsChanged {
        settings: Box<AppSettings>,
    },
    UndoToast {
        id: String,
        label: String,
        kind: UndoToastKind,
        #[serde(rename = "expiresAt")]
        #[ts(type = "number")]
        expires_at: TimestampMs,
    },
    NotchEvent {
        id: String,
        title: String,
        subtitle: String,
        #[serde(rename = "otpCode")]
        otp_code: Option<String>,
        #[serde(rename = "messageId")]
        message_id: Option<MessageId>,
        actions: Vec<NotchAction>,
    },
    ClassifierProgress {
        processed: u32,
        total: u32,
        running: bool,
    },
    BackupProgress {
        stage: String,
        percent: u8,
        done: bool,
        error: Option<String>,
    },
    McpAuditLogged {
        entry: McpAuditEntry,
    },
    OpenEmailRequested {
        #[serde(rename = "accountId")]
        account_id: AccountId,
        #[serde(rename = "messageId")]
        message_id: MessageId,
        #[serde(rename = "threadId")]
        thread_id: ThreadId,
    },
}

impl AppEvent {
    /// Coalesces a burst of high-frequency events (e.g., 500 synced headers over 50ms)
    /// into minimal batched events while preserving causal ordering for non-coalescable events.
    #[must_use]
    pub fn coalesce(events: Vec<Self>) -> Vec<Self> {
        let mut out: Vec<Self> = Vec::with_capacity(events.len());
        let mut thread_delta_idx: HashMap<(AccountId, FolderId), usize> = HashMap::new();
        let mut sync_status_idx: HashMap<AccountId, usize> = HashMap::new();
        let mut folders_changed_seen: BTreeSet<AccountId> = BTreeSet::new();
        let mut settings_idx: Option<usize> = None;
        let mut classifier_idx: Option<usize> = None;

        for ev in events {
            match ev {
                Self::ThreadsDelta {
                    account_id,
                    folder_id,
                    upserted_ids,
                    removed_ids,
                    unread_count,
                } => {
                    let key = (account_id.clone(), folder_id.clone());
                    if let Some(&idx) = thread_delta_idx.get(&key) {
                        if let Self::ThreadsDelta {
                            upserted_ids: existing_upserted,
                            removed_ids: existing_removed,
                            unread_count: existing_unread,
                            ..
                        } = &mut out[idx]
                        {
                            for id in upserted_ids {
                                if !existing_upserted.contains(&id) {
                                    existing_upserted.push(id);
                                }
                            }
                            for id in removed_ids {
                                if !existing_removed.contains(&id) {
                                    existing_removed.push(id);
                                }
                            }
                            *existing_unread = unread_count;
                        }
                    } else {
                        let idx = out.len();
                        thread_delta_idx.insert(key, idx);
                        out.push(Self::ThreadsDelta {
                            account_id,
                            folder_id,
                            upserted_ids,
                            removed_ids,
                            unread_count,
                        });
                    }
                }
                Self::AccountSyncStatus { account_id, state } => {
                    if let Some(&idx) = sync_status_idx.get(&account_id) {
                        out[idx] = Self::AccountSyncStatus { account_id, state };
                    } else {
                        let idx = out.len();
                        sync_status_idx.insert(account_id.clone(), idx);
                        out.push(Self::AccountSyncStatus { account_id, state });
                    }
                }
                Self::FoldersChanged { account_id } => {
                    if folders_changed_seen.insert(account_id.clone()) {
                        out.push(Self::FoldersChanged { account_id });
                    }
                }
                Self::SettingsChanged { settings } => {
                    if let Some(idx) = settings_idx {
                        out[idx] = Self::SettingsChanged { settings };
                    } else {
                        settings_idx = Some(out.len());
                        out.push(Self::SettingsChanged { settings });
                    }
                }
                Self::ClassifierProgress {
                    processed,
                    total,
                    running,
                } => {
                    if let Some(idx) = classifier_idx {
                        out[idx] = Self::ClassifierProgress {
                            processed,
                            total,
                            running,
                        };
                    } else {
                        classifier_idx = Some(out.len());
                        out.push(Self::ClassifierProgress {
                            processed,
                            total,
                            running,
                        });
                    }
                }
                other => out.push(other),
            }
        }
        out
    }
}

/// Mail persistence port implemented by `poolb-db`.
#[async_trait]
pub trait MailStore: Send + Sync {
    async fn list_folders(&self, account_id: Option<&AccountId>) -> PoolbResult<Vec<Folder>>;
    async fn upsert_folder(&self, folder: &Folder) -> PoolbResult<()>;
    async fn delete_folder(&self, folder_id: &FolderId) -> PoolbResult<()>;

    async fn list_threads(&self, query: &ThreadListQuery) -> PoolbResult<PageResponse<Thread>>;
    async fn get_thread(&self, thread_id: &ThreadId) -> PoolbResult<Option<Thread>>;
    async fn get_thread_messages(&self, thread_id: &ThreadId) -> PoolbResult<Vec<Message>>;

    async fn get_message(&self, message_id: &MessageId) -> PoolbResult<Option<Message>>;
    async fn upsert_messages(&self, messages: &[Message]) -> PoolbResult<Vec<ThreadId>>;
    async fn delete_messages(&self, message_ids: &[MessageId]) -> PoolbResult<()>;
    async fn update_message_flags(&self, update: &MessageFlagUpdate) -> PoolbResult<()>;
    async fn move_messages_local(
        &self,
        message_ids: &[MessageId],
        target_folder_id: &FolderId,
    ) -> PoolbResult<()>;
    async fn set_message_labels(
        &self,
        message_ids: &[MessageId],
        add: &[LabelKey],
        remove: &[LabelKey],
    ) -> PoolbResult<()>;
    async fn set_message_triage_group(
        &self,
        message_id: &MessageId,
        group_id: Option<&str>,
    ) -> PoolbResult<()>;
    async fn set_message_ai_summary(
        &self,
        message_id: &MessageId,
        summary: &str,
    ) -> PoolbResult<()>;

    async fn search_messages(&self, query: &MailSearchQuery) -> PoolbResult<PageResponse<Thread>>;

    async fn list_labels(&self) -> PoolbResult<Vec<MailLabel>>;
    async fn upsert_label(&self, label: &MailLabel) -> PoolbResult<()>;
    async fn delete_label(&self, key: &LabelKey) -> PoolbResult<()>;

    async fn list_search_folders(&self) -> PoolbResult<Vec<SearchFolder>>;
    async fn upsert_search_folder(&self, folder: &SearchFolder) -> PoolbResult<()>;
    async fn delete_search_folder(&self, id: &str) -> PoolbResult<()>;

    async fn list_drafts(&self, account_id: Option<&AccountId>) -> PoolbResult<Vec<Draft>>;
    async fn get_draft(&self, draft_id: &DraftId) -> PoolbResult<Option<Draft>>;
    async fn upsert_draft(&self, draft: &Draft) -> PoolbResult<()>;
    async fn delete_draft(&self, draft_id: &DraftId) -> PoolbResult<()>;

    async fn list_outbox(&self) -> PoolbResult<Vec<OutboxEntry>>;
    async fn get_outbox_entry(&self, id: &OutboxId) -> PoolbResult<Option<OutboxEntry>>;
    async fn upsert_outbox_entry(&self, entry: &OutboxEntry) -> PoolbResult<()>;
    async fn delete_outbox_entry(&self, id: &OutboxId) -> PoolbResult<()>;
    async fn list_due_outbox_entries(&self, now: TimestampMs) -> PoolbResult<Vec<OutboxEntry>>;

    async fn list_snoozed(&self) -> PoolbResult<Vec<SnoozedMessage>>;
    async fn upsert_snoozed(&self, item: &SnoozedMessage) -> PoolbResult<()>;
    async fn delete_snoozed(&self, id: &str) -> PoolbResult<()>;
    async fn list_due_snoozed(&self, now: TimestampMs) -> PoolbResult<Vec<SnoozedMessage>>;

    async fn list_transfer_jobs(&self) -> PoolbResult<Vec<TransferJob>>;
    async fn upsert_transfer_job(&self, job: &TransferJob) -> PoolbResult<()>;
    async fn delete_transfer_job(&self, id: &str) -> PoolbResult<()>;

    async fn put_blob(&self, bytes: &[u8], compress: bool) -> PoolbResult<String>;
    async fn get_blob(&self, blake3_hash: &str) -> PoolbResult<Option<Vec<u8>>>;
    async fn storage_stats(&self) -> PoolbResult<StorageStats>;
    async fn clear_cached_bodies(&self, account_id: Option<&AccountId>) -> PoolbResult<u64>;
}

/// Account & Workspace persistence port.
#[async_trait]
pub trait AccountStore: Send + Sync {
    async fn list_accounts(&self) -> PoolbResult<Vec<MailAccount>>;
    async fn get_account(&self, id: &AccountId) -> PoolbResult<Option<MailAccount>>;
    async fn upsert_account(&self, account: &MailAccount) -> PoolbResult<()>;
    async fn delete_account(&self, id: &AccountId) -> PoolbResult<()>;
    async fn update_sync_state(
        &self,
        account_id: &AccountId,
        state: &AccountSyncState,
    ) -> PoolbResult<()>;

    async fn list_workspaces(&self) -> PoolbResult<Vec<Workspace>>;
    async fn upsert_workspace(&self, workspace: &Workspace) -> PoolbResult<()>;
    async fn delete_workspace(&self, id: &WorkspaceId) -> PoolbResult<()>;
}

/// Calendar & Events persistence port.
#[async_trait]
pub trait CalendarStore: Send + Sync {
    async fn list_calendars(&self) -> PoolbResult<Vec<Calendar>>;
    async fn upsert_calendar(&self, calendar: &Calendar) -> PoolbResult<()>;
    async fn delete_calendar(&self, id: &CalendarId) -> PoolbResult<()>;

    async fn list_events(
        &self,
        start_ms: TimestampMs,
        end_ms: TimestampMs,
        calendar_ids: Option<&[CalendarId]>,
    ) -> PoolbResult<Vec<CalendarEvent>>;
    async fn get_event(&self, id: &EventId) -> PoolbResult<Option<CalendarEvent>>;
    async fn upsert_event(&self, event: &CalendarEvent) -> PoolbResult<()>;
    async fn delete_event(&self, id: &EventId) -> PoolbResult<()>;
    async fn update_rsvp(&self, event_id: &EventId, status: RsvpStatus) -> PoolbResult<()>;
}

/// Contacts persistence port.
#[async_trait]
pub trait ContactStore: Send + Sync {
    async fn list_contacts(
        &self,
        group: ContactGroup,
        search: Option<&str>,
        limit: u32,
    ) -> PoolbResult<Vec<Contact>>;
    async fn get_contact(&self, id: &ContactId) -> PoolbResult<Option<Contact>>;
    async fn find_by_email(&self, email: &str) -> PoolbResult<Option<Contact>>;
    async fn upsert_contact(&self, contact: &Contact) -> PoolbResult<()>;
    async fn delete_contact(&self, id: &ContactId) -> PoolbResult<()>;
    async fn set_starred(&self, id: &ContactId, starred: bool) -> PoolbResult<()>;
    async fn set_hidden(&self, id: &ContactId, hidden: bool) -> PoolbResult<()>;
}

/// Notes & Bookmarks persistence port.
#[async_trait]
pub trait NoteBookmarkStore: Send + Sync {
    async fn list_notes(&self, search: Option<&str>) -> PoolbResult<Vec<Note>>;
    async fn get_note(&self, id: &NoteId) -> PoolbResult<Option<Note>>;
    async fn upsert_note(&self, note: &Note) -> PoolbResult<()>;
    async fn delete_note(&self, id: &NoteId) -> PoolbResult<()>;

    async fn list_bookmarks(
        &self,
        search: Option<&str>,
        folder: Option<&str>,
    ) -> PoolbResult<Vec<Bookmark>>;
    async fn get_bookmark(&self, id: &BookmarkId) -> PoolbResult<Option<Bookmark>>;
    async fn upsert_bookmark(&self, bookmark: &Bookmark) -> PoolbResult<()>;
    async fn delete_bookmark(&self, id: &BookmarkId) -> PoolbResult<()>;
}

/// Application settings & generic key-value persistence port.
#[async_trait]
pub trait SettingsStore: Send + Sync {
    async fn load_settings(&self) -> PoolbResult<AppSettings>;
    async fn save_settings(&self, settings: &AppSettings) -> PoolbResult<()>;
    async fn get_kv(&self, key: &str) -> PoolbResult<Option<String>>;
    async fn set_kv(&self, key: &str, value: &str) -> PoolbResult<()>;
    async fn delete_kv(&self, key: &str) -> PoolbResult<()>;
}

/// Mail rules, rule undo log, signatures, and compose templates persistence port.
#[async_trait]
pub trait RulesStore: Send + Sync {
    async fn list_rules(&self) -> PoolbResult<Vec<MailRule>>;
    async fn upsert_rule(&self, rule: &MailRule) -> PoolbResult<()>;
    async fn delete_rule(&self, id: &RuleId) -> PoolbResult<()>;

    async fn list_rule_undo_entries(&self, limit: u32) -> PoolbResult<Vec<RuleUndoEntry>>;
    async fn append_rule_undo_entry(&self, entry: &RuleUndoEntry) -> PoolbResult<()>;
    async fn mark_rule_undone(&self, id: &str) -> PoolbResult<()>;

    async fn list_signatures(&self, account_id: Option<&AccountId>)
        -> PoolbResult<Vec<SavedSignature>>;
    async fn upsert_signature(&self, signature: &SavedSignature) -> PoolbResult<()>;
    async fn delete_signature(&self, id: &SignatureId) -> PoolbResult<()>;

    async fn list_templates(&self) -> PoolbResult<Vec<EmailTemplate>>;
    async fn upsert_template(&self, template: &EmailTemplate) -> PoolbResult<()>;
    async fn delete_template(&self, id: &TemplateId) -> PoolbResult<()>;
}

/// AI memory records, writing style profiles, and Ask AI chat session persistence port.
#[async_trait]
pub trait MemoryStore: Send + Sync {
    async fn list_memory_entries(
        &self,
        account_id: Option<&AccountId>,
        limit: u32,
    ) -> PoolbResult<Vec<MemoryEntry>>;
    async fn upsert_memory_entry(&self, entry: &MemoryEntry) -> PoolbResult<()>;
    async fn forget_recipient(&self, email: &str) -> PoolbResult<u64>;
    async fn forget_account(&self, account_id: &AccountId) -> PoolbResult<u64>;
    async fn forget_all_memory(&self) -> PoolbResult<()>;
    async fn writing_style_profile(&self) -> PoolbResult<WritingStyleProfile>;

    async fn list_chat_sessions(&self, limit: u32) -> PoolbResult<Vec<AiChatSession>>;
    async fn get_chat_session(&self, id: &ChatSessionId) -> PoolbResult<Option<AiChatSession>>;
    async fn upsert_chat_session(&self, session: &AiChatSession) -> PoolbResult<()>;
    async fn delete_chat_session(&self, id: &ChatSessionId) -> PoolbResult<()>;
}

/// MCP & CLI audit trail persistence port.
#[async_trait]
pub trait AuditStore: Send + Sync {
    async fn append_audit_entry(&self, entry: &McpAuditEntry) -> PoolbResult<()>;
    async fn list_audit_entries(
        &self,
        source: Option<McpAuditSource>,
        limit: u32,
    ) -> PoolbResult<Vec<McpAuditEntry>>;
    async fn clear_audit_entries(&self) -> PoolbResult<()>;
}

/// Real-time event bus bridging backend workers to the Tauri desktop shell & UI.
pub trait EventBus: Send + Sync {
    fn emit(&self, event: AppEvent);

    fn emit_batch(&self, events: Vec<AppEvent>) {
        for ev in AppEvent::coalesce(events) {
            self.emit(ev);
        }
    }
}

/// Recording in-memory event bus for headless tests.
#[derive(Debug, Default)]
pub struct InMemoryEventBus {
    events: std::sync::Mutex<Vec<AppEvent>>,
}

impl InMemoryEventBus {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    #[must_use]
    pub fn drain(&self) -> Vec<AppEvent> {
        let mut guard = self.events.lock().expect("event bus lock");
        std::mem::take(&mut *guard)
    }
}

impl EventBus for InMemoryEventBus {
    fn emit(&self, event: AppEvent) {
        if let Ok(mut guard) = self.events.lock() {
            guard.push(event);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn event_coalescing_merges_thread_deltas_and_latest_status() {
        let coalesced = AppEvent::coalesce(vec![
            AppEvent::ThreadsDelta {
                account_id: "acc1".into(),
                folder_id: "inbox".into(),
                upserted_ids: vec!["t1".into(), "t2".into()],
                removed_ids: vec![],
                unread_count: 2,
            },
            AppEvent::ThreadsDelta {
                account_id: "acc1".into(),
                folder_id: "inbox".into(),
                upserted_ids: vec!["t2".into(), "t3".into()],
                removed_ids: vec!["t0".into()],
                unread_count: 5,
            },
            AppEvent::FoldersChanged {
                account_id: "acc1".into(),
            },
            AppEvent::FoldersChanged {
                account_id: "acc1".into(),
            },
        ]);

        assert_eq!(coalesced.len(), 2);
        match &coalesced[0] {
            AppEvent::ThreadsDelta {
                upserted_ids,
                removed_ids,
                unread_count,
                ..
            } => {
                assert_eq!(upserted_ids, &vec!["t1", "t2", "t3"]);
                assert_eq!(removed_ids, &vec!["t0"]);
                assert_eq!(*unread_count, 5);
            }
            _ => panic!("expected coalesced ThreadsDelta"),
        }
    }
}
