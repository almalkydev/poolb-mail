//! Typed Tauri IPC & CLI JSON-RPC request/response contracts with `ts-rs` TypeScript generation.
//!
//! Run `cargo test -p poolb-core export_bindings` to regenerate all TypeScript bindings in
//! `apps/desktop/src/lib/bindings/`.

use serde::{Deserialize, Serialize};
use ts_rs::TS;

use crate::error::ErrorPayload;
use crate::models::*;
use crate::ports::{
    AccountStorageUsage, AppEvent, MailSearchQuery, MessageFlagUpdate, StorageStats,
    ThreadListQuery, UndoToastKind,
};
use crate::secrets::{SecretHint, SecretScope};

// ---------------------------------------------------------------------------
// Generic Envelope
// ---------------------------------------------------------------------------

/// Standard typed IPC result envelope for transport adapters.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(tag = "status", rename_all = "snake_case")]
pub enum IpcResponse<T> {
    Ok { data: T },
    Err { error: ErrorPayload },
}

// ---------------------------------------------------------------------------
// Account & Onboarding IPC DTOs
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct AddAccountRequest {
    pub provider: MailProvider,
    pub auth_mode: AuthMode,
    pub email: String,
    pub display_name: Option<String>,
    pub account_name: Option<String>,
    pub username: Option<String>,
    /// Sent once over loopback IPC and immediately stored in Windows Credential Manager.
    pub password: Option<String>,
    pub imap_host: Option<String>,
    pub imap_port: Option<u16>,
    pub imap_tls: Option<TlsMode>,
    pub smtp_host: Option<String>,
    pub smtp_port: Option<u16>,
    pub smtp_tls: Option<TlsMode>,
    pub oauth_client_id_override: Option<String>,
    pub oauth_tenant_id_override: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct TestAccountConnectionResponse {
    pub imap_ok: bool,
    pub smtp_ok: bool,
    pub graph_fallback: bool,
    pub error: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct OAuthStartRequest {
    pub provider: MailProvider,
    pub login_hint: Option<String>,
    pub client_id_override: Option<String>,
    pub tenant_id_override: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct OAuthStartResponse {
    pub auth_url: String,
    pub state_id: String,
}

// ---------------------------------------------------------------------------
// Mail Action, Compose & Outbox IPC DTOs
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
pub enum MailBatchActionKind {
    Archive,
    Trash,
    DeletePermanently,
    MarkJunk,
    NotJunk,
    MarkRead,
    MarkUnread,
    Star,
    Unstar,
    Move,
    Snooze,
    Unsnooze,
    AddLabel,
    RemoveLabel,
    Mute,
    Unmute,
    FollowUpDone,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct MailBatchActionRequest {
    pub action: MailBatchActionKind,
    pub thread_ids: Vec<ThreadId>,
    pub message_ids: Vec<MessageId>,
    pub target_folder_id: Option<FolderId>,
    pub label_key: Option<LabelKey>,
    #[ts(type = "number | null")]
    pub snooze_until: Option<TimestampMs>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct MailBatchActionResponse {
    pub affected_count: u32,
    pub undo_token: Option<String>,
    #[ts(type = "number | null")]
    pub undo_expires_at: Option<TimestampMs>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct SendMessageRequest {
    pub account_id: AccountId,
    pub alias_id: Option<String>,
    pub draft_id: Option<DraftId>,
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
    #[ts(type = "number | null")]
    pub scheduled_at: Option<TimestampMs>,
    /// Override undo send delay in seconds (`None` uses settings default).
    pub undo_delay_secs: Option<u16>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct SendMessageResponse {
    pub outbox_entry: OutboxEntry,
    pub undo_available: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct ThreadDetailResponse {
    pub thread: Thread,
    pub messages: Vec<Message>,
}

// ---------------------------------------------------------------------------
// AI, Chat, Classifier, Memory & Translation IPC DTOs
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct AiProviderInfoResponse {
    pub provider: AiProviderKind,
    pub display_name: String,
    pub uses_api_key: bool,
    pub sees_images: bool,
    pub status: AiProviderStatus,
    pub key_hint: SecretHint,
    pub active_model: String,
    pub models: Vec<AiModelInfo>,
    pub error: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct SaveAiApiKeyRequest {
    pub provider: AiProviderKind,
    pub api_key: String,
    pub custom_base_url: Option<String>,
    pub custom_name: Option<String>,
    pub validate_live: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct AiChatSendRequest {
    pub session_id: Option<ChatSessionId>,
    pub prompt: String,
    pub scope: AiChatScope,
    pub open_message_id: Option<MessageId>,
    pub attachments: Vec<AiChatAttachment>,
    pub provider_override: Option<AiProviderKind>,
    pub model_override: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct AiApprovalDecisionRequest {
    pub approval_id: ApprovalId,
    pub approved: bool,
    pub user_response: Option<String>,
    pub open_in_compose: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct AiSuggestRepliesRequest {
    pub message_id: MessageId,
    pub is_follow_up: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct AiExpandReplyRequest {
    pub message_id: MessageId,
    pub instruction: String,
    pub is_suggestion_gist: bool,
    pub reply_mode: ReplyMode,
    pub existing_draft: Option<String>,
    pub has_signature: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct AiRewriteRequest {
    pub text: String,
    pub style: RewriteStyle,
    pub account_id: Option<AccountId>,
    pub recipient_email: Option<String>,
    pub has_signature: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct AiSummarizeRequest {
    pub message_id: Option<MessageId>,
    pub thread_id: Option<ThreadId>,
    pub force_refresh: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct TranslateMessageRequest {
    pub message_id: MessageId,
    pub target_language: String,
    pub allow_ai_fallback: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct RuleAuthorRequest {
    pub prompt: String,
    pub existing_rule: Option<MailRule>,
}

// ---------------------------------------------------------------------------
// MCP, CLI, Backup, Restore & Diagnostics IPC DTOs
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct McpServerStatusResponse {
    pub running: bool,
    pub endpoint_url: String,
    pub port: u16,
    pub token_hint: SecretHint,
    pub last_client_name: Option<String>,
    #[ts(type = "number | null")]
    pub last_activity_at: Option<TimestampMs>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct McpClientInstallStatus {
    pub target: McpClientInstallTarget,
    pub display_name: String,
    pub config_path: String,
    pub installed: bool,
    pub manual_snippet: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct CreateBackupRequest {
    pub destination_path: String,
    pub passphrase: String,
    pub include_attachments: bool,
    pub include_credentials_opt_in: bool,
    pub generate_recovery_key: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct CreateBackupResponse {
    pub file_path: String,
    #[ts(type = "number")]
    pub size_bytes: u64,
    pub recovery_key: Option<String>,
    #[ts(type = "number")]
    pub created_at: TimestampMs,
}

/// Backup archive container format for restore / migration.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
pub enum BackupFormat {
    #[default]
    Poolb1,
    LegacyPbkdf2,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct RestoreBackupRequest {
    pub source_path: String,
    pub passphrase_or_recovery_key: String,
    pub format: BackupFormat,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct DiagnosticsReportResponse {
    pub generated_at: String,
    pub redacted_text: String,
    pub app_version: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct CalendarEventsQuery {
    #[ts(type = "number")]
    pub start_ms: TimestampMs,
    #[ts(type = "number")]
    pub end_ms: TimestampMs,
    pub calendar_ids: Option<Vec<CalendarId>>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct CommandPaletteItem {
    pub id: String,
    pub kind: String,
    pub title: String,
    pub subtitle: Option<String>,
    pub shortcut: Option<String>,
    pub score: i32,
}

/// Top-level bootstrap snapshot loaded on app startup for instant first paint.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct AppBootstrapResponse {
    pub settings: AppSettings,
    pub accounts: Vec<MailAccount>,
    pub workspaces: Vec<Workspace>,
    pub labels: Vec<MailLabel>,
    pub folders: Vec<Folder>,
    pub search_folders: Vec<SearchFolder>,
    pub about: AboutInfo,
}

// Re-export commonly referenced query/event types so TypeScript export covers everything cleanly.
pub type IpcAppEvent = AppEvent;
pub type IpcThreadListQuery = ThreadListQuery;
pub type IpcMailSearchQuery = MailSearchQuery;
pub type IpcMessageFlagUpdate = MessageFlagUpdate;
pub type IpcStorageStats = StorageStats;
pub type IpcAccountStorageUsage = AccountStorageUsage;
pub type IpcUndoToastKind = UndoToastKind;
pub type IpcSecretScope = SecretScope;

#[cfg(test)]
mod bindings_export {
    use super::*;
    use std::collections::BTreeSet;
    use std::fs;
    use std::path::PathBuf;

    /// Exports all TypeScript IPC contracts and domain models to
    /// `apps/desktop/src/lib/bindings/` plus a barrel `index.ts`.
    #[test]
    fn export_bindings() {
        let out_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("..")
            .join("..")
            .join("apps")
            .join("desktop")
            .join("src")
            .join("lib")
            .join("bindings");

        fs::create_dir_all(&out_dir).expect("create TS bindings directory");

        // Clean stale .ts files before regenerating so removed types never linger
        if let Ok(entries) = fs::read_dir(&out_dir) {
            for entry in entries.flatten() {
                let p = entry.path();
                if p.extension().and_then(|s| s.to_str()) == Some("ts") {
                    let _ = fs::remove_file(p);
                }
            }
        }

        let cfg = ts_rs::Config::default()
            .with_out_dir(&out_dir)
            .with_large_int("number");

        // Export every root contract & domain model; ts-rs recursively exports all referenced types.
        macro_rules! export_all {
            ($($ty:ty),* $(,)?) => {
                $(
                    <$ty>::export_all(&cfg).expect(concat!("export ", stringify!($ty)));
                )*
            };
        }

        export_all!(
            // Errors & Generic
            ErrorPayload,
            PageRequest,
            PageResponse<Thread>,
            IpcResponse<AppBootstrapResponse>,
            // Bootstrap & Settings (39 sections)
            AppBootstrapResponse,
            AppSettings,
            AboutInfo,
            PaletteColor,
            LabelColor,
            // Accounts & Workspaces
            ProviderPreset,
            MailAccount,
            Workspace,
            AddAccountRequest,
            TestAccountConnectionResponse,
            OAuthStartRequest,
            OAuthStartResponse,
            // Mail, Threads, Messages, Drafts, Outbox, Snooze, Transfers
            Folder,
            MailLabel,
            InboxTab,
            Thread,
            Message,
            Draft,
            OutboxEntry,
            SnoozePreset,
            SnoozedMessage,
            SearchFolder,
            TransferJob,
            ThreadListQuery,
            MailSearchQuery,
            MessageFlagUpdate,
            MailBatchActionRequest,
            MailBatchActionResponse,
            SendMessageRequest,
            SendMessageResponse,
            ThreadDetailResponse,
            StorageStats,
            // Calendar
            Calendar,
            CalendarEvent,
            CalendarEventsQuery,
            ExtraTimeZone,
            // Contacts, Notes, Bookmarks
            Contact,
            ContactGroup,
            Note,
            Bookmark,
            // Rules, Signatures, Templates
            MailRule,
            RuleUndoEntry,
            SavedSignature,
            EmailTemplate,
            RuleAuthorRequest,
            // AI, Chat, Memory, Classifier, Translation
            AiCustomPresetInfo,
            AiProviderInfoResponse,
            SaveAiApiKeyRequest,
            AiChatSession,
            AiChatSendRequest,
            AiApprovalDecisionRequest,
            ReplySuggestion,
            AiSuggestRepliesRequest,
            AiExpandReplyRequest,
            AiRewriteRequest,
            AiSummarizeRequest,
            MemoryEntry,
            WritingStyleProfile,
            TriageGroup,
            TranslationResult,
            TranslateMessageRequest,
            LanguagePack,
            // MCP & CLI
            McpSettings,
            CliSettings,
            McpAuditEntry,
            McpServerStatusResponse,
            McpClientInstallStatus,
            // Backup, Restore, Diagnostics, Command Palette, Secrets
            CreateBackupRequest,
            CreateBackupResponse,
            RestoreBackupRequest,
            DiagnosticsReportResponse,
            CommandPaletteItem,
            SecretScope,
            SecretHint,
            // Real-time Coalescable Events
            AppEvent,
            UndoToastKind,
        );

        // Generate a deterministic barrel `index.ts` re-exporting every generated `.ts` module.
        let mut names = BTreeSet::new();
        for entry in fs::read_dir(&out_dir).expect("read bindings dir").flatten() {
            let p = entry.path();
            if p.extension().and_then(|s| s.to_str()) == Some("ts")
                && let Some(stem) = p.file_stem().and_then(|s| s.to_str())
                && stem != "index"
            {
                names.insert(stem.to_string());
            }
        }
        assert!(
            names.len() >= 80,
            "expected comprehensive generated TS bindings, got {}",
            names.len()
        );

        let mut barrel = String::from(
            "// Auto-generated by `cargo test -p poolb-core export_bindings`. Do not edit manually.\n\n",
        );
        for name in &names {
            barrel.push_str(&format!("export type {{ {name} }} from \"./{name}\";\n"));
        }
        fs::write(out_dir.join("index.ts"), barrel).expect("write bindings index.ts");
    }
}
