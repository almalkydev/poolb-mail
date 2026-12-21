//! Folders, labels, inbox tabs, categories, threads, messages, drafts, outbox, snooze, and transfers.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use ts_rs::TS;

use super::calendar::CalendarInvite;
use super::common::{
    AccountId, DraftId, EmailAddress, FolderId, LabelColor, LabelKey, MessageId, OutboxId,
    SignatureId, ThreadId, TimestampMs,
};

/// Standard mailbox / folder semantic role.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
pub enum MailboxRole {
    #[default]
    Inbox,
    Important,
    Flagged,
    WaitingForReply,
    Snoozed,
    Scheduled,
    Drafts,
    Sent,
    Archive,
    All,
    Junk,
    Trash,
    Other,
}

/// Local & remote folder representation.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct Folder {
    pub id: FolderId,
    pub account_id: AccountId,
    pub path: String,
    pub name: String,
    pub delimiter: Option<String>,
    pub role: MailboxRole,
    pub is_selectable: bool,
    pub show_in_sidebar: bool,
    pub uid_validity: u32,
    pub uid_next: u32,
    #[ts(type = "number | null")]
    pub highest_modseq: Option<u64>,
    pub delta_link: Option<String>,
    pub unread_count: u32,
    pub total_count: u32,
    pub sort_order: i32,
}

/// Mail label (7 built-in defaults + unlimited custom labels).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct MailLabel {
    pub key: LabelKey,
    pub name: String,
    pub color: LabelColor,
    pub icon: String,
    pub is_default: bool,
    pub show_in_sidebar: bool,
    pub sort_order: i32,
}

impl MailLabel {
    /// Returns the 7 default labels defined in the Poolb Mail design specification.
    #[must_use]
    pub fn defaults() -> Vec<Self> {
        vec![
            Self {
                key: "followup".to_string(),
                name: "Waiting for Reply".to_string(),
                color: LabelColor::Orange,
                icon: "clock".to_string(),
                is_default: true,
                show_in_sidebar: true,
                sort_order: 0,
            },
            Self {
                key: "cat:receipts".to_string(),
                name: "Receipts".to_string(),
                color: LabelColor::Rose,
                icon: "receipt".to_string(),
                is_default: true,
                show_in_sidebar: true,
                sort_order: 1,
            },
            Self {
                key: "cat:promotions".to_string(),
                name: "Promotions".to_string(),
                color: LabelColor::Amber,
                icon: "megaphone".to_string(),
                is_default: true,
                show_in_sidebar: true,
                sort_order: 2,
            },
            Self {
                key: "cat:security".to_string(),
                name: "Security".to_string(),
                color: LabelColor::Blue,
                icon: "shield".to_string(),
                is_default: true,
                show_in_sidebar: true,
                sort_order: 3,
            },
            Self {
                key: "cat:social".to_string(),
                name: "Social".to_string(),
                color: LabelColor::Violet,
                icon: "users".to_string(),
                is_default: true,
                show_in_sidebar: true,
                sort_order: 4,
            },
            Self {
                key: "cat:updates".to_string(),
                name: "Updates".to_string(),
                color: LabelColor::Teal,
                icon: "bell".to_string(),
                is_default: true,
                show_in_sidebar: true,
                sort_order: 5,
            },
            Self {
                key: "cat:newsletters".to_string(),
                name: "Newsletters".to_string(),
                color: LabelColor::Green,
                icon: "newspaper".to_string(),
                is_default: true,
                show_in_sidebar: true,
                sort_order: 6,
            },
        ]
    }
}

/// Deterministic + AI mail category classification.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
pub enum MailCategory {
    #[default]
    Primary,
    Updates,
    Promotions,
    Social,
    Newsletters,
    Receipts,
    Security,
    WaitingForReply,
}

/// Inbox tab identity.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
pub enum InboxTabKind {
    All,
    #[default]
    Primary,
    Updates,
    Promotions,
    Social,
    Newsletters,
    Receipts,
    Security,
    WaitingForReply,
    Custom,
}

/// Inbox category / custom label tab pill.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct InboxTab {
    pub id: String,
    pub name: String,
    pub kind: InboxTabKind,
    pub color_hex: String,
    pub enabled: bool,
    pub categories: Vec<MailCategory>,
    pub label_keys: Vec<LabelKey>,
    pub sort_order: i32,
    pub unread_count: u32,
}

impl InboxTab {
    #[must_use]
    pub fn defaults() -> Vec<Self> {
        vec![
            Self {
                id: "primary".to_string(),
                name: "Primary".to_string(),
                kind: InboxTabKind::Primary,
                color_hex: "#0A84FF".to_string(),
                enabled: true,
                categories: vec![MailCategory::Primary, MailCategory::Security],
                label_keys: vec![],
                sort_order: 0,
                unread_count: 0,
            },
            Self {
                id: "updates".to_string(),
                name: "Updates".to_string(),
                kind: InboxTabKind::Updates,
                color_hex: "#BF5AF2".to_string(),
                enabled: true,
                categories: vec![MailCategory::Updates, MailCategory::Receipts],
                label_keys: vec![],
                sort_order: 1,
                unread_count: 0,
            },
            Self {
                id: "promotions".to_string(),
                name: "Promotions".to_string(),
                kind: InboxTabKind::Promotions,
                color_hex: "#FF375F".to_string(),
                enabled: true,
                categories: vec![MailCategory::Promotions, MailCategory::Newsletters],
                label_keys: vec![],
                sort_order: 2,
                unread_count: 0,
            },
            Self {
                id: "social".to_string(),
                name: "Social".to_string(),
                kind: InboxTabKind::Social,
                color_hex: "#30D158".to_string(),
                enabled: true,
                categories: vec![MailCategory::Social],
                label_keys: vec![],
                sort_order: 3,
                unread_count: 0,
            },
        ]
    }
}

/// SPF / DKIM / DMARC authentication evaluation result.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
pub enum AuthCheckResult {
    Pass,
    Fail,
    SoftFail,
    Neutral,
    #[default]
    None,
    TempError,
    PermError,
}

/// Parsed SPF/DKIM/DMARC authentication status for a message.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct MessageAuthStatus {
    pub spf: AuthCheckResult,
    pub dkim: AuthCheckResult,
    pub dmarc: AuthCheckResult,
    pub dkim_domain: Option<String>,
    pub summary: Option<String>,
}

/// Phishing / deceptive link warning category.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
pub enum PhishingWarningKind {
    DisplayUrlMismatch,
    PunycodeHomograph,
    AuthFailure,
    ReplyToMismatch,
    SuspiciousAttachment,
    LookalikeDomain,
}

/// Phishing or link-integrity warning surfaced in the reader.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct PhishingWarning {
    pub kind: PhishingWarningKind,
    pub message: String,
    pub detail: Option<String>,
    pub href: Option<String>,
}

/// Message file attachment metadata (bytes stored in CAS blob store).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct Attachment {
    pub id: String,
    pub message_id: MessageId,
    pub filename: String,
    pub content_type: String,
    #[ts(type = "number")]
    pub size_bytes: u64,
    pub content_id: Option<String>,
    pub is_inline: bool,
    pub blob_hash: Option<String>,
    pub downloaded: bool,
}

/// Inline `cid:` attachment reference resolved locally via `poolb-cid://`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct InlineCid {
    pub content_id: String,
    pub content_type: String,
    pub blob_hash: String,
    #[ts(type = "number")]
    pub size_bytes: u64,
}

/// Denormalized conversation thread projection for fast indexed list rendering.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct Thread {
    pub id: ThreadId,
    pub account_id: AccountId,
    pub folder_id: FolderId,
    pub thread_key: String,
    pub subject: String,
    pub snippet: String,
    pub participants: Vec<EmailAddress>,
    pub last_sender: EmailAddress,
    pub message_count: u32,
    pub unread_count: u32,
    pub is_read: bool,
    pub is_starred: bool,
    pub is_pinned: bool,
    pub is_muted: bool,
    pub is_answered: bool,
    pub is_draft: bool,
    pub has_attachments: bool,
    pub has_calendar_invite: bool,
    pub category: MailCategory,
    pub triage_group: Option<String>,
    pub ai_summary: Option<String>,
    pub label_keys: Vec<LabelKey>,
    #[ts(type = "number | null")]
    pub snooze_until: Option<TimestampMs>,
    #[ts(type = "number | null")]
    pub follow_up_at: Option<TimestampMs>,
    #[ts(type = "number")]
    pub first_message_at: TimestampMs,
    #[ts(type = "number")]
    pub last_message_at: TimestampMs,
}

/// Full parsed, sanitized email message.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct Message {
    pub id: MessageId,
    pub thread_id: ThreadId,
    pub account_id: AccountId,
    pub folder_id: FolderId,
    #[ts(type = "number")]
    pub uid: u64,
    pub remote_id: Option<String>,
    pub rfc_message_id: Option<String>,
    pub in_reply_to: Option<String>,
    pub references: Vec<String>,
    pub thread_key: String,
    pub from: EmailAddress,
    pub to: Vec<EmailAddress>,
    pub cc: Vec<EmailAddress>,
    pub bcc: Vec<EmailAddress>,
    pub reply_to: Vec<EmailAddress>,
    pub subject: String,
    pub snippet: String,
    pub sanitized_html: Option<String>,
    pub plain_text: Option<String>,
    pub headers: BTreeMap<String, String>,
    #[ts(type = "number")]
    pub date: TimestampMs,
    #[ts(type = "number")]
    pub internal_date: TimestampMs,
    #[ts(type = "number")]
    pub size_bytes: u64,
    pub is_read: bool,
    pub is_starred: bool,
    pub is_answered: bool,
    pub is_forwarded: bool,
    pub is_draft: bool,
    pub has_attachments: bool,
    pub list_unsubscribe: Option<String>,
    pub list_unsubscribe_post: Option<String>,
    pub list_id: Option<String>,
    pub precedence: Option<String>,
    pub category: MailCategory,
    pub triage_group: Option<String>,
    pub label_keys: Vec<LabelKey>,
    pub tracking_blocked_count: u32,
    pub blocked_tracker_domains: Vec<String>,
    pub remote_images_blocked: bool,
    pub remote_images_count: u32,
    pub phishing_warnings: Vec<PhishingWarning>,
    pub auth_status: Option<MessageAuthStatus>,
    pub inline_cids: Vec<InlineCid>,
    pub attachments: Vec<Attachment>,
    pub calendar_invite: Option<CalendarInvite>,
    pub body_blob_hash: Option<String>,
    pub ai_summary: Option<String>,
}

/// Compose context mode.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
pub enum ReplyMode {
    #[default]
    New,
    Reply,
    ReplyAll,
    Forward,
    FollowUp,
}

/// File attached to an unsent draft or outbox item.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct DraftAttachment {
    pub id: String,
    pub filename: String,
    pub content_type: String,
    #[ts(type = "number")]
    pub size_bytes: u64,
    pub file_path: Option<String>,
    pub blob_hash: Option<String>,
}

/// Editable message draft persisted locally (and optionally synced to IMAP Drafts).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct Draft {
    pub id: DraftId,
    pub account_id: AccountId,
    pub alias_id: Option<String>,
    pub from: Option<EmailAddress>,
    pub to: Vec<EmailAddress>,
    pub cc: Vec<EmailAddress>,
    pub bcc: Vec<EmailAddress>,
    pub subject: String,
    pub html_body: String,
    pub plain_body: String,
    pub quote_html: Option<String>,
    pub quote_text: Option<String>,
    pub in_reply_to: Option<String>,
    pub references: Vec<String>,
    pub reply_to_message_id: Option<MessageId>,
    pub reply_mode: Option<ReplyMode>,
    pub attachments: Vec<DraftAttachment>,
    pub signature_id: Option<SignatureId>,
    #[ts(type = "number | null")]
    pub remote_uid: Option<u64>,
    #[ts(type = "number")]
    pub created_at: TimestampMs,
    #[ts(type = "number")]
    pub updated_at: TimestampMs,
}

/// Durable Outbox delivery state machine.
///
/// `MaybeSent` is critical: if SMTP drops after flushing the final `.` terminator,
/// Poolb Mail NEVER auto-retries to prevent duplicate emails.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
pub enum OutboxStatus {
    #[default]
    PendingUndo,
    Scheduled,
    Sending,
    Sent,
    Failed,
    MaybeSent,
}

/// Durable outgoing email queued for Undo Send, Scheduled Send, or immediate SMTP dispatch.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct OutboxEntry {
    pub id: OutboxId,
    pub account_id: AccountId,
    pub alias_id: Option<String>,
    pub draft_id: Option<DraftId>,
    pub status: OutboxStatus,
    #[ts(type = "number | null")]
    pub undo_until: Option<TimestampMs>,
    #[ts(type = "number | null")]
    pub scheduled_at: Option<TimestampMs>,
    #[ts(type = "number")]
    pub send_at: TimestampMs,
    pub attempts: u32,
    #[ts(type = "number | null")]
    pub last_attempt_at: Option<TimestampMs>,
    pub failure_reason: Option<String>,
    pub reopens_compose: bool,
    pub to: Vec<EmailAddress>,
    pub cc: Vec<EmailAddress>,
    pub bcc: Vec<EmailAddress>,
    pub subject: String,
    pub html_body: String,
    pub plain_body: String,
    pub in_reply_to: Option<String>,
    pub references: Vec<String>,
    pub answering_message_id: Option<MessageId>,
    pub attachments: Vec<DraftAttachment>,
    #[ts(type = "number")]
    pub created_at: TimestampMs,
    #[ts(type = "number")]
    pub updated_at: TimestampMs,
}

/// Quick snooze time preset category.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
pub enum SnoozePresetKind {
    LaterToday,
    ThisEvening,
    TomorrowMorning,
    TomorrowAfternoon,
    ThisWeekend,
    NextWeek,
    Custom,
}

/// User-configurable snooze preset option.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct SnoozePreset {
    pub id: String,
    pub label: String,
    pub kind: SnoozePresetKind,
    pub hour: u8,
    pub minute: u8,
    pub offset_hours: Option<u32>,
}

impl SnoozePreset {
    #[must_use]
    pub fn defaults() -> Vec<Self> {
        vec![
            Self {
                id: "later_today".to_string(),
                label: "Later Today".to_string(),
                kind: SnoozePresetKind::LaterToday,
                hour: 17,
                minute: 0,
                offset_hours: Some(3),
            },
            Self {
                id: "this_evening".to_string(),
                label: "This Evening".to_string(),
                kind: SnoozePresetKind::ThisEvening,
                hour: 18,
                minute: 0,
                offset_hours: None,
            },
            Self {
                id: "tomorrow_morning".to_string(),
                label: "Tomorrow Morning".to_string(),
                kind: SnoozePresetKind::TomorrowMorning,
                hour: 8,
                minute: 0,
                offset_hours: None,
            },
            Self {
                id: "this_weekend".to_string(),
                label: "This Weekend".to_string(),
                kind: SnoozePresetKind::ThisWeekend,
                hour: 8,
                minute: 0,
                offset_hours: None,
            },
            Self {
                id: "next_week".to_string(),
                label: "Next Week".to_string(),
                kind: SnoozePresetKind::NextWeek,
                hour: 8,
                minute: 0,
                offset_hours: None,
            },
        ]
    }
}

/// Active snooze record tracked by the 15-second wake timer.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct SnoozedMessage {
    pub id: String,
    pub account_id: AccountId,
    pub message_id: MessageId,
    pub rfc_message_id: String,
    #[ts(type = "number")]
    pub until: TimestampMs,
    pub snooze_folder: String,
    pub return_folder: String,
}

/// Saved search folder field selector.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
pub enum SearchField {
    #[default]
    All,
    From,
    To,
    Subject,
    Body,
}

/// Saved dynamic search folder filter criteria.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct SearchFolderCriteria {
    pub text: String,
    pub field: SearchField,
    pub account_ids: Option<Vec<AccountId>>,
    pub unread_only: bool,
    pub starred_only: bool,
    pub with_attachments: bool,
    pub days: Option<u32>,
    pub categories: Vec<MailCategory>,
    pub label_keys: Vec<LabelKey>,
}

/// User-saved smart search folder pinned in the sidebar.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct SearchFolder {
    pub id: String,
    pub name: String,
    pub icon: String,
    pub criteria: SearchFolderCriteria,
    pub sort_order: i32,
}

/// Cross-account transfer WAL per-item state machine.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
pub enum TransferStep {
    #[default]
    Waiting,
    Placing,
    Placed,
    Done,
    Undoing,
    Failed,
}

/// Per-message item inside a crash-safe cross-account transfer job.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct TransferItem {
    #[ts(type = "number")]
    pub source_uid: u64,
    pub rfc_message_id: Option<String>,
    #[ts(type = "number")]
    pub internal_date: TimestampMs,
    pub flags: Vec<String>,
    pub temp_blob_hash: Option<String>,
    #[ts(type = "number | null")]
    pub target_uid: Option<u64>,
    pub step: TransferStep,
    pub already_existed_at_target: bool,
    pub error: Option<String>,
}

/// Durable write-ahead journal for cross-account move/copy operations.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct TransferJob {
    pub id: String,
    pub source_account_id: AccountId,
    pub source_folder_path: String,
    pub source_uid_validity: u32,
    pub target_account_id: AccountId,
    pub target_folder_path: String,
    pub target_uid_validity: u32,
    pub is_copy: bool,
    pub undoing: bool,
    pub items: Vec<TransferItem>,
    #[ts(type = "number")]
    pub created_at: TimestampMs,
    #[ts(type = "number")]
    pub updated_at: TimestampMs,
}
