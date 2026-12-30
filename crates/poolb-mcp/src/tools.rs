//! Complete MCP `2025-06-18` Annotated Tool Registry & Executors for Poolb Mail.
//!
//! Includes:
//! - All 23 core Mail tools from `spec-ai.md` Section 7.2 (with exact `readOnlyHint`,
//!   `destructiveHint`, `idempotentHint`, `openWorldHint` annotations).
//! - Extended Poolb workspace tools (Calendar list/create/update/delete, Contacts search,
//!   Notes & Bookmarks search, Triage/Summarize, AI Memory search) gated by `McpCapabilityMatrix`.
//! - Hardcoded non-overridable guardrails: Trash exclusion, 32-pattern OTP shield,
//!   untrusted-content framing, and max-200 batch limit.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use chrono::{DateTime, NaiveDate, TimeZone, Utc};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use tokio_util::sync::CancellationToken;

use poolb_ai::AiEngine;
use poolb_ai::classifier::classify_local;
use poolb_ai::memory::strip_quoted_reply;
use poolb_ai::shield::{
    TRASH_FORBIDDEN_ERROR, extract_readable_body, is_message_otp_shielded,
    is_message_visible_to_ai, is_sign_in_or_otp_email, is_trash_folder, is_trash_mailbox_name,
    truncate_chars, wrap_untrusted_payload,
};
use poolb_ai::tools::{MAX_PROPOSE_ACTION_IDS, parse_natural_inbox_search};
use poolb_core::ipc::AiSummarizeRequest;
use poolb_core::{
    AccountId, AccountStore, AppEvent, Attendee, CalendarEvent, CalendarEventLook, CalendarSource,
    CalendarStore, ContactGroup, ContactStore, Draft, EmailAddress, EventBus, Folder, MailCategory,
    MailSearchQuery, MailStore, MailboxRole, McpCapabilityMatrix, MemoryStore, Message,
    MessageFlagUpdate, MessageId, NoteBookmarkStore, OutboxEntry, OutboxStatus, PoolbError,
    PoolbResult, RsvpStatus, SettingsStore, SnoozedMessage, ThreadListQuery, TimestampMs,
    UndoToastKind, new_id, now_ms,
};

/// MCP `2025-06-18` tool annotations metadata.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct McpToolAnnotations {
    pub read_only_hint: bool,
    pub destructive_hint: bool,
    pub idempotent_hint: bool,
    pub open_world_hint: bool,
}

/// Required permission bucket checked against [`McpCapabilityMatrix`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RequiredCapability {
    ReadMail,
    OrganizeMail,
    DraftMail,
    SendMail,
    ReadCalendar,
    ModifyCalendar,
    ReadContacts,
    ReadAiMemory,
}

impl RequiredCapability {
    #[must_use]
    pub const fn is_allowed(self, matrix: &McpCapabilityMatrix) -> bool {
        match self {
            Self::ReadMail => matrix.read_mail,
            Self::OrganizeMail => matrix.organize_mail,
            Self::DraftMail => matrix.draft_mail,
            Self::SendMail => matrix.send_mail,
            Self::ReadCalendar => matrix.read_calendar,
            Self::ModifyCalendar => matrix.modify_calendar,
            Self::ReadContacts => matrix.read_contacts,
            Self::ReadAiMemory => matrix.read_ai_memory,
        }
    }

    #[must_use]
    pub const fn requires_high_risk_confirmation(self) -> bool {
        matches!(self, Self::SendMail)
    }
}

/// Complete MCP tool definition exposed via `tools/list`.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct McpToolDefinition {
    pub name: &'static str,
    pub description: &'static str,
    pub input_schema: Value,
    pub annotations: McpToolAnnotations,
    #[serde(skip)]
    pub capability: RequiredCapability,
    #[serde(skip)]
    pub is_core_mail_tool: bool,
}

const RO: McpToolAnnotations = McpToolAnnotations {
    read_only_hint: true,
    destructive_hint: false,
    idempotent_hint: false,
    open_world_hint: false,
};
const IDEMP: McpToolAnnotations = McpToolAnnotations {
    read_only_hint: false,
    destructive_hint: false,
    idempotent_hint: true,
    open_world_hint: false,
};
const DESTR_IDEMP: McpToolAnnotations = McpToolAnnotations {
    read_only_hint: false,
    destructive_hint: true,
    idempotent_hint: true,
    open_world_hint: false,
};
const MUT_CREATE: McpToolAnnotations = McpToolAnnotations {
    read_only_hint: false,
    destructive_hint: false,
    idempotent_hint: false,
    open_world_hint: false,
};
const SEND_EXT: McpToolAnnotations = McpToolAnnotations {
    read_only_hint: false,
    destructive_hint: true,
    idempotent_hint: false,
    open_world_hint: true,
};

/// Returns the exact 23 core Mail MCP tools matching `spec-ai.md` Section 7.2.
#[must_use]
pub fn core_mail_tool_definitions() -> Vec<McpToolDefinition> {
    vec![
        // 1-8: Always / Read & UI tools
        McpToolDefinition {
            name: "list_accounts",
            description: "List visible Poolb Mail accounts and unread counts (scoped by hidden accounts).",
            input_schema: json!({ "type": "object", "properties": {} }),
            annotations: RO,
            capability: RequiredCapability::ReadMail,
            is_core_mail_tool: true,
        },
        McpToolDefinition {
            name: "list_emails",
            description: "List emails in a mailbox (inbox, sent, drafts, archive, flagged, snoozed, spam, all). Trash is never exposed.",
            input_schema: json!({
                "type": "object",
                "properties": {
                    "mailbox": { "type": "string", "enum": ["inbox", "sent", "drafts", "archive", "flagged", "snoozed", "spam", "all"] },
                    "unread_only": { "type": "boolean" },
                    "category": { "type": "string" },
                    "account": { "type": "string" },
                    "limit": { "type": "integer", "minimum": 1, "maximum": 50 }
                }
            }),
            annotations: RO,
            capability: RequiredCapability::ReadMail,
            is_core_mail_tool: true,
        },
        McpToolDefinition {
            name: "search_emails",
            description: "Search emails by keywords, sender, subject, or natural-language time phrases.",
            input_schema: json!({
                "type": "object",
                "properties": {
                    "query": { "type": "string" },
                    "limit": { "type": "integer", "minimum": 1, "maximum": 50 }
                },
                "required": ["query"]
            }),
            annotations: RO,
            capability: RequiredCapability::ReadMail,
            is_core_mail_tool: true,
        },
        McpToolDefinition {
            name: "read_email",
            description: "Read full readable text (up to 30,000 chars) and attachment filenames of a single email.",
            input_schema: json!({
                "type": "object",
                "properties": { "id": { "type": "string" } },
                "required": ["id"]
            }),
            annotations: RO,
            capability: RequiredCapability::ReadMail,
            is_core_mail_tool: true,
        },
        McpToolDefinition {
            name: "read_thread",
            description: "Read up to the last 25 visible messages in a thread, oldest first, quote-stripped.",
            input_schema: json!({
                "type": "object",
                "properties": { "id": { "type": "string" } },
                "required": ["id"]
            }),
            annotations: RO,
            capability: RequiredCapability::ReadMail,
            is_core_mail_tool: true,
        },
        McpToolDefinition {
            name: "list_folders",
            description: "List non-Trash folders per visible account.",
            input_schema: json!({
                "type": "object",
                "properties": { "account": { "type": "string" } }
            }),
            annotations: RO,
            capability: RequiredCapability::ReadMail,
            is_core_mail_tool: true,
        },
        McpToolDefinition {
            name: "list_labels",
            description: "List all Poolb Mail labels.",
            input_schema: json!({ "type": "object", "properties": {} }),
            annotations: RO,
            capability: RequiredCapability::ReadMail,
            is_core_mail_tool: true,
        },
        McpToolDefinition {
            name: "show_email",
            description: "Open the specified email in the Poolb Mail desktop window and bring it to front.",
            input_schema: json!({
                "type": "object",
                "properties": { "id": { "type": "string" } },
                "required": ["id"]
            }),
            annotations: IDEMP,
            capability: RequiredCapability::ReadMail,
            is_core_mail_tool: true,
        },
        // 9-18: Organize Mail tools
        McpToolDefinition {
            name: "archive_emails",
            description: "Move up to 200 emails to Archive / All Mail.",
            input_schema: json!({
                "type": "object",
                "properties": { "ids": { "type": "array", "items": { "type": "string" }, "maxItems": 200 } },
                "required": ["ids"]
            }),
            annotations: IDEMP,
            capability: RequiredCapability::OrganizeMail,
            is_core_mail_tool: true,
        },
        McpToolDefinition {
            name: "trash_emails",
            description: "Move up to 200 emails to Trash (never permanently expunges).",
            input_schema: json!({
                "type": "object",
                "properties": { "ids": { "type": "array", "items": { "type": "string" }, "maxItems": 200 } },
                "required": ["ids"]
            }),
            annotations: DESTR_IDEMP,
            capability: RequiredCapability::OrganizeMail,
            is_core_mail_tool: true,
        },
        McpToolDefinition {
            name: "mark_junk",
            description: "Move up to 200 emails to Junk / Spam.",
            input_schema: json!({
                "type": "object",
                "properties": { "ids": { "type": "array", "items": { "type": "string" }, "maxItems": 200 } },
                "required": ["ids"]
            }),
            annotations: DESTR_IDEMP,
            capability: RequiredCapability::OrganizeMail,
            is_core_mail_tool: true,
        },
        McpToolDefinition {
            name: "not_spam",
            description: "Move emails from Junk back to Inbox.",
            input_schema: json!({
                "type": "object",
                "properties": { "ids": { "type": "array", "items": { "type": "string" }, "maxItems": 200 } },
                "required": ["ids"]
            }),
            annotations: IDEMP,
            capability: RequiredCapability::OrganizeMail,
            is_core_mail_tool: true,
        },
        McpToolDefinition {
            name: "move_emails",
            description: "Move up to 200 emails to a named destination folder.",
            input_schema: json!({
                "type": "object",
                "properties": {
                    "ids": { "type": "array", "items": { "type": "string" }, "maxItems": 200 },
                    "folder": { "type": "string" }
                },
                "required": ["ids", "folder"]
            }),
            annotations: IDEMP,
            capability: RequiredCapability::OrganizeMail,
            is_core_mail_tool: true,
        },
        McpToolDefinition {
            name: "mark_emails",
            description: "Mark emails as read, unread, flagged, or unflagged.",
            input_schema: json!({
                "type": "object",
                "properties": {
                    "ids": { "type": "array", "items": { "type": "string" }, "maxItems": 200 },
                    "as": { "type": "string", "enum": ["read", "unread", "flagged", "unflagged", "starred", "unstarred"] }
                },
                "required": ["ids", "as"]
            }),
            annotations: IDEMP,
            capability: RequiredCapability::OrganizeMail,
            is_core_mail_tool: true,
        },
        McpToolDefinition {
            name: "snooze_emails",
            description: "Snooze emails until a future ISO-8601 timestamp or YYYY-MM-DD date.",
            input_schema: json!({
                "type": "object",
                "properties": {
                    "ids": { "type": "array", "items": { "type": "string" }, "maxItems": 200 },
                    "until": { "type": "string" }
                },
                "required": ["ids", "until"]
            }),
            annotations: IDEMP,
            capability: RequiredCapability::OrganizeMail,
            is_core_mail_tool: true,
        },
        McpToolDefinition {
            name: "unsnooze_emails",
            description: "Restore snoozed emails back to Inbox.",
            input_schema: json!({
                "type": "object",
                "properties": { "ids": { "type": "array", "items": { "type": "string" }, "maxItems": 200 } },
                "required": ["ids"]
            }),
            annotations: IDEMP,
            capability: RequiredCapability::OrganizeMail,
            is_core_mail_tool: true,
        },
        McpToolDefinition {
            name: "mark_follow_up_done",
            description: "Clear Waiting for Reply status from specified emails.",
            input_schema: json!({
                "type": "object",
                "properties": { "ids": { "type": "array", "items": { "type": "string" }, "maxItems": 200 } },
                "required": ["ids"]
            }),
            annotations: IDEMP,
            capability: RequiredCapability::OrganizeMail,
            is_core_mail_tool: true,
        },
        McpToolDefinition {
            name: "label_emails",
            description: "Add or remove a Poolb Mail label on up to 200 emails.",
            input_schema: json!({
                "type": "object",
                "properties": {
                    "ids": { "type": "array", "items": { "type": "string" }, "maxItems": 200 },
                    "label": { "type": "string" },
                    "remove": { "type": "boolean" }
                },
                "required": ["ids", "label"]
            }),
            annotations: IDEMP,
            capability: RequiredCapability::OrganizeMail,
            is_core_mail_tool: true,
        },
        // 19-21: Draft tools
        McpToolDefinition {
            name: "draft_email",
            description: "Create a new email or reply draft without sending.",
            input_schema: json!({
                "type": "object",
                "properties": {
                    "body": { "type": "string" },
                    "to": { "type": "string" },
                    "cc": { "type": "string" },
                    "subject": { "type": "string" },
                    "from": { "type": "string" },
                    "reply_to_id": { "type": "string" },
                    "reply_all": { "type": "boolean" }
                },
                "required": ["body"]
            }),
            annotations: MUT_CREATE,
            capability: RequiredCapability::DraftMail,
            is_core_mail_tool: true,
        },
        McpToolDefinition {
            name: "update_draft",
            description: "Update an existing saved draft in-place.",
            input_schema: json!({
                "type": "object",
                "properties": {
                    "draft_id": { "type": "string" },
                    "body": { "type": "string" },
                    "subject": { "type": "string" },
                    "to": { "type": "string" },
                    "cc": { "type": "string" }
                },
                "required": ["draft_id"]
            }),
            annotations: IDEMP,
            capability: RequiredCapability::DraftMail,
            is_core_mail_tool: true,
        },
        McpToolDefinition {
            name: "list_drafts",
            description: "List saved email drafts.",
            input_schema: json!({
                "type": "object",
                "properties": { "limit": { "type": "integer", "minimum": 1, "maximum": 50 } }
            }),
            annotations: RO,
            capability: RequiredCapability::DraftMail,
            is_core_mail_tool: true,
        },
        // 22-23: High-risk Sending tools (default DENIED + interactive confirmation!)
        McpToolDefinition {
            name: "send_email",
            description: "Send or schedule an email (default DENIED; requires explicit enablement and confirmation).",
            input_schema: json!({
                "type": "object",
                "properties": {
                    "to": { "type": "string" },
                    "body": { "type": "string" },
                    "cc": { "type": "string" },
                    "bcc": { "type": "string" },
                    "subject": { "type": "string" },
                    "from": { "type": "string" },
                    "send_at": { "type": "string" }
                },
                "required": ["to", "body"]
            }),
            annotations: SEND_EXT,
            capability: RequiredCapability::SendMail,
            is_core_mail_tool: true,
        },
        McpToolDefinition {
            name: "reply_to_email",
            description: "Send a threaded reply to an existing email (default DENIED; requires confirmation).",
            input_schema: json!({
                "type": "object",
                "properties": {
                    "id": { "type": "string" },
                    "body": { "type": "string" },
                    "reply_all": { "type": "boolean" },
                    "cc": { "type": "string" },
                    "send_at": { "type": "string" }
                },
                "required": ["id", "body"]
            }),
            annotations: SEND_EXT,
            capability: RequiredCapability::SendMail,
            is_core_mail_tool: true,
        },
    ]
}

/// Returns the extended Poolb workspace MCP tools (Calendar, Contacts, Notes, Bookmarks, Triage/Summarize, AI Memory).
#[must_use]
pub fn extended_workspace_tool_definitions() -> Vec<McpToolDefinition> {
    vec![
        McpToolDefinition {
            name: "list_calendar_events",
            description: "List calendar events within a date range (default today to +14 days).",
            input_schema: json!({
                "type": "object",
                "properties": {
                    "from": { "type": "string" },
                    "to": { "type": "string" },
                    "limit": { "type": "integer", "minimum": 1, "maximum": 100 }
                }
            }),
            annotations: RO,
            capability: RequiredCapability::ReadCalendar,
            is_core_mail_tool: false,
        },
        McpToolDefinition {
            name: "create_calendar_event",
            description: "Create a new calendar event.",
            input_schema: json!({
                "type": "object",
                "properties": {
                    "title": { "type": "string" },
                    "start": { "type": "string" },
                    "end": { "type": "string" },
                    "duration_minutes": { "type": "integer" },
                    "all_day": { "type": "boolean" },
                    "location": { "type": "string" },
                    "notes": { "type": "string" },
                    "invitees": { "type": "string" }
                },
                "required": ["title", "start"]
            }),
            annotations: MUT_CREATE,
            capability: RequiredCapability::ModifyCalendar,
            is_core_mail_tool: false,
        },
        McpToolDefinition {
            name: "update_calendar_event",
            description: "Update an existing calendar event.",
            input_schema: json!({
                "type": "object",
                "properties": {
                    "event_id": { "type": "string" },
                    "title": { "type": "string" },
                    "start": { "type": "string" },
                    "end": { "type": "string" },
                    "location": { "type": "string" },
                    "notes": { "type": "string" }
                },
                "required": ["event_id"]
            }),
            annotations: IDEMP,
            capability: RequiredCapability::ModifyCalendar,
            is_core_mail_tool: false,
        },
        McpToolDefinition {
            name: "delete_calendar_event",
            description: "Delete a calendar event by event_id.",
            input_schema: json!({
                "type": "object",
                "properties": { "event_id": { "type": "string" } },
                "required": ["event_id"]
            }),
            annotations: DESTR_IDEMP,
            capability: RequiredCapability::ModifyCalendar,
            is_core_mail_tool: false,
        },
        McpToolDefinition {
            name: "search_contacts",
            description: "Search Poolb Mail contacts by name, email, or company.",
            input_schema: json!({
                "type": "object",
                "properties": {
                    "query": { "type": "string" },
                    "limit": { "type": "integer", "minimum": 1, "maximum": 50 }
                }
            }),
            annotations: RO,
            capability: RequiredCapability::ReadContacts,
            is_core_mail_tool: false,
        },
        McpToolDefinition {
            name: "search_notes",
            description: "Search local Poolb Mail scratchpad and email-linked notes.",
            input_schema: json!({
                "type": "object",
                "properties": { "query": { "type": "string" } }
            }),
            annotations: RO,
            capability: RequiredCapability::ReadMail,
            is_core_mail_tool: false,
        },
        McpToolDefinition {
            name: "search_bookmarks",
            description: "Search saved Poolb Mail bookmarks and read-later items.",
            input_schema: json!({
                "type": "object",
                "properties": {
                    "query": { "type": "string" },
                    "folder": { "type": "string" }
                }
            }),
            annotations: RO,
            capability: RequiredCapability::ReadMail,
            is_core_mail_tool: false,
        },
        McpToolDefinition {
            name: "triage_email",
            description: "Classify an email locally into its MailCategory and TriageGroup.",
            input_schema: json!({
                "type": "object",
                "properties": { "id": { "type": "string" } },
                "required": ["id"]
            }),
            annotations: RO,
            capability: RequiredCapability::ReadMail,
            is_core_mail_tool: false,
        },
        McpToolDefinition {
            name: "summarize_email",
            description: "Return cached or AI-generated summary for an email (OTP & Trash excluded).",
            input_schema: json!({
                "type": "object",
                "properties": { "id": { "type": "string" } },
                "required": ["id"]
            }),
            annotations: RO,
            capability: RequiredCapability::ReadMail,
            is_core_mail_tool: false,
        },
        McpToolDefinition {
            name: "search_ai_memory",
            description: "Query on-device learned reply memory and writing style profile.",
            input_schema: json!({
                "type": "object",
                "properties": {
                    "query": { "type": "string" },
                    "recipient": { "type": "string" }
                },
                "required": ["query"]
            }),
            annotations: RO,
            capability: RequiredCapability::ReadAiMemory,
            is_core_mail_tool: false,
        },
    ]
}

/// Returns all registered MCP tools (23 core Mail tools + 10 extended workspace tools).
#[must_use]
pub fn all_tool_definitions() -> Vec<McpToolDefinition> {
    let mut tools = core_mail_tool_definitions();
    tools.extend(extended_workspace_tool_definitions());
    tools
}

/// Looks up a tool definition by exact name.
#[must_use]
pub fn find_tool_definition(name: &str) -> Option<McpToolDefinition> {
    all_tool_definitions().into_iter().find(|t| t.name == name)
}

/// Backend stores used to execute MCP tools.
pub struct McpToolExecutor {
    pub mail_store: Arc<dyn MailStore>,
    pub account_store: Arc<dyn AccountStore>,
    pub calendar_store: Arc<dyn CalendarStore>,
    pub contact_store: Arc<dyn ContactStore>,
    pub note_bookmark_store: Arc<dyn NoteBookmarkStore>,
    pub memory_store: Arc<dyn MemoryStore>,
    pub settings_store: Arc<dyn SettingsStore>,
    pub event_bus: Arc<dyn EventBus>,
    pub ai_engine: Option<Arc<AiEngine>>,
}

impl McpToolExecutor {
    /// Executes a validated, capability-authorized MCP tool.
    pub async fn execute(
        &self,
        tool_name: &str,
        args: &Value,
        hidden_account_ids: &[AccountId],
    ) -> PoolbResult<Value> {
        let visible_accounts = self.visible_account_ids(hidden_account_ids).await?;
        let visible_slice = visible_accounts.as_slice();

        match tool_name {
            "list_accounts" => self.list_accounts(hidden_account_ids).await,
            "list_emails" => self.list_emails(args, visible_slice).await,
            "search_emails" => self.search_emails(args, visible_slice).await,
            "read_email" => self.read_email(args, visible_slice).await,
            "read_thread" => self.read_thread(args, visible_slice).await,
            "list_folders" => self.list_folders(args, visible_slice).await,
            "list_labels" => self.list_labels().await,
            "show_email" => self.show_email(args, visible_slice).await,
            "archive_emails" => self.bulk_move_role(args, visible_slice, MailboxRole::Archive, UndoToastKind::Archive).await,
            "trash_emails" => self.bulk_move_role(args, visible_slice, MailboxRole::Trash, UndoToastKind::Delete).await,
            "mark_junk" => self.bulk_move_role(args, visible_slice, MailboxRole::Junk, UndoToastKind::Move).await,
            "not_spam" => self.bulk_move_role(args, visible_slice, MailboxRole::Inbox, UndoToastKind::Move).await,
            "move_emails" => self.move_emails(args, visible_slice).await,
            "mark_emails" => self.mark_emails(args, visible_slice).await,
            "snooze_emails" => self.snooze_emails(args, visible_slice).await,
            "unsnooze_emails" => self.unsnooze_emails(args, visible_slice).await,
            "mark_follow_up_done" => self.mark_follow_up_done(args, visible_slice).await,
            "label_emails" => self.label_emails(args, visible_slice).await,
            "draft_email" => self.draft_email(args, visible_slice).await,
            "update_draft" => self.update_draft(args, visible_slice).await,
            "list_drafts" => self.list_drafts(args, visible_slice).await,
            "send_email" => self.send_email(args, visible_slice).await,
            "reply_to_email" => self.reply_to_email(args, visible_slice).await,
            "list_calendar_events" => self.list_calendar_events(args, visible_slice).await,
            "create_calendar_event" => self.create_calendar_event(args, visible_slice).await,
            "update_calendar_event" => self.update_calendar_event(args, visible_slice).await,
            "delete_calendar_event" => self.delete_calendar_event(args, visible_slice).await,
            "search_contacts" => self.search_contacts(args).await,
            "search_notes" => self.search_notes(args).await,
            "search_bookmarks" => self.search_bookmarks(args).await,
            "triage_email" => self.triage_email(args, visible_slice).await,
            "summarize_email" => self.summarize_email(args, visible_slice).await,
            "search_ai_memory" => self.search_ai_memory(args).await,
            other => Err(PoolbError::NotFound(format!("Unknown MCP tool '{other}'"))),
        }
    }

    async fn visible_account_ids(
        &self,
        hidden: &[AccountId],
    ) -> PoolbResult<Vec<AccountId>> {
        let accounts = self.account_store.list_accounts().await?;
        Ok(accounts
            .into_iter()
            .filter(|a| !hidden.contains(&a.id))
            .map(|a| a.id)
            .collect())
    }

    async fn list_accounts(&self, hidden: &[AccountId]) -> PoolbResult<Value> {
        let accounts = self.account_store.list_accounts().await?;
        let items: Vec<Value> = accounts
            .into_iter()
            .filter(|a| !hidden.contains(&a.id))
            .map(|a| {
                json!({
                    "id": a.id,
                    "email": a.email,
                    "name": a.display_name,
                    "account_name": a.account_name,
                    "provider": a.provider,
                    "unread_in_inbox": a.unread_count,
                })
            })
            .collect();
        Ok(json!({ "accounts": items }))
    }

    async fn list_emails(&self, args: &Value, visible_accounts: &[AccountId]) -> PoolbResult<Value> {
        let mailbox = args
            .get("mailbox")
            .and_then(Value::as_str)
            .unwrap_or("inbox");
        if is_trash_mailbox_name(mailbox) {
            return Err(PoolbError::PermissionDenied(
                TRASH_FORBIDDEN_ERROR.to_string(),
            ));
        }

        let role = match mailbox.to_ascii_lowercase().as_str() {
            "inbox" => Some(MailboxRole::Inbox),
            "sent" => Some(MailboxRole::Sent),
            "drafts" => Some(MailboxRole::Drafts),
            "archive" => Some(MailboxRole::Archive),
            "flagged" => Some(MailboxRole::Flagged),
            "snoozed" => Some(MailboxRole::Snoozed),
            "spam" | "junk" => Some(MailboxRole::Junk),
            "all" => Some(MailboxRole::All),
            other => {
                return Err(PoolbError::InvalidInput(format!(
                    "Invalid mailbox '{other}' (expected inbox, sent, drafts, archive, flagged, snoozed, spam, or all)"
                )));
            }
        };
        let category_filter = args
            .get("category")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(parse_category_param)
            .transpose()?;
        let limit = args
            .get("limit")
            .and_then(Value::as_u64)
            .unwrap_or(20)
            .clamp(1, 50) as u32;
        let unread_only = args
            .get("unread_only")
            .and_then(Value::as_bool)
            .unwrap_or(false);

        let account_ids = self
            .filter_account_param(args.get("account").and_then(Value::as_str), visible_accounts)
            .await?;

        let query = ThreadListQuery {
            account_ids: Some(account_ids),
            mailbox_role: role,
            category: category_filter,
            unread_only,
            starred_only: mailbox.eq_ignore_ascii_case("flagged"),
            limit: limit.saturating_mul(2).min(100),
            ..ThreadListQuery::default()
        };

        let role_map = self.folder_role_map().await?;
        let page = self.mail_store.list_threads(&query).await?;
        let mut emails = Vec::new();
        for t in page.items {
            if emails.len() >= limit as usize {
                break;
            }
            if role_map.get(&t.folder_id).copied() == Some(MailboxRole::Trash) {
                continue;
            }
            if is_sign_in_or_otp_email(&t.subject, &t.snippet) {
                continue;
            }
            emails.push(json!({
                "id": t.id,
                "account": t.account_id,
                "mailbox": mailbox,
                "from": t.last_sender.display(),
                "subject": t.subject,
                "date": format_iso(t.last_message_at),
                "unread": !t.is_read,
                "flagged": t.is_starred,
                "has_attachments": t.has_attachments,
                "category": t.category,
                "labels": t.label_keys,
                "preview": truncate_chars(&t.snippet, 240),
            }));
        }

        Ok(wrap_untrusted_payload(json!({
            "count": emails.len(),
            "emails": emails,
        })))
    }

    async fn search_emails(
        &self,
        args: &Value,
        visible_accounts: &[AccountId],
    ) -> PoolbResult<Value> {
        let raw_query = args
            .get("query")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|q| !q.is_empty())
            .ok_or_else(|| PoolbError::InvalidInput("search_emails requires `query`".to_string()))?;
        let limit = args
            .get("limit")
            .and_then(Value::as_u64)
            .unwrap_or(20)
            .clamp(1, 50) as u32;

        let parsed = parse_natural_inbox_search(raw_query, now_ms());
        let search = MailSearchQuery {
            raw_query: parsed.cleaned_terms,
            account_ids: Some(visible_accounts.to_vec()),
            include_trash: false,
            include_junk: false,
            unread_only: parsed.unread_only,
            after_ts: parsed.after_ts,
            limit: limit.saturating_mul(2).min(100),
            ..MailSearchQuery::default()
        };
        let page = self.mail_store.search_messages(&search).await?;
        let mut emails = Vec::new();
        for t in page.items {
            if emails.len() >= limit as usize {
                break;
            }
            if t.is_draft || is_sign_in_or_otp_email(&t.subject, &t.snippet) {
                continue;
            }
            emails.push(json!({
                "id": t.id,
                "account": t.account_id,
                "from": t.last_sender.display(),
                "subject": t.subject,
                "date": format_iso(t.last_message_at),
                "unread": !t.is_read,
                "flagged": t.is_starred,
                "preview": truncate_chars(&t.snippet, 240),
            }));
        }
        Ok(wrap_untrusted_payload(json!({
            "query": raw_query,
            "count": emails.len(),
            "emails": emails,
        })))
    }

    async fn read_email(&self, args: &Value, visible_accounts: &[AccountId]) -> PoolbResult<Value> {
        let id = require_str(args, "id")?;
        let msg = self.resolve_visible_message(id, visible_accounts).await?;
        let body = extract_readable_body(&msg, 30_000);
        let attachments: Vec<&str> = msg
            .attachments
            .iter()
            .filter(|a| !a.is_inline)
            .map(|a| a.filename.as_str())
            .collect();
        Ok(wrap_untrusted_payload(json!({
            "id": msg.id,
            "thread_id": msg.thread_id,
            "account_id": msg.account_id,
            "from": msg.from.display(),
            "to": msg.to.iter().map(EmailAddress::display).collect::<Vec<_>>(),
            "cc": msg.cc.iter().map(EmailAddress::display).collect::<Vec<_>>(),
            "subject": msg.subject,
            "date": format_iso(msg.date),
            "labels": msg.label_keys,
            "attachments": attachments,
            "body": body,
        })))
    }

    async fn read_thread(
        &self,
        args: &Value,
        visible_accounts: &[AccountId],
    ) -> PoolbResult<Value> {
        let id = require_str(args, "id")?;
        let thread_id = if let Some(m) = self.mail_store.get_message(&id.to_string()).await? {
            m.thread_id
        } else {
            id.to_string()
        };
        let role_map = self.folder_role_map().await?;
        let mut msgs = self.mail_store.get_thread_messages(&thread_id).await?;
        msgs.sort_by_key(|m| m.date);

        let mut visible: Vec<Message> = msgs
            .into_iter()
            .filter(|m| {
                is_message_visible_to_ai(
                    m,
                    role_map.get(&m.folder_id).copied(),
                    Some(visible_accounts),
                )
            })
            .collect();
        if visible.is_empty() {
            return Err(PoolbError::NotFound(format!(
                "no visible messages in thread {id}"
            )));
        }
        if visible.len() > 25 {
            visible.drain(..visible.len() - 25);
        }
        let items: Vec<Value> = visible
            .into_iter()
            .map(|m| {
                let raw = extract_readable_body(&m, 16_000);
                let own = strip_quoted_reply(&raw);
                json!({
                    "id": m.id,
                    "from": m.from.display(),
                    "subject": m.subject,
                    "date": format_iso(m.date),
                    "body": truncate_chars(if own.is_empty() { &raw } else { &own }, 8000),
                })
            })
            .collect();
        Ok(wrap_untrusted_payload(json!({
            "thread_id": thread_id,
            "count": items.len(),
            "messages": items,
        })))
    }

    async fn list_folders(
        &self,
        args: &Value,
        visible_accounts: &[AccountId],
    ) -> PoolbResult<Value> {
        let filter = self
            .filter_account_param(args.get("account").and_then(Value::as_str), visible_accounts)
            .await?;
        let folders = self.mail_store.list_folders(None).await?;
        let items: Vec<Value> = folders
            .into_iter()
            .filter(|f| filter.contains(&f.account_id) && !is_trash_folder(f.role, &f.name, &f.path))
            .map(|f| {
                json!({
                    "id": f.id,
                    "account_id": f.account_id,
                    "name": f.name,
                    "path": f.path,
                    "kind": f.role,
                    "unread_count": f.unread_count,
                })
            })
            .collect();
        Ok(json!({ "folders": items }))
    }

    async fn list_labels(&self) -> PoolbResult<Value> {
        let labels = self.mail_store.list_labels().await?;
        let items: Vec<Value> = labels
            .into_iter()
            .map(|l| json!({ "key": l.key, "name": l.name }))
            .collect();
        Ok(json!({ "labels": items }))
    }

    async fn show_email(&self, args: &Value, visible_accounts: &[AccountId]) -> PoolbResult<Value> {
        let id = require_str(args, "id")?;
        let msg = self.resolve_visible_message(id, visible_accounts).await?;
        self.event_bus.emit(AppEvent::OpenEmailRequested {
            account_id: msg.account_id.clone(),
            message_id: msg.id.clone(),
            thread_id: msg.thread_id.clone(),
        });
        Ok(json!({ "shown": true, "id": msg.id, "thread_id": msg.thread_id, "subject": msg.subject }))
    }

    async fn bulk_move_role(
        &self,
        args: &Value,
        visible_accounts: &[AccountId],
        role: MailboxRole,
        toast_kind: UndoToastKind,
    ) -> PoolbResult<Value> {
        let msgs = self.resolve_batch_messages(args, visible_accounts).await?;
        let folders = self.mail_store.list_folders(None).await?;
        let count = msgs.len();
        self.move_msgs_to_role(&msgs, &folders, role).await?;
        self.emit_threads_refresh(&msgs);
        self.event_bus.emit(AppEvent::UndoToast {
            id: new_id(),
            label: format!("Updated {count} email(s)"),
            kind: toast_kind,
            expires_at: now_ms() + 5000,
        });
        Ok(json!({ "affected": count }))
    }

    async fn move_emails(
        &self,
        args: &Value,
        visible_accounts: &[AccountId],
    ) -> PoolbResult<Value> {
        let folder_name = require_str(args, "folder")?;
        let msgs = self.resolve_batch_messages(args, visible_accounts).await?;
        let folders = self.mail_store.list_folders(None).await?;

        let mut by_acc: HashMap<AccountId, Vec<MessageId>> = HashMap::new();
        for m in msgs {
            by_acc.entry(m.account_id).or_default().push(m.id);
        }

        let mut resolved_targets: Vec<(Vec<MessageId>, Folder)> = Vec::with_capacity(by_acc.len());
        for (aid, ids) in by_acc {
            let target = folders
                .iter()
                .find(|f| {
                    f.account_id == aid
                        && (f.id == folder_name
                            || f.name.eq_ignore_ascii_case(folder_name)
                            || f.path.eq_ignore_ascii_case(folder_name))
                })
                .ok_or_else(|| {
                    PoolbError::NotFound(format!(
                        "folder '{folder_name}' not found in account '{aid}'"
                    ))
                })?;
            if is_trash_folder(target.role, &target.name, &target.path) {
                return Err(PoolbError::PermissionDenied(
                    "Use trash_emails instead of move_emails to move messages to Trash.".to_string(),
                ));
            }
            resolved_targets.push((ids, target.clone()));
        }

        let mut count = 0usize;
        let mut last_name = folder_name.to_string();
        for (ids, target) in resolved_targets {
            count += ids.len();
            last_name = target.name;
            let acc_id = target.account_id.clone();
            let target_id = target.id.clone();
            self.mail_store.move_messages_local(&ids, &target_id).await?;
            self.event_bus.emit(AppEvent::ThreadsDelta {
                account_id: acc_id,
                folder_id: target_id,
                upserted_ids: Vec::new(),
                removed_ids: Vec::new(),
                unread_count: 0,
            });
        }
        Ok(json!({ "affected": count, "folder": last_name }))
    }

    async fn mark_emails(
        &self,
        args: &Value,
        visible_accounts: &[AccountId],
    ) -> PoolbResult<Value> {
        let mode = require_str(args, "as")?.to_ascii_lowercase();
        let msgs = self.resolve_batch_messages(args, visible_accounts).await?;
        let ids: Vec<MessageId> = msgs.iter().map(|m| m.id.clone()).collect();
        let count = ids.len();
        let update = match mode.as_str() {
            "read" => MessageFlagUpdate {
                message_ids: ids,
                is_read: Some(true),
                ..MessageFlagUpdate::default()
            },
            "unread" => MessageFlagUpdate {
                message_ids: ids,
                is_read: Some(false),
                ..MessageFlagUpdate::default()
            },
            "flagged" | "starred" => MessageFlagUpdate {
                message_ids: ids,
                is_starred: Some(true),
                ..MessageFlagUpdate::default()
            },
            "unflagged" | "unstarred" => MessageFlagUpdate {
                message_ids: ids,
                is_starred: Some(false),
                ..MessageFlagUpdate::default()
            },
            _ => {
                return Err(PoolbError::InvalidInput(format!(
                    "Invalid `as` value '{mode}' (expected read|unread|flagged|unflagged)"
                )));
            }
        };
        self.mail_store.update_message_flags(&update).await?;
        self.emit_threads_refresh(&msgs);
        Ok(json!({ "affected": count, "marked": mode }))
    }

    async fn snooze_emails(
        &self,
        args: &Value,
        visible_accounts: &[AccountId],
    ) -> PoolbResult<Value> {
        let until_raw = require_str(args, "until")?;
        let until = parse_iso_ms(until_raw)
            .ok_or_else(|| PoolbError::InvalidInput(format!("invalid `until` date: {until_raw}")))?;
        let msgs = self.resolve_batch_messages(args, visible_accounts).await?;
        let count = msgs.len();
        for m in &msgs {
            let item = SnoozedMessage {
                id: new_id(),
                account_id: m.account_id.clone(),
                message_id: m.id.clone(),
                rfc_message_id: m.rfc_message_id.clone().unwrap_or_else(|| m.id.clone()),
                until,
                snooze_folder: "Snoozed".to_string(),
                return_folder: m.folder_id.clone(),
            };
            self.mail_store.upsert_snoozed(&item).await?;
        }
        self.emit_threads_refresh(&msgs);
        Ok(json!({ "affected": count, "until": format_iso(until) }))
    }

    async fn unsnooze_emails(
        &self,
        args: &Value,
        visible_accounts: &[AccountId],
    ) -> PoolbResult<Value> {
        let msgs = self.resolve_batch_messages(args, visible_accounts).await?;
        let target_ids: HashSet<String> = msgs.iter().map(|m| m.id.clone()).collect();
        let all = self.mail_store.list_snoozed().await?;
        let mut removed = 0usize;
        for s in all {
            if target_ids.contains(&s.message_id) {
                self.mail_store.delete_snoozed(&s.id).await?;
                removed += 1;
            }
        }
        if removed > 0 {
            self.emit_threads_refresh(&msgs);
        }
        Ok(json!({ "affected": removed }))
    }

    async fn mark_follow_up_done(
        &self,
        args: &Value,
        visible_accounts: &[AccountId],
    ) -> PoolbResult<Value> {
        let msgs = self.resolve_batch_messages(args, visible_accounts).await?;
        let ids: Vec<MessageId> = msgs.iter().map(|m| m.id.clone()).collect();
        let count = ids.len();
        self.mail_store
            .set_message_labels(&ids, &[], &["followup".to_string()])
            .await?;
        self.emit_threads_refresh(&msgs);
        Ok(json!({ "affected": count }))
    }

    async fn label_emails(
        &self,
        args: &Value,
        visible_accounts: &[AccountId],
    ) -> PoolbResult<Value> {
        let label = require_str(args, "label")?.to_string();
        let remove = args.get("remove").and_then(Value::as_bool).unwrap_or(false);
        let msgs = self.resolve_batch_messages(args, visible_accounts).await?;
        let ids: Vec<MessageId> = msgs.iter().map(|m| m.id.clone()).collect();
        let count = ids.len();
        if remove {
            self.mail_store.set_message_labels(&ids, &[], &[label]).await?;
        } else {
            self.mail_store.set_message_labels(&ids, &[label], &[]).await?;
        }
        self.emit_threads_refresh(&msgs);
        Ok(json!({ "affected": count, "removed": remove }))
    }

    async fn draft_email(
        &self,
        args: &Value,
        visible_accounts: &[AccountId],
    ) -> PoolbResult<Value> {
        let body = require_str(args, "body")?.to_string();
        let reply_to_id = args
            .get("reply_to_id")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty());
        let reply_all = args
            .get("reply_all")
            .and_then(Value::as_bool)
            .unwrap_or(false);

        let mut to = parse_addrs(args.get("to"));
        let mut cc = parse_addrs(args.get("cc"));
        let mut subject = args
            .get("subject")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string();
        let mut in_reply_to = None;
        let mut references = Vec::new();
        let mut resolved_reply_id = None;

        let account_id = if let Some(rid) = reply_to_id {
            let orig = self.resolve_visible_message(rid, visible_accounts).await?;
            if to.is_empty() {
                to.push(orig.from.clone());
            }
            if reply_all {
                for addr in orig.cc {
                    if !cc.iter().any(|c| c.email.eq_ignore_ascii_case(&addr.email)) {
                        cc.push(addr);
                    }
                }
            }
            if subject.trim().is_empty() {
                subject = if orig.subject.to_ascii_lowercase().starts_with("re:") {
                    orig.subject.clone()
                } else {
                    format!("Re: {}", orig.subject)
                };
            }
            in_reply_to = orig.rfc_message_id.clone();
            references = orig.references;
            if let Some(rfc) = orig.rfc_message_id
                && !references.contains(&rfc)
            {
                references.push(rfc);
            }
            resolved_reply_id = Some(orig.id);
            orig.account_id
        } else {
            self.pick_account_id(args.get("from").and_then(Value::as_str), visible_accounts)
                .await?
        };

        let now = now_ms();
        let draft = Draft {
            id: new_id(),
            account_id,
            alias_id: None,
            from: None,
            to,
            cc,
            bcc: Vec::new(),
            subject,
            html_body: escape_html_for_mail(&body),
            plain_body: body,
            quote_html: None,
            quote_text: None,
            in_reply_to,
            references,
            reply_to_message_id: resolved_reply_id,
            reply_mode: None,
            attachments: Vec::new(),
            signature_id: None,
            remote_uid: None,
            created_at: now,
            updated_at: now,
        };
        let draft_id = draft.id.clone();
        self.mail_store.upsert_draft(&draft).await?;
        Ok(json!({ "draft_id": draft_id, "status": "created" }))
    }

    async fn update_draft(
        &self,
        args: &Value,
        visible_accounts: &[AccountId],
    ) -> PoolbResult<Value> {
        let draft_id = require_str(args, "draft_id")?.to_string();
        let mut draft = self
            .mail_store
            .get_draft(&draft_id)
            .await?
            .ok_or_else(|| PoolbError::NotFound(format!("draft {draft_id}")))?;
        if !visible_accounts.contains(&draft.account_id) {
            return Err(PoolbError::PermissionDenied(
                "Draft belongs to a hidden account.".to_string(),
            ));
        }
        if let Some(body) = args.get("body").and_then(Value::as_str) {
            draft.plain_body = body.to_string();
            draft.html_body = escape_html_for_mail(body);
        }
        if let Some(subj) = args.get("subject").and_then(Value::as_str) {
            draft.subject = subj.to_string();
        }
        if args.get("to").is_some() {
            draft.to = parse_addrs(args.get("to"));
        }
        if args.get("cc").is_some() {
            draft.cc = parse_addrs(args.get("cc"));
        }
        draft.updated_at = now_ms();
        self.mail_store.upsert_draft(&draft).await?;
        Ok(json!({ "draft_id": draft_id, "status": "updated" }))
    }

    async fn list_drafts(
        &self,
        args: &Value,
        visible_accounts: &[AccountId],
    ) -> PoolbResult<Value> {
        let limit = args
            .get("limit")
            .and_then(Value::as_u64)
            .unwrap_or(20)
            .clamp(1, 50) as usize;
        let drafts = self.mail_store.list_drafts(None).await?;
        let items: Vec<Value> = drafts
            .into_iter()
            .filter(|d| visible_accounts.contains(&d.account_id))
            .take(limit)
            .map(|d| {
                json!({
                    "draft_id": d.id,
                    "account_id": d.account_id,
                    "to": d.to.iter().map(EmailAddress::display).collect::<Vec<_>>(),
                    "subject": d.subject,
                    "preview": truncate_chars(&d.plain_body, 200),
                    "updated_at": format_iso(d.updated_at),
                })
            })
            .collect();
        Ok(json!({ "count": items.len(), "drafts": items }))
    }

    async fn send_email(&self, args: &Value, visible_accounts: &[AccountId]) -> PoolbResult<Value> {
        let to = parse_addrs(args.get("to"));
        if to.is_empty() {
            return Err(PoolbError::InvalidInput(
                "send_email requires at least one valid `to` address".to_string(),
            ));
        }
        let body = require_str(args, "body")?.to_string();
        let subject = args
            .get("subject")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string();
        let send_at = parse_optional_send_at(args.get("send_at"))?;
        let account_id = self
            .pick_account_id(args.get("from").and_then(Value::as_str), visible_accounts)
            .await?;

        let entry = self
            .queue_outbox(
                account_id,
                to,
                parse_addrs(args.get("cc")),
                parse_addrs(args.get("bcc")),
                subject,
                body,
                None,
                Vec::new(),
                None,
                send_at,
            )
            .await?;
        Ok(json!({
            "outbox_id": entry.id,
            "status": if send_at.is_some() { "scheduled" } else { "queued" },
        }))
    }

    async fn reply_to_email(
        &self,
        args: &Value,
        visible_accounts: &[AccountId],
    ) -> PoolbResult<Value> {
        let id = require_str(args, "id")?;
        let orig = self.resolve_visible_message(id, visible_accounts).await?;
        let body = require_str(args, "body")?.to_string();
        let reply_all = args
            .get("reply_all")
            .and_then(Value::as_bool)
            .unwrap_or(false);
        let send_at = parse_optional_send_at(args.get("send_at"))?;

        let to = vec![orig.from.clone()];
        let mut cc = parse_addrs(args.get("cc"));
        if reply_all {
            for addr in &orig.cc {
                if !cc.iter().any(|c| c.email.eq_ignore_ascii_case(&addr.email)) {
                    cc.push(addr.clone());
                }
            }
        }
        let subject = if orig.subject.to_ascii_lowercase().starts_with("re:") {
            orig.subject.clone()
        } else {
            format!("Re: {}", orig.subject)
        };
        let in_reply_to = orig.rfc_message_id.clone();
        let mut references = orig.references.clone();
        if let Some(rfc) = &orig.rfc_message_id
            && !references.contains(rfc)
        {
            references.push(rfc.clone());
        }

        let entry = self
            .queue_outbox(
                orig.account_id,
                to,
                cc,
                Vec::new(),
                subject,
                body,
                in_reply_to,
                references,
                Some(orig.id),
                send_at,
            )
            .await?;
        Ok(json!({
            "outbox_id": entry.id,
            "status": if send_at.is_some() { "scheduled" } else { "queued" },
        }))
    }

    // -----------------------------------------------------------------------
    // Extended Workspace Tools (Calendar, Contacts, Notes, Bookmarks, Triage, Summarize, Memory)
    // -----------------------------------------------------------------------

    async fn list_calendar_events(
        &self,
        args: &Value,
        visible_accounts: &[AccountId],
    ) -> PoolbResult<Value> {
        let now = now_ms();
        let from_ms = args
            .get("from")
            .and_then(Value::as_str)
            .and_then(parse_iso_ms)
            .unwrap_or(now);
        let to_ms = args
            .get("to")
            .and_then(Value::as_str)
            .and_then(parse_iso_ms)
            .unwrap_or(from_ms + 14 * 86_400_000);
        let limit = args
            .get("limit")
            .and_then(Value::as_u64)
            .unwrap_or(50)
            .clamp(1, 100) as usize;
        let events = self.calendar_store.list_events(from_ms, to_ms, None).await?;
        let items: Vec<Value> = events
            .into_iter()
            .filter(|e| {
                e.account_id
                    .as_ref()
                    .is_none_or(|aid| visible_accounts.contains(aid))
            })
            .take(limit)
            .map(|e| {
                json!({
                    "event_id": e.id,
                    "title": e.title,
                    "start": format_iso(e.start_at),
                    "end": format_iso(e.end_at),
                    "all_day": e.all_day,
                    "location": e.location,
                    "meeting_url": e.meeting_url,
                })
            })
            .collect();
        Ok(wrap_untrusted_payload(json!({
            "count": items.len(),
            "events": items,
        })))
    }

    async fn create_calendar_event(
        &self,
        args: &Value,
        visible_accounts: &[AccountId],
    ) -> PoolbResult<Value> {
        let title = require_str(args, "title")?.to_string();
        let start_at = parse_iso_ms(require_str(args, "start")?)
            .ok_or_else(|| PoolbError::InvalidInput("invalid `start` timestamp".to_string()))?;
        let duration_min = args
            .get("duration_minutes")
            .and_then(Value::as_i64)
            .unwrap_or(60)
            .max(5);
        let end_at = args
            .get("end")
            .and_then(Value::as_str)
            .and_then(parse_iso_ms)
            .unwrap_or(start_at + duration_min * 60_000);
        if end_at <= start_at {
            return Err(PoolbError::InvalidInput(
                "Calendar event `end` must be after `start`.".to_string(),
            ));
        }
        let calendars = self.calendar_store.list_calendars().await?;
        let calendar_id = calendars
            .iter()
            .find(|c| c.is_primary)
            .or_else(|| calendars.first())
            .map(|c| c.id.clone())
            .unwrap_or_else(|| "local".to_string());
        let attendees: Vec<Attendee> = parse_addrs(args.get("invitees"))
            .into_iter()
            .map(|a| Attendee {
                email: a.email,
                name: a.name,
                status: RsvpStatus::NeedsAction,
                is_organizer: false,
                is_optional: false,
                is_self: false,
            })
            .collect();
        let now = now_ms();
        let event = CalendarEvent {
            id: new_id(),
            calendar_id,
            account_id: visible_accounts.first().cloned(),
            source: CalendarSource::Local,
            remote_id: None,
            remote_etag: None,
            ical_uid: Some(format!("{}@poolb.local", new_id())),
            title,
            description: args
                .get("notes")
                .and_then(Value::as_str)
                .map(ToString::to_string),
            location: args
                .get("location")
                .and_then(Value::as_str)
                .map(ToString::to_string),
            meeting_url: None,
            start_at,
            end_at,
            all_day: args.get("all_day").and_then(Value::as_bool).unwrap_or(false),
            time_zone: None,
            recurrence: None,
            recurrence_master_id: None,
            attendees,
            organizer: None,
            my_rsvp: Some(RsvpStatus::Accepted),
            look: CalendarEventLook::Standard,
            is_cancelled: false,
            reminder_minutes: Some(15),
            linked_message_id: None,
            color_override: None,
            can_edit: true,
            created_at: now,
            updated_at: now,
        };
        let event_id = event.id.clone();
        self.calendar_store.upsert_event(&event).await?;
        Ok(json!({ "event_id": event_id, "status": "created" }))
    }

    async fn update_calendar_event(
        &self,
        args: &Value,
        visible_accounts: &[AccountId],
    ) -> PoolbResult<Value> {
        let event_id = require_str(args, "event_id")?.to_string();
        let mut ev = self
            .calendar_store
            .get_event(&event_id)
            .await?
            .ok_or_else(|| PoolbError::NotFound(format!("event {event_id}")))?;
        if let Some(ref aid) = ev.account_id
            && !visible_accounts.contains(aid)
        {
            return Err(PoolbError::PermissionDenied(
                "Calendar event belongs to a hidden account.".to_string(),
            ));
        }
        if let Some(t) = args.get("title").and_then(Value::as_str) {
            ev.title = t.to_string();
        }
        if let Some(s) = args.get("start").and_then(Value::as_str).and_then(parse_iso_ms) {
            ev.start_at = s;
        }
        if let Some(e) = args.get("end").and_then(Value::as_str).and_then(parse_iso_ms) {
            ev.end_at = e;
        }
        if let Some(loc) = args.get("location").and_then(Value::as_str) {
            ev.location = Some(loc.to_string());
        }
        if let Some(notes) = args.get("notes").and_then(Value::as_str) {
            ev.description = Some(notes.to_string());
        }
        if ev.end_at <= ev.start_at {
            return Err(PoolbError::InvalidInput(
                "Calendar event `end` must be after `start`.".to_string(),
            ));
        }
        ev.updated_at = now_ms();
        self.calendar_store.upsert_event(&ev).await?;
        Ok(json!({ "event_id": event_id, "status": "updated" }))
    }

    async fn delete_calendar_event(
        &self,
        args: &Value,
        visible_accounts: &[AccountId],
    ) -> PoolbResult<Value> {
        let event_id = require_str(args, "event_id")?.to_string();
        if let Some(ev) = self.calendar_store.get_event(&event_id).await?
            && let Some(ref aid) = ev.account_id
            && !visible_accounts.contains(aid)
        {
            return Err(PoolbError::PermissionDenied(
                "Calendar event belongs to a hidden account.".to_string(),
            ));
        }
        self.calendar_store.delete_event(&event_id).await?;
        Ok(json!({ "event_id": event_id, "status": "deleted" }))
    }

    async fn search_contacts(&self, args: &Value) -> PoolbResult<Value> {
        let query = args.get("query").and_then(Value::as_str);
        let limit = args
            .get("limit")
            .and_then(Value::as_u64)
            .unwrap_or(20)
            .clamp(1, 50) as u32;
        let contacts = self
            .contact_store
            .list_contacts(ContactGroup::All, query, limit)
            .await?;
        let items: Vec<Value> = contacts
            .into_iter()
            .filter(|c| !c.is_hidden)
            .map(|c| {
                json!({
                    "id": c.id,
                    "display_name": c.display_name,
                    "primary_email": c.primary_email,
                    "company": c.company,
                    "job_title": c.job_title,
                    "is_vip": c.is_vip,
                })
            })
            .collect();
        Ok(json!({ "count": items.len(), "contacts": items }))
    }

    async fn search_notes(&self, args: &Value) -> PoolbResult<Value> {
        let query = args.get("query").and_then(Value::as_str);
        let notes = self.note_bookmark_store.list_notes(query).await?;
        let items: Vec<Value> = notes
            .into_iter()
            .take(30)
            .map(|n| {
                json!({
                    "id": n.id,
                    "title": n.title,
                    "preview": truncate_chars(&n.text, 500),
                    "tags": n.tags,
                    "linked_message_id": n.linked_message_id,
                })
            })
            .collect();
        Ok(json!({ "count": items.len(), "notes": items }))
    }

    async fn search_bookmarks(&self, args: &Value) -> PoolbResult<Value> {
        let query = args.get("query").and_then(Value::as_str);
        let folder = args.get("folder").and_then(Value::as_str);
        let bookmarks = self
            .note_bookmark_store
            .list_bookmarks(query, folder)
            .await?;
        let items: Vec<Value> = bookmarks
            .into_iter()
            .take(30)
            .map(|b| {
                json!({
                    "id": b.id,
                    "title": b.title,
                    "url": b.url,
                    "excerpt": truncate_chars(&b.excerpt, 300),
                    "tags": b.tags,
                    "folder": b.folder,
                })
            })
            .collect();
        Ok(json!({ "count": items.len(), "bookmarks": items }))
    }

    async fn triage_email(
        &self,
        args: &Value,
        visible_accounts: &[AccountId],
    ) -> PoolbResult<Value> {
        let id = require_str(args, "id")?;
        let msg = self.resolve_visible_message(id, visible_accounts).await?;
        let category: MailCategory = classify_local(&msg);
        let group = msg
            .triage_group
            .clone()
            .unwrap_or_else(|| poolb_ai::classifier::fallback_triage_group(&msg));
        Ok(json!({
            "id": msg.id,
            "category": category,
            "triage_group": group,
        }))
    }

    async fn summarize_email(
        &self,
        args: &Value,
        visible_accounts: &[AccountId],
    ) -> PoolbResult<Value> {
        let id = require_str(args, "id")?;
        let msg = self.resolve_visible_message(id, visible_accounts).await?;
        if let Some(ai) = &self.ai_engine {
            let summary = ai
                .summarize(
                    &AiSummarizeRequest {
                        message_id: Some(msg.id.clone()),
                        thread_id: None,
                        force_refresh: false,
                    },
                    None,
                    &CancellationToken::new(),
                )
                .await?;
            Ok(wrap_untrusted_payload(json!({
                "id": msg.id,
                "summary": summary,
            })))
        } else if let Some(existing) = msg.ai_summary {
            Ok(wrap_untrusted_payload(json!({
                "id": msg.id,
                "summary": existing,
            })))
        } else {
            Ok(wrap_untrusted_payload(json!({
                "id": msg.id,
                "summary": truncate_chars(&msg.snippet, 300),
            })))
        }
    }

    async fn search_ai_memory(&self, args: &Value) -> PoolbResult<Value> {
        let query = require_str(args, "query")?;
        let recipient = args.get("recipient").and_then(Value::as_str);
        if let Some(ai) = &self.ai_engine {
            ai.memory()
                .tool_search_past_replies(query, recipient, None)
                .await
        } else {
            let entries = self.memory_store.list_memory_entries(None, 200).await?;
            let ranked = poolb_ai::memory::rank_memory_entries(
                &entries,
                query,
                recipient,
                None,
                &[],
                now_ms(),
                4,
            );
            let items: Vec<Value> = ranked
                .into_iter()
                .map(|r| {
                    json!({
                        "subject": r.entry.subject,
                        "recipients": r.entry.recipients,
                        "reply": truncate_chars(&r.entry.reply_text, 600),
                    })
                })
                .collect();
            Ok(json!({ "count": items.len(), "examples": items }))
        }
    }

    // -----------------------------------------------------------------------
    // Internal Helpers
    // -----------------------------------------------------------------------

    #[allow(clippy::too_many_arguments)]
    async fn queue_outbox(
        &self,
        account_id: AccountId,
        to: Vec<EmailAddress>,
        cc: Vec<EmailAddress>,
        bcc: Vec<EmailAddress>,
        subject: String,
        body: String,
        in_reply_to: Option<String>,
        references: Vec<String>,
        answering_message_id: Option<MessageId>,
        send_at: Option<TimestampMs>,
    ) -> PoolbResult<OutboxEntry> {
        let settings = self.settings_store.load_settings().await?;
        let now = now_ms();
        let undo_ms = i64::from(settings.composing.undo_send_secs) * 1000;
        let (status, effective_send, undo_until) = if let Some(sched) = send_at {
            if sched > now {
                (OutboxStatus::Scheduled, sched, None)
            } else {
                (OutboxStatus::PendingUndo, now, None)
            }
        } else if undo_ms > 0 {
            (OutboxStatus::PendingUndo, now + undo_ms, Some(now + undo_ms))
        } else {
            // Immediate dispatch: outbox worker polls PendingUndo entries with send_at <= now.
            (OutboxStatus::PendingUndo, now, None)
        };
        let entry = OutboxEntry {
            id: new_id(),
            account_id,
            alias_id: None,
            draft_id: None,
            status,
            undo_until,
            scheduled_at: send_at,
            send_at: effective_send,
            attempts: 0,
            last_attempt_at: None,
            failure_reason: None,
            reopens_compose: false,
            to,
            cc,
            bcc,
            subject,
            html_body: escape_html_for_mail(&body),
            plain_body: body,
            in_reply_to,
            references,
            answering_message_id,
            attachments: Vec::new(),
            created_at: now,
            updated_at: now,
        };
        self.mail_store.upsert_outbox_entry(&entry).await?;
        self.event_bus.emit(AppEvent::OutboxUpdated {
            entry: Box::new(entry.clone()),
        });
        Ok(entry)
    }

    fn emit_threads_refresh(&self, msgs: &[Message]) {
        let mut seen: HashSet<(AccountId, String)> = HashSet::new();
        for m in msgs {
            let key = (m.account_id.clone(), m.folder_id.clone());
            if seen.insert(key) {
                self.event_bus.emit(AppEvent::ThreadsDelta {
                    account_id: m.account_id.clone(),
                    folder_id: m.folder_id.clone(),
                    upserted_ids: vec![m.thread_id.clone()],
                    removed_ids: Vec::new(),
                    unread_count: 0,
                });
            }
        }
    }

    async fn folder_role_map(&self) -> PoolbResult<HashMap<String, MailboxRole>> {
        let folders = self.mail_store.list_folders(None).await?;
        Ok(folders.into_iter().map(|f| (f.id, f.role)).collect())
    }

    async fn resolve_visible_message(
        &self,
        id: &str,
        visible_accounts: &[AccountId],
    ) -> PoolbResult<Message> {
        let msg = if let Some(m) = self.mail_store.get_message(&id.to_string()).await? {
            m
        } else {
            let msgs = self.mail_store.get_thread_messages(&id.to_string()).await?;
            msgs.into_iter()
                .max_by_key(|m| m.date)
                .ok_or_else(|| PoolbError::NotFound(format!("email {id} not found")))?
        };
        let roles = self.folder_role_map().await?;
        let role = roles.get(&msg.folder_id).copied();
        if role == Some(MailboxRole::Trash) {
            return Err(PoolbError::PermissionDenied(
                TRASH_FORBIDDEN_ERROR.to_string(),
            ));
        }
        if is_message_otp_shielded(&msg) {
            return Err(PoolbError::PermissionDenied(
                "Sign-in and verification emails are shielded from MCP.".to_string(),
            ));
        }
        if !visible_accounts.contains(&msg.account_id) {
            return Err(PoolbError::PermissionDenied(
                "Email belongs to a hidden account.".to_string(),
            ));
        }
        Ok(msg)
    }

    async fn resolve_batch_messages(
        &self,
        args: &Value,
        visible_accounts: &[AccountId],
    ) -> PoolbResult<Vec<Message>> {
        let raw_ids = parse_ids(args.get("ids"));
        if raw_ids.is_empty() {
            return Err(PoolbError::InvalidInput("`ids` cannot be empty".to_string()));
        }
        if raw_ids.len() > MAX_PROPOSE_ACTION_IDS {
            return Err(PoolbError::InvalidInput(format!(
                "At most {MAX_PROPOSE_ACTION_IDS} ids allowed per call"
            )));
        }
        let mut out = Vec::with_capacity(raw_ids.len());
        for id in raw_ids {
            out.push(self.resolve_visible_message(&id, visible_accounts).await?);
        }
        Ok(out)
    }

    async fn move_msgs_to_role(
        &self,
        msgs: &[Message],
        folders: &[Folder],
        role: MailboxRole,
    ) -> PoolbResult<()> {
        let mut by_acc: HashMap<AccountId, Vec<MessageId>> = HashMap::new();
        for m in msgs {
            by_acc.entry(m.account_id.clone()).or_default().push(m.id.clone());
        }
        for (aid, ids) in by_acc {
            if let Some(target) = folders.iter().find(|f| f.account_id == aid && f.role == role) {
                self.mail_store.move_messages_local(&ids, &target.id).await?;
            }
        }
        Ok(())
    }

    async fn filter_account_param(
        &self,
        account_param: Option<&str>,
        visible_accounts: &[AccountId],
    ) -> PoolbResult<Vec<AccountId>> {
        let Some(needle) = account_param.map(str::trim).filter(|s| !s.is_empty()) else {
            return Ok(visible_accounts.to_vec());
        };
        let accounts = self.account_store.list_accounts().await?;
        let matched = accounts
            .into_iter()
            .find(|a| {
                a.id == needle
                    || a.email.eq_ignore_ascii_case(needle)
                    || a.account_name.eq_ignore_ascii_case(needle)
            })
            .ok_or_else(|| PoolbError::NotFound(format!("account '{needle}'")))?;
        if !visible_accounts.contains(&matched.id) {
            return Err(PoolbError::PermissionDenied(format!(
                "Account '{needle}' is hidden from MCP."
            )));
        }
        Ok(vec![matched.id])
    }

    async fn pick_account_id(
        &self,
        from_param: Option<&str>,
        visible_accounts: &[AccountId],
    ) -> PoolbResult<AccountId> {
        let ids = self.filter_account_param(from_param, visible_accounts).await?;
        ids.into_iter()
            .next()
            .ok_or_else(|| PoolbError::NotFound("no visible mail accounts".to_string()))
    }
}

fn escape_html_for_mail(raw: &str) -> String {
    raw.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&#39;")
        .replace("\r\n", "<br>")
        .replace('\n', "<br>")
}

fn require_str<'a>(args: &'a Value, key: &str) -> PoolbResult<&'a str> {
    args.get(key)
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .ok_or_else(|| PoolbError::InvalidInput(format!("Missing required parameter `{key}`")))
}

fn parse_ids(val: Option<&Value>) -> Vec<String> {
    match val {
        Some(Value::Array(arr)) => arr
            .iter()
            .filter_map(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(ToString::to_string)
            .collect(),
        Some(Value::String(s)) => s
            .split(|c: char| c == ',' || c.is_whitespace())
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(ToString::to_string)
            .collect(),
        _ => Vec::new(),
    }
}

fn parse_addrs(val: Option<&Value>) -> Vec<EmailAddress> {
    let mut out = Vec::new();
    match val {
        Some(Value::String(s)) => {
            for p in s.split([',', ';']) {
                let t = p.trim();
                if t.contains('@') {
                    out.push(EmailAddress::new(t, None));
                }
            }
        }
        Some(Value::Array(arr)) => {
            for v in arr {
                if let Some(s) = v.as_str() {
                    let t = s.trim();
                    if t.contains('@') {
                        out.push(EmailAddress::new(t, None));
                    }
                }
            }
        }
        _ => {}
    }
    out
}

fn parse_category_param(raw: &str) -> PoolbResult<MailCategory> {
    match raw.to_ascii_lowercase().as_str() {
        "primary" => Ok(MailCategory::Primary),
        "updates" => Ok(MailCategory::Updates),
        "promotions" => Ok(MailCategory::Promotions),
        "social" => Ok(MailCategory::Social),
        "newsletters" => Ok(MailCategory::Newsletters),
        "receipts" => Ok(MailCategory::Receipts),
        "security" => Ok(MailCategory::Security),
        "waiting_for_reply" | "waitingforreply" | "waiting" => Ok(MailCategory::WaitingForReply),
        other => Err(PoolbError::InvalidInput(format!(
            "Invalid category '{other}' (expected primary, updates, promotions, social, newsletters, receipts, security, or waiting_for_reply)"
        ))),
    }
}

fn parse_optional_send_at(val: Option<&Value>) -> PoolbResult<Option<TimestampMs>> {
    let Some(raw) = val.and_then(Value::as_str).map(str::trim).filter(|s| !s.is_empty()) else {
        return Ok(None);
    };
    parse_iso_ms(raw).map(Some).ok_or_else(|| {
        PoolbError::InvalidInput(format!(
            "Invalid `send_at` timestamp '{raw}' (expected ISO-8601 timestamp or YYYY-MM-DD)"
        ))
    })
}

fn parse_iso_ms(raw: &str) -> Option<TimestampMs> {
    let t = raw.trim();
    if let Ok(dt) = DateTime::parse_from_rfc3339(t) {
        return Some(dt.timestamp_millis());
    }
    if let Ok(d) = NaiveDate::parse_from_str(t, "%Y-%m-%d") {
        let dt = d.and_hms_opt(9, 0, 0)?;
        return Some(Utc.from_utc_datetime(&dt).timestamp_millis());
    }
    t.parse::<i64>().ok()
}

fn format_iso(ms: TimestampMs) -> String {
    DateTime::from_timestamp_millis(ms)
        .map(|dt| dt.to_rfc3339())
        .unwrap_or_else(|| ms.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn all_23_core_mail_tools_match_spec_annotations() {
        let core = core_mail_tool_definitions();
        assert_eq!(core.len(), 23);

        let names: HashSet<&str> = core.iter().map(|t| t.name).collect();
        for expected in [
            "list_accounts",
            "list_emails",
            "search_emails",
            "read_email",
            "read_thread",
            "list_folders",
            "list_labels",
            "show_email",
            "archive_emails",
            "trash_emails",
            "mark_junk",
            "not_spam",
            "move_emails",
            "mark_emails",
            "snooze_emails",
            "unsnooze_emails",
            "mark_follow_up_done",
            "label_emails",
            "draft_email",
            "update_draft",
            "list_drafts",
            "send_email",
            "reply_to_email",
        ] {
            assert!(names.contains(expected), "missing core MCP tool: {expected}");
        }

        let send = find_tool_definition("send_email").unwrap();
        assert!(send.annotations.destructive_hint);
        assert!(send.annotations.open_world_hint);
        assert!(!send.annotations.read_only_hint);
        assert!(send.capability.requires_high_risk_confirmation());

        let list = find_tool_definition("list_emails").unwrap();
        assert!(list.annotations.read_only_hint);
        assert!(!list.annotations.destructive_hint);
    }
}
