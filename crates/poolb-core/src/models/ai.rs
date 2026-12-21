//! AI providers (11 built-in + 7 custom presets + 6 ACP CLIs), chat sessions, approvals,
//! auto-suggest replies, AI memory, triage groups (19 defaults / max 24), rewrite styles, and translation.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use ts_rs::TS;

use super::common::{
    AccountId, ApprovalId, ChatMessageId, ChatSessionId, EmailAddress, EventId, MessageId,
    TimestampMs, WorkspaceId,
};

/// All 11 built-in AI providers (5 HTTP API providers + 6 ACP CLI subscription providers).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
pub enum AiProviderKind {
    // Class A: Direct HTTP / OpenAI-compatible API providers
    OpenAi,
    Anthropic,
    #[default]
    Gemini,
    Xai,
    Custom,
    // Class B: Local CLI "Subscription" ACP providers
    ClaudeCode,
    Codex,
    Antigravity,
    GrokCli,
    Fx,
    OpenCode,
}

impl AiProviderKind {
    #[must_use]
    pub const fn all() -> [Self; 11] {
        [
            Self::OpenAi,
            Self::Anthropic,
            Self::Gemini,
            Self::Xai,
            Self::Custom,
            Self::ClaudeCode,
            Self::Codex,
            Self::Antigravity,
            Self::GrokCli,
            Self::Fx,
            Self::OpenCode,
        ]
    }

    #[must_use]
    pub const fn api_providers() -> [Self; 5] {
        [
            Self::OpenAi,
            Self::Anthropic,
            Self::Gemini,
            Self::Xai,
            Self::Custom,
        ]
    }

    #[must_use]
    pub const fn acp_cli_providers() -> [Self; 6] {
        [
            Self::ClaudeCode,
            Self::Codex,
            Self::Antigravity,
            Self::GrokCli,
            Self::Fx,
            Self::OpenCode,
        ]
    }

    #[must_use]
    pub const fn uses_api_key(self) -> bool {
        matches!(
            self,
            Self::OpenAi | Self::Anthropic | Self::Gemini | Self::Xai | Self::Custom
        )
    }

    #[must_use]
    pub const fn is_subscription_cli(self) -> bool {
        !self.uses_api_key()
    }

    #[must_use]
    pub const fn sees_images(self) -> bool {
        self.uses_api_key()
    }

    #[must_use]
    pub const fn display_name(self) -> &'static str {
        match self {
            Self::OpenAi => "OpenAI",
            Self::Anthropic => "Claude",
            Self::Gemini => "Gemini",
            Self::Xai => "Grok",
            Self::Custom => "Custom AI",
            Self::ClaudeCode => "Claude Code",
            Self::Codex => "Codex",
            Self::Antigravity => "Antigravity",
            Self::GrokCli => "Grok CLI",
            Self::Fx => "fx",
            Self::OpenCode => "OpenCode",
        }
    }

    #[must_use]
    pub const fn default_base_url(self) -> Option<&'static str> {
        match self {
            Self::OpenAi => Some("https://api.openai.com/v1"),
            Self::Anthropic => Some("https://api.anthropic.com/v1"),
            Self::Gemini => Some("https://generativelanguage.googleapis.com/v1beta/openai"),
            Self::Xai => Some("https://api.x.ai/v1"),
            _ => None,
        }
    }

    #[must_use]
    pub const fn default_model(self) -> &'static str {
        match self {
            Self::OpenAi => "gpt-5-mini",
            Self::Anthropic => "claude-haiku-4-5",
            Self::Gemini => "gemini-flash-latest",
            Self::Xai => "grok-4-1-fast-non-reasoning",
            Self::Custom => "",
            Self::ClaudeCode => "haiku",
            Self::Codex | Self::Antigravity | Self::GrokCli | Self::Fx | Self::OpenCode => "",
        }
    }

    #[must_use]
    pub const fn raw_key(self) -> &'static str {
        match self {
            Self::OpenAi => "open_ai",
            Self::Anthropic => "anthropic",
            Self::Gemini => "gemini",
            Self::Xai => "xai",
            Self::Custom => "custom",
            Self::ClaudeCode => "claude_code",
            Self::Codex => "codex",
            Self::Antigravity => "antigravity",
            Self::GrokCli => "grok_cli",
            Self::Fx => "fx",
            Self::OpenCode => "open_code",
        }
    }
}

/// All 7 built-in OpenAI-compatible Custom AI provider presets.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
pub enum AiCustomPreset {
    OpenRouter,
    Groq,
    TogetherAi,
    DeepSeek,
    Mistral,
    Ollama,
    LmStudio,
}

/// Metadata for a built-in Custom AI preset.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct AiCustomPresetInfo {
    pub preset: AiCustomPreset,
    pub display_name: String,
    pub base_url: String,
    pub recommended_model: Option<String>,
    pub keys_url: Option<String>,
    pub is_local: bool,
}

impl AiCustomPreset {
    #[must_use]
    pub const fn all() -> [Self; 7] {
        [
            Self::OpenRouter,
            Self::Groq,
            Self::TogetherAi,
            Self::DeepSeek,
            Self::Mistral,
            Self::Ollama,
            Self::LmStudio,
        ]
    }

    #[must_use]
    pub fn info(self) -> AiCustomPresetInfo {
        match self {
            Self::OpenRouter => AiCustomPresetInfo {
                preset: self,
                display_name: "OpenRouter".to_string(),
                base_url: "https://openrouter.ai/api/v1".to_string(),
                recommended_model: Some("openai/gpt-5-mini".to_string()),
                keys_url: Some("https://openrouter.ai/keys".to_string()),
                is_local: false,
            },
            Self::Groq => AiCustomPresetInfo {
                preset: self,
                display_name: "Groq".to_string(),
                base_url: "https://api.groq.com/openai/v1".to_string(),
                recommended_model: Some("llama-3.3-70b-versatile".to_string()),
                keys_url: Some("https://console.groq.com/keys".to_string()),
                is_local: false,
            },
            Self::TogetherAi => AiCustomPresetInfo {
                preset: self,
                display_name: "Together AI".to_string(),
                base_url: "https://api.together.xyz/v1".to_string(),
                recommended_model: Some("meta-llama/Llama-3.3-70B-Instruct-Turbo".to_string()),
                keys_url: Some("https://api.together.ai/settings/api-keys".to_string()),
                is_local: false,
            },
            Self::DeepSeek => AiCustomPresetInfo {
                preset: self,
                display_name: "DeepSeek".to_string(),
                base_url: "https://api.deepseek.com/v1".to_string(),
                recommended_model: Some("deepseek-chat".to_string()),
                keys_url: Some("https://platform.deepseek.com/api_keys".to_string()),
                is_local: false,
            },
            Self::Mistral => AiCustomPresetInfo {
                preset: self,
                display_name: "Mistral".to_string(),
                base_url: "https://api.mistral.ai/v1".to_string(),
                recommended_model: Some("mistral-small-latest".to_string()),
                keys_url: Some("https://console.mistral.ai/api-keys".to_string()),
                is_local: false,
            },
            Self::Ollama => AiCustomPresetInfo {
                preset: self,
                display_name: "Ollama".to_string(),
                base_url: "http://localhost:11434/v1".to_string(),
                recommended_model: None,
                keys_url: None,
                is_local: true,
            },
            Self::LmStudio => AiCustomPresetInfo {
                preset: self,
                display_name: "LM Studio".to_string(),
                base_url: "http://localhost:1234/v1".to_string(),
                recommended_model: None,
                keys_url: None,
                is_local: true,
            },
        }
    }
}

/// Live readiness status of an AI provider.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
pub enum AiProviderStatus {
    Ready,
    #[default]
    NotConfigured,
    SignedOut,
    NotInstalled,
    NotRunning,
    Error,
}

/// Discovered AI model entry.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct AiModelInfo {
    pub id: String,
    pub display_name: String,
    pub provider: AiProviderKind,
    pub supports_images: bool,
    pub supports_tools: bool,
    pub context_window: Option<u32>,
}

/// Account/context scope attached to an Ask AI chat session.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize, TS)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum AiChatScope {
    #[default]
    AllAccounts,
    Workspace {
        #[serde(rename = "workspaceId")]
        workspace_id: WorkspaceId,
    },
    Account {
        #[serde(rename = "accountId")]
        account_id: AccountId,
    },
    OpenMessage {
        #[serde(rename = "messageId")]
        message_id: MessageId,
    },
}

/// Chat message role.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
pub enum AiChatRole {
    User,
    Assistant,
    System,
    Tool,
}

/// Execution state of a tool call inside an AI chat turn.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
pub enum AiToolCallStatus {
    #[default]
    Pending,
    Running,
    AwaitingApproval,
    Completed,
    Cancelled,
    Failed,
}

/// Individual tool execution step displayed in the collapsible Ask AI steps card.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct AiToolCall {
    pub id: String,
    pub name: String,
    pub arguments_json: String,
    pub status: AiToolCallStatus,
    pub summary: Option<String>,
    pub result_preview: Option<String>,
    #[ts(type = "number | null")]
    pub duration_ms: Option<u64>,
}

/// Human-in-the-loop approval card payload rendered inline in AI chat.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum AiApprovalKind {
    SendEmail {
        to: Vec<EmailAddress>,
        cc: Vec<EmailAddress>,
        bcc: Vec<EmailAddress>,
        subject: String,
        body: String,
        #[serde(rename = "fromAccountId")]
        from_account_id: AccountId,
        #[serde(rename = "replyToMessageId")]
        reply_to_message_id: Option<MessageId>,
        #[serde(rename = "sendAt")]
        #[ts(type = "number | null")]
        send_at: Option<TimestampMs>,
        attachments: Vec<String>,
    },
    ProposeAction {
        action: String,
        #[serde(rename = "messageIds")]
        message_ids: Vec<MessageId>,
        #[serde(rename = "messageSubjects")]
        message_subjects: Vec<String>,
        folder: Option<String>,
        label: Option<String>,
        #[ts(type = "number | null")]
        until: Option<TimestampMs>,
        reason: Option<String>,
    },
    DraftEmail {
        to: Vec<EmailAddress>,
        cc: Vec<EmailAddress>,
        subject: String,
        body: String,
        #[serde(rename = "fromAccountId")]
        from_account_id: AccountId,
        #[serde(rename = "replyToMessageId")]
        reply_to_message_id: Option<MessageId>,
        attachments: Vec<String>,
    },
    AskQuestion {
        question: String,
        choices: Vec<String>,
        #[serde(rename = "allowFreeform")]
        allow_freeform: bool,
    },
    CalendarMutation {
        operation: String,
        title: String,
        #[serde(rename = "startAt")]
        #[ts(type = "number | null")]
        start_at: Option<TimestampMs>,
        #[serde(rename = "endAt")]
        #[ts(type = "number | null")]
        end_at: Option<TimestampMs>,
        #[serde(rename = "eventId")]
        event_id: Option<EventId>,
        details: String,
    },
}

/// Approval resolution state.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
pub enum AiApprovalStatus {
    #[default]
    Pending,
    Approved,
    Rejected,
    Answered,
    Expired,
}

/// Human-in-the-loop approval request blocking a mutating or clarifying AI tool call.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct AiApprovalRequest {
    pub id: ApprovalId,
    pub session_id: ChatSessionId,
    pub message_id: ChatMessageId,
    pub tool_call_id: String,
    pub kind: AiApprovalKind,
    pub status: AiApprovalStatus,
    pub user_response: Option<String>,
    #[ts(type = "number")]
    pub created_at: TimestampMs,
}

/// Email card referenced via `[Subject](poolb-email:ID)` in an AI chat response.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct AiReferencedEmail {
    pub message_id: MessageId,
    pub subject: String,
    pub sender_name: String,
    pub sender_email: String,
    #[ts(type = "number")]
    pub date: TimestampMs,
}

/// File attached by the user to an AI chat message (max 5 per message).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct AiChatAttachment {
    pub id: String,
    pub filename: String,
    pub mime_type: String,
    #[ts(type = "number")]
    pub size_bytes: u64,
    pub file_path: Option<String>,
}

/// Single message turn inside an Ask AI chat session.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct AiChatMessage {
    pub id: ChatMessageId,
    pub session_id: ChatSessionId,
    pub role: AiChatRole,
    pub content: String,
    pub tool_calls: Vec<AiToolCall>,
    pub approvals: Vec<AiApprovalRequest>,
    pub referenced_emails: Vec<AiReferencedEmail>,
    pub follow_ups: Vec<String>,
    pub attachments: Vec<AiChatAttachment>,
    pub answered_by_model: Option<String>,
    pub input_tokens: u32,
    pub output_tokens: u32,
    #[ts(type = "number | null")]
    pub elapsed_ms: Option<u64>,
    pub is_error: bool,
    #[ts(type = "number")]
    pub created_at: TimestampMs,
}

/// Persisted Ask AI conversation session.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct AiChatSession {
    pub id: ChatSessionId,
    pub title: String,
    pub scope: AiChatScope,
    pub provider: AiProviderKind,
    pub model: String,
    pub messages: Vec<AiChatMessage>,
    pub total_input_tokens: u32,
    pub total_output_tokens: u32,
    #[ts(type = "number")]
    pub created_at: TimestampMs,
    #[ts(type = "number")]
    pub updated_at: TimestampMs,
}

/// One of the 3 short reply stance chips shown in the reader auto-suggest card.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct ReplySuggestion {
    pub id: String,
    pub gist: String,
    pub stance: String,
    pub is_follow_up: bool,
}

/// On-device learned reply memory record (TF-IDF sparse vector + habits, zero cloud storage).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct MemoryEntry {
    pub key: String,
    pub account_id: AccountId,
    #[ts(type = "number")]
    pub date: TimestampMs,
    pub subject: String,
    pub recipients: Vec<String>,
    pub reply_text: String,
    pub incoming_text: Option<String>,
    pub incoming_from: Option<String>,
    pub greeting: Option<String>,
    pub sign_off: Option<String>,
    pub word_count: u32,
    pub term_vector: BTreeMap<String, f32>,
}

/// Aggregated writing habit summary for a frequent recipient.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct RecipientHabit {
    pub email: String,
    pub name: Option<String>,
    pub sample_count: u32,
    pub greeting: Option<String>,
    pub sign_off: Option<String>,
    pub skips_greeting: bool,
    pub median_word_count: u32,
}

/// User's overall extracted writing style profile shown in Settings -> AI Memory.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct WritingStyleProfile {
    pub total_samples: u32,
    pub global_greeting: Option<String>,
    pub global_sign_off: Option<String>,
    pub skips_greeting: bool,
    pub median_word_count: u32,
    pub top_recipients: Vec<RecipientHabit>,
    pub ignored_recipients: Vec<String>,
    #[ts(type = "number | null")]
    pub last_indexed_at: Option<TimestampMs>,
}

/// Email Classifier backend selection.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
pub enum EmailClassifierKind {
    Jev,
    #[default]
    PrimaryAi,
    Custom,
    LocalOnly,
}

/// Smart Triage group definition (19 built-in defaults, editable up to 24).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct TriageGroup {
    pub id: String,
    pub name: String,
    pub criteria: String,
    pub is_for_personal_mail: bool,
    pub shows_in_full: bool,
    pub can_wait: bool,
    pub sort_order: i32,
}

impl TriageGroup {
    pub const MAX_GROUPS: usize = 24;

    /// Returns all 19 default triage groups from the AI specification.
    #[must_use]
    pub fn defaults() -> Vec<Self> {
        let defs: [(&str, &str, &str, bool, bool, bool); 19] = [
            (
                "customers",
                "Customers",
                "Direct emails from customers or users asking questions, reporting issues, or giving feedback.",
                true,
                true,
                false,
            ),
            (
                "team",
                "Team",
                "Emails from coworkers, collaborators, or teammates about work projects and coordination.",
                true,
                true,
                false,
            ),
            (
                "investors",
                "Investors",
                "Direct emails from investors, board members, or advisors.",
                true,
                true,
                false,
            ),
            (
                "leads",
                "Sales & Leads",
                "Warm inquiries from prospective customers, partners, or inbound business leads.",
                true,
                true,
                false,
            ),
            (
                "recruiting",
                "Recruiting",
                "Job applications, candidate conversations, interview scheduling, or recruiter outreach.",
                false,
                false,
                false,
            ),
            (
                "people",
                "People",
                "Personal one-to-one emails from friends, family, or known contacts.",
                true,
                true,
                false,
            ),
            (
                "bills",
                "Bills to Pay",
                "Invoices due, utility bills, subscription renewal warnings, or payment action required.",
                false,
                false,
                false,
            ),
            (
                "documents",
                "Documents & Legal",
                "Contracts, signature requests, legal notices, tax forms, or shared documents needing review.",
                false,
                false,
                false,
            ),
            (
                "meetings",
                "Meetings",
                "Calendar invitations, event updates, RSVP notices, and scheduling requests.",
                false,
                false,
                false,
            ),
            (
                "travel",
                "Travel",
                "Flight confirmations, hotel bookings, boarding passes, itineraries, and trip alerts.",
                false,
                false,
                false,
            ),
            (
                "money",
                "Receipts & Payments",
                "Purchase receipts, paid invoices, refund confirmations, and completed payment notices.",
                false,
                false,
                true,
            ),
            (
                "banking",
                "Bank & Tax",
                "Bank statements, credit card alerts, brokerage updates, and tax account notices.",
                false,
                false,
                true,
            ),
            (
                "orders",
                "Orders & Deliveries",
                "Order confirmations, shipping notifications, package tracking, and delivery updates.",
                false,
                false,
                true,
            ),
            (
                "notifications",
                "Services",
                "Automated app notifications, status alerts, CI/CD notices, and account updates.",
                false,
                false,
                true,
            ),
            (
                "security",
                "Security",
                "One-time passcodes, verification codes, sign-in alerts, and password resets.",
                false,
                false,
                true,
            ),
            (
                "social",
                "Social",
                "Social network mentions, comments, connection requests, and community digests.",
                false,
                false,
                true,
            ),
            (
                "reading",
                "Newsletters",
                "Subscribed newsletters, editorial essays, weekly digests, and reading lists.",
                false,
                false,
                true,
            ),
            (
                "outreach",
                "Cold Outreach",
                "Unsolicited sales pitches, cold emails, partnership blasts, and lead-gen sequences.",
                false,
                false,
                true,
            ),
            (
                "promotions",
                "Promotions",
                "Marketing deals, discounts, product announcements, sales, and promotional campaigns.",
                false,
                false,
                true,
            ),
        ];

        defs.into_iter()
            .enumerate()
            .map(
                |(idx, (id, name, criteria, personal, full, can_wait))| Self {
                    id: id.to_string(),
                    name: name.to_string(),
                    criteria: criteria.to_string(),
                    is_for_personal_mail: personal,
                    shows_in_full: full,
                    can_wait,
                    sort_order: idx as i32,
                },
            )
            .collect()
    }
}

/// All 5 one-click compose rewrite styles.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
pub enum RewriteStyle {
    MyVoice,
    Shorter,
    Friendlier,
    Formal,
    Proofread,
}

impl RewriteStyle {
    #[must_use]
    pub const fn all() -> [Self; 5] {
        [
            Self::MyVoice,
            Self::Shorter,
            Self::Friendlier,
            Self::Formal,
            Self::Proofread,
        ]
    }

    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::MyVoice => "Sound Like Me",
            Self::Shorter => "Shorter",
            Self::Friendlier => "Friendlier",
            Self::Formal => "More Formal",
            Self::Proofread => "Fix Spelling & Grammar",
        }
    }

    #[must_use]
    pub const fn uses_reply_memory(self) -> bool {
        !matches!(self, Self::Proofread)
    }
}

/// Engine used to produce a message translation.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
pub enum TranslationEngine {
    #[default]
    OfflineBergamot,
    AiFallback,
}

/// Translated message body payload.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct TranslationResult {
    pub source_language: String,
    pub target_language: String,
    pub detected_confidence: f32,
    pub translated_html: Option<String>,
    pub translated_text: Option<String>,
    pub engine: TranslationEngine,
    pub cached: bool,
}

/// Offline neural translation language pack status.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct LanguagePack {
    pub code: String,
    pub name: String,
    #[ts(type = "number")]
    pub size_bytes: u64,
    pub version: String,
    pub downloaded: bool,
    pub downloading: bool,
    pub progress_percent: Option<u8>,
}
