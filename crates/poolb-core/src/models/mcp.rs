//! MCP server & CLI settings, granular capability matrix, audit entries, and external client installers.

use serde::{Deserialize, Serialize};
use ts_rs::TS;

use super::common::{AccountId, TimestampMs};

/// Supported one-click external MCP client install targets (6 clients).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
pub enum McpClientInstallTarget {
    ClaudeDesktop,
    ClaudeCode,
    Codex,
    Cursor,
    Antigravity,
    Fx,
}

impl McpClientInstallTarget {
    #[must_use]
    pub const fn all() -> [Self; 6] {
        [
            Self::ClaudeDesktop,
            Self::ClaudeCode,
            Self::Codex,
            Self::Cursor,
            Self::Antigravity,
            Self::Fx,
        ]
    }

    #[must_use]
    pub const fn display_name(self) -> &'static str {
        match self {
            Self::ClaudeDesktop => "Claude Desktop",
            Self::ClaudeCode => "Claude Code",
            Self::Codex => "Codex",
            Self::Cursor => "Cursor",
            Self::Antigravity => "Antigravity",
            Self::Fx => "fx",
        }
    }
}

/// Granular permission matrix enforced on every MCP and CLI tool call.
///
/// Destructive and external-send operations default to `false` for safety.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct McpCapabilityMatrix {
    /// Read/search mail, threads, folders, labels (always permitted when MCP/CLI is enabled).
    pub read_mail: bool,
    /// Archive, trash, junk, move, mark read/starred, snooze, label.
    pub organize_mail: bool,
    /// Create, update, and list drafts.
    pub draft_mail: bool,
    /// Send new mail or reply (default DENIED; triggers interactive confirmation when enabled).
    pub send_mail: bool,
    /// Permanent expunge/delete (default DENIED; requires interactive confirmation).
    pub delete_permanently: bool,
    /// Read calendar events.
    pub read_calendar: bool,
    /// Create/modify/delete calendar events.
    pub modify_calendar: bool,
    /// Read contacts directory.
    pub read_contacts: bool,
    /// Read learned AI memory entries.
    pub read_ai_memory: bool,
    /// Mutate Poolb Mail application settings (CLI only).
    pub change_settings: bool,
    /// Prompt the user via native confirmation dialog before sending or permanent delete.
    pub confirm_high_risk_actions: bool,
}

impl Default for McpCapabilityMatrix {
    fn default() -> Self {
        Self {
            read_mail: true,
            organize_mail: false,
            draft_mail: false,
            send_mail: false,
            delete_permanently: false,
            read_calendar: true,
            modify_calendar: false,
            read_contacts: false,
            read_ai_memory: false,
            change_settings: false,
            confirm_high_risk_actions: true,
        }
    }
}

/// Local-only MCP server settings (disabled by default; hard-bound to `127.0.0.1`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct McpSettings {
    pub enabled: bool,
    /// Loopback port (`127.0.0.1:<port>`, default 47800). Non-loopback bindings are impossible.
    pub port: u16,
    pub capabilities: McpCapabilityMatrix,
    pub hidden_account_ids: Vec<AccountId>,
    /// Masked token hint (e.g. `poolb_••••a3f9`); actual bearer token lives in `SecretVault`.
    pub token_hint: Option<String>,
}

impl Default for McpSettings {
    fn default() -> Self {
        Self {
            enabled: false,
            port: 47800,
            capabilities: McpCapabilityMatrix::default(),
            hidden_account_ids: Vec::new(),
            token_hint: None,
        }
    }
}

/// Command-line interface (`poolb`) integration settings.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct CliSettings {
    pub enabled: bool,
    pub installed_on_path: bool,
    pub capabilities: McpCapabilityMatrix,
    pub hidden_account_ids: Vec<AccountId>,
    pub token_hint: Option<String>,
}

/// Transport source recorded in the MCP/CLI audit log.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
pub enum McpAuditSource {
    McpHttp,
    McpStdio,
    Cli,
}

/// Enforcement decision recorded in the MCP/CLI audit log.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
pub enum McpAuditDecision {
    Allowed,
    DeniedDisabled,
    DeniedCapability,
    DeniedAccountScope,
    DeniedTrashOrOtp,
    DeniedOrigin,
    DeniedAuth,
    UserApproved,
    UserRejected,
    Error,
}

/// Persisted audit trail entry for every MCP / CLI tool invocation.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct McpAuditEntry {
    pub id: String,
    #[ts(type = "number")]
    pub timestamp: TimestampMs,
    pub source: McpAuditSource,
    pub client_name: String,
    pub tool_name: String,
    pub args_summary: String,
    pub decision: McpAuditDecision,
    #[ts(type = "number")]
    pub duration_ms: u64,
}
