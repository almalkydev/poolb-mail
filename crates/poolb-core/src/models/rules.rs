//! Mail rules (12 conditions, 12 actions, loop protection, undo log), signatures, and templates.

use serde::{Deserialize, Serialize};
use ts_rs::TS;

use super::common::{
    AccountId, EmailAddress, LabelKey, MessageId, RuleId, SignatureId, TemplateId, TimestampMs,
};
use super::mail::DraftAttachment;

/// All 12 rule condition fields from the Poolb Mail specification.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
pub enum RuleField {
    From,
    To,
    Cc,
    AnyRecipient,
    ReplyTo,
    Subject,
    Body,
    AttachmentName,
    HasAttachments,
    MailingList,
    Category,
    Ai,
}

/// Comparison operator for a rule condition.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
pub enum RuleOperator {
    #[default]
    Contains,
    NotContains,
    Equals,
    NotEquals,
    StartsWith,
    EndsWith,
    MatchesRegex,
    Is,
    IsNot,
}

/// Single condition predicate evaluated inside a mail rule.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct RuleCondition {
    pub field: RuleField,
    pub operator: RuleOperator,
    pub value: String,
}

/// All 12 rule actions from the Poolb Mail specification.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum RuleAction {
    MoveTo {
        #[serde(rename = "accountId")]
        account_id: Option<AccountId>,
        #[serde(rename = "folderPath")]
        folder_path: String,
    },
    CopyTo {
        #[serde(rename = "accountId")]
        account_id: Option<AccountId>,
        #[serde(rename = "folderPath")]
        folder_path: String,
    },
    Archive,
    Trash,
    Junk,
    MarkRead,
    Star,
    AddLabel {
        #[serde(rename = "labelKey")]
        label_key: LabelKey,
    },
    Forward {
        addresses: Vec<String>,
    },
    Reply {
        text: String,
    },
    Mute,
    AlwaysNotify,
}

/// Mandatory loop-protection guardrails for `Forward` and `Reply` rule actions.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct RuleLoopProtection {
    /// Refuse to fire if sender matches any configured account, alias, or `+tag` variant.
    pub refuse_self_sender: bool,
    /// Refuse to fire if `Auto-Submitted` header is present and not `"no"`.
    pub refuse_auto_submitted: bool,
    /// Refuse to fire if `Precedence` is `bulk`, `junk`, `list`, or `auto_reply`.
    pub refuse_bulk_precedence: bool,
    /// Refuse to fire for `noreply@`, `no-reply@`, `mailer-daemon@`, etc.
    pub refuse_noreply_senders: bool,
    /// Deduplicate executions by RFC `Message-ID` so a rule never runs twice on the same message.
    pub dedup_by_message_id: bool,
    /// Safety ceiling on automated replies/forwards per hour.
    pub max_auto_actions_per_hour: u32,
}

impl Default for RuleLoopProtection {
    fn default() -> Self {
        Self {
            refuse_self_sender: true,
            refuse_auto_submitted: true,
            refuse_bulk_precedence: true,
            refuse_noreply_senders: true,
            dedup_by_message_id: true,
            max_auto_actions_per_hour: 30,
        }
    }
}

/// Persisted mail automation rule.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct MailRule {
    pub id: RuleId,
    pub name: String,
    pub enabled: bool,
    pub sort_order: i32,
    pub match_all: bool,
    pub stops_other_rules: bool,
    /// Empty list applies to every account.
    pub account_ids: Vec<AccountId>,
    pub conditions: Vec<RuleCondition>,
    pub actions: Vec<RuleAction>,
    pub loop_protection: RuleLoopProtection,
    #[ts(type = "number")]
    pub created_at: TimestampMs,
    #[ts(type = "number")]
    pub updated_at: TimestampMs,
}

/// Recorded rule execution retained (last 200 entries) to support one-click undo.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct RuleUndoEntry {
    pub id: String,
    #[ts(type = "number")]
    pub created_at: TimestampMs,
    pub account_id: AccountId,
    pub rule_ids: Vec<RuleId>,
    pub message_ids: Vec<MessageId>,
    pub moved_from_folder: Option<String>,
    pub moved_to_folder: Option<String>,
    pub copied_to_folder: Option<String>,
    pub marked_read: bool,
    pub starred: bool,
    pub added_labels: Vec<LabelKey>,
    pub forwarded_to: Vec<String>,
    pub replied: bool,
    pub muted: bool,
    pub undone: bool,
}

/// Rich signature piece kind.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
pub enum SignaturePieceKind {
    Text,
    Link,
    Image,
    Divider,
    Social,
}

/// Structured component of a saved email signature.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct SignaturePiece {
    pub kind: SignaturePieceKind,
    pub value: String,
    pub href: Option<String>,
}

/// Reusable email signature attached to an account or alias.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct SavedSignature {
    pub id: SignatureId,
    pub account_id: Option<AccountId>,
    pub name: String,
    pub pieces: Vec<SignaturePiece>,
    pub html: String,
    pub plain_text: String,
    pub include_separator: bool,
    #[ts(type = "number")]
    pub updated_at: TimestampMs,
}

/// Reusable compose email template.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct EmailTemplate {
    pub id: TemplateId,
    pub name: String,
    pub to: Vec<EmailAddress>,
    pub cc: Vec<EmailAddress>,
    pub bcc: Vec<EmailAddress>,
    pub subject: String,
    pub html_body: String,
    pub plain_body: String,
    pub attachments: Vec<DraftAttachment>,
    pub from_account_id: Option<AccountId>,
    pub from_alias_id: Option<String>,
    pub sort_order: i32,
    #[ts(type = "number | null")]
    pub last_used_at: Option<TimestampMs>,
    #[ts(type = "number")]
    pub updated_at: TimestampMs,
}
