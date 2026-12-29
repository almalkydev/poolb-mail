//! Mail provider presets, accounts, aliases, authentication modes, and sync state.

use serde::{Deserialize, Serialize};
use ts_rs::TS;

use super::common::{AccountId, CalendarId, SignatureId, TimestampMs, WorkspaceId};

/// All 9 supported mail providers.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
pub enum MailProvider {
    #[serde(alias = "google")]
    Gmail,
    #[serde(alias = "microsoft")]
    Outlook,
    #[serde(alias = "i_cloud")]
    ICloud,
    Yahoo,
    Aol,
    Fastmail,
    Zoho,
    Resend,
    #[default]
    Other,
}

impl MailProvider {
    #[must_use]
    pub const fn all() -> [Self; 9] {
        [
            Self::Gmail,
            Self::Outlook,
            Self::ICloud,
            Self::Yahoo,
            Self::Aol,
            Self::Fastmail,
            Self::Zoho,
            Self::Resend,
            Self::Other,
        ]
    }

    #[must_use]
    pub const fn display_name(self) -> &'static str {
        match self {
            Self::Gmail => "Gmail",
            Self::Outlook => "Outlook",
            Self::ICloud => "iCloud",
            Self::Yahoo => "Yahoo",
            Self::Aol => "AOL",
            Self::Fastmail => "Fastmail",
            Self::Zoho => "Zoho",
            Self::Resend => "Resend",
            Self::Other => "Other",
        }
    }

    /// Returns static server defaults and protocol capabilities for this provider.
    #[must_use]
    pub fn preset(self) -> ProviderPreset {
        match self {
            Self::Gmail => ProviderPreset {
                provider: self,
                display_name: "Gmail".to_string(),
                imap_host: "imap.gmail.com".to_string(),
                imap_port: 993,
                imap_tls: TlsMode::ImplicitTls,
                smtp_host: "smtp.gmail.com".to_string(),
                smtp_port: 465,
                smtp_tls: TlsMode::ImplicitTls,
                default_auth_mode: AuthMode::AppPassword,
                supported_auth_modes: vec![AuthMode::AppPassword, AuthMode::OAuth2Pkce],
                auto_saves_sent: true,
                supports_gmail_extensions: true,
                supports_graph_fallback: false,
                supports_jmap_aliases: false,
                app_password_help_url: Some(
                    "https://myaccount.google.com/apppasswords".to_string(),
                ),
            },
            Self::Outlook => ProviderPreset {
                provider: self,
                display_name: "Outlook".to_string(),
                imap_host: "outlook.office365.com".to_string(),
                imap_port: 993,
                imap_tls: TlsMode::ImplicitTls,
                smtp_host: "smtp.office365.com".to_string(),
                smtp_port: 587,
                smtp_tls: TlsMode::StartTls,
                default_auth_mode: AuthMode::OAuth2Pkce,
                supported_auth_modes: vec![AuthMode::OAuth2Pkce, AuthMode::AppPassword],
                auto_saves_sent: true,
                supports_gmail_extensions: false,
                supports_graph_fallback: true,
                supports_jmap_aliases: false,
                app_password_help_url: Some(
                    "https://account.live.com/proofs/manage/additional".to_string(),
                ),
            },
            Self::ICloud => ProviderPreset {
                provider: self,
                display_name: "iCloud".to_string(),
                imap_host: "imap.mail.me.com".to_string(),
                imap_port: 993,
                imap_tls: TlsMode::ImplicitTls,
                smtp_host: "smtp.mail.me.com".to_string(),
                smtp_port: 587,
                smtp_tls: TlsMode::StartTls,
                default_auth_mode: AuthMode::AppPassword,
                supported_auth_modes: vec![AuthMode::AppPassword],
                auto_saves_sent: false,
                supports_gmail_extensions: false,
                supports_graph_fallback: false,
                supports_jmap_aliases: false,
                app_password_help_url: Some(
                    "https://account.apple.com/account/manage".to_string(),
                ),
            },
            Self::Yahoo => ProviderPreset {
                provider: self,
                display_name: "Yahoo".to_string(),
                imap_host: "imap.mail.yahoo.com".to_string(),
                imap_port: 993,
                imap_tls: TlsMode::ImplicitTls,
                smtp_host: "smtp.mail.yahoo.com".to_string(),
                smtp_port: 465,
                smtp_tls: TlsMode::ImplicitTls,
                default_auth_mode: AuthMode::AppPassword,
                supported_auth_modes: vec![AuthMode::AppPassword],
                auto_saves_sent: false,
                supports_gmail_extensions: false,
                supports_graph_fallback: false,
                supports_jmap_aliases: false,
                app_password_help_url: Some(
                    "https://login.yahoo.com/myaccount/security/".to_string(),
                ),
            },
            Self::Aol => ProviderPreset {
                provider: self,
                display_name: "AOL".to_string(),
                imap_host: "imap.aol.com".to_string(),
                imap_port: 993,
                imap_tls: TlsMode::ImplicitTls,
                smtp_host: "smtp.aol.com".to_string(),
                smtp_port: 465,
                smtp_tls: TlsMode::ImplicitTls,
                default_auth_mode: AuthMode::AppPassword,
                supported_auth_modes: vec![AuthMode::AppPassword],
                auto_saves_sent: false,
                supports_gmail_extensions: false,
                supports_graph_fallback: false,
                supports_jmap_aliases: false,
                app_password_help_url: Some(
                    "https://login.aol.com/myaccount/security/".to_string(),
                ),
            },
            Self::Fastmail => ProviderPreset {
                provider: self,
                display_name: "Fastmail".to_string(),
                imap_host: "imap.fastmail.com".to_string(),
                imap_port: 993,
                imap_tls: TlsMode::ImplicitTls,
                smtp_host: "smtp.fastmail.com".to_string(),
                smtp_port: 465,
                smtp_tls: TlsMode::ImplicitTls,
                default_auth_mode: AuthMode::AppPassword,
                supported_auth_modes: vec![AuthMode::AppPassword, AuthMode::JmapToken],
                auto_saves_sent: false,
                supports_gmail_extensions: false,
                supports_graph_fallback: false,
                supports_jmap_aliases: true,
                app_password_help_url: Some(
                    "https://app.fastmail.com/settings/security/integrations".to_string(),
                ),
            },
            Self::Zoho => ProviderPreset {
                provider: self,
                display_name: "Zoho".to_string(),
                imap_host: "imap.zoho.com".to_string(),
                imap_port: 993,
                imap_tls: TlsMode::ImplicitTls,
                smtp_host: "smtp.zoho.com".to_string(),
                smtp_port: 465,
                smtp_tls: TlsMode::ImplicitTls,
                default_auth_mode: AuthMode::AppPassword,
                supported_auth_modes: vec![AuthMode::AppPassword],
                auto_saves_sent: false,
                supports_gmail_extensions: false,
                supports_graph_fallback: false,
                supports_jmap_aliases: false,
                app_password_help_url: Some(
                    "https://accounts.zoho.com/home#security/security_pwd".to_string(),
                ),
            },
            Self::Resend => ProviderPreset {
                provider: self,
                display_name: "Resend".to_string(),
                imap_host: String::new(),
                imap_port: 993,
                imap_tls: TlsMode::ImplicitTls,
                smtp_host: "smtp.resend.com".to_string(),
                smtp_port: 465,
                smtp_tls: TlsMode::ImplicitTls,
                default_auth_mode: AuthMode::ApiKey,
                supported_auth_modes: vec![AuthMode::ApiKey],
                auto_saves_sent: true,
                supports_gmail_extensions: false,
                supports_graph_fallback: false,
                supports_jmap_aliases: false,
                app_password_help_url: Some("https://resend.com/api-keys".to_string()),
            },
            Self::Other => ProviderPreset {
                provider: self,
                display_name: "Other".to_string(),
                imap_host: String::new(),
                imap_port: 993,
                imap_tls: TlsMode::ImplicitTls,
                smtp_host: String::new(),
                smtp_port: 587,
                smtp_tls: TlsMode::StartTls,
                default_auth_mode: AuthMode::CustomImapSmtp,
                supported_auth_modes: vec![AuthMode::CustomImapSmtp, AuthMode::AppPassword],
                auto_saves_sent: false,
                supports_gmail_extensions: false,
                supports_graph_fallback: false,
                supports_jmap_aliases: false,
                app_password_help_url: None,
            },
        }
    }

    /// Best-effort provider detection from an email address domain.
    #[must_use]
    pub fn detect_from_email(email: &str) -> Self {
        let domain = email
            .trim()
            .split_once('@')
            .map_or("", |(_, d)| d)
            .to_ascii_lowercase();

        if matches!(domain.as_str(), "gmail.com" | "googlemail.com") {
            Self::Gmail
        } else if domain.starts_with("outlook.")
            || domain.starts_with("hotmail.")
            || domain.starts_with("live.")
            || domain == "msn.com"
        {
            Self::Outlook
        } else if matches!(domain.as_str(), "icloud.com" | "me.com" | "mac.com") {
            Self::ICloud
        } else if domain.starts_with("yahoo.")
            || matches!(domain.as_str(), "ymail.com" | "rocketmail.com")
        {
            Self::Yahoo
        } else if matches!(domain.as_str(), "aol.com" | "aim.com" | "verizon.net") {
            Self::Aol
        } else if matches!(domain.as_str(), "fastmail.com" | "fastmail.fm") {
            Self::Fastmail
        } else if domain == "zoho.com" || domain.starts_with("zohomail.") {
            Self::Zoho
        } else if domain == "resend.dev" || domain.ends_with(".resend.app") {
            Self::Resend
        } else {
            Self::Other
        }
    }
}

/// TLS transport negotiation mode. Plaintext connections are deliberately unsupported.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
pub enum TlsMode {
    #[default]
    ImplicitTls,
    StartTls,
}

/// Account authentication method.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
pub enum AuthMode {
    OAuth2Pkce,
    #[default]
    AppPassword,
    CustomImapSmtp,
    JmapToken,
    ApiKey,
}

/// Static configuration defaults for a mail provider.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct ProviderPreset {
    pub provider: MailProvider,
    pub display_name: String,
    pub imap_host: String,
    pub imap_port: u16,
    pub imap_tls: TlsMode,
    pub smtp_host: String,
    pub smtp_port: u16,
    pub smtp_tls: TlsMode,
    pub default_auth_mode: AuthMode,
    pub supported_auth_modes: Vec<AuthMode>,
    pub auto_saves_sent: bool,
    pub supports_gmail_extensions: bool,
    pub supports_graph_fallback: bool,
    pub supports_jmap_aliases: bool,
    pub app_password_help_url: Option<String>,
}

/// Per-account new-mail notification preference.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
pub enum AccountNotificationMode {
    #[default]
    All,
    Important,
    Off,
}

/// Live synchronization status for an account.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
pub enum SyncStatus {
    #[default]
    Idle,
    Syncing,
    Offline,
    AuthError,
    Error,
}

/// Synchronized state metadata for an account.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct AccountSyncState {
    pub status: SyncStatus,
    #[ts(type = "number | null")]
    pub last_sync_at: Option<TimestampMs>,
    pub last_error: Option<String>,
    #[ts(type = "number")]
    pub messages_synced: u64,
    pub is_initial_sync: bool,
    #[ts(type = "number | null")]
    pub backoff_until: Option<TimestampMs>,
}

/// Additional sending identity/alias attached to an account.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct AccountAlias {
    pub id: String,
    pub account_id: AccountId,
    pub email: String,
    pub display_name: String,
    pub custom_smtp_host: Option<String>,
    pub custom_smtp_port: Option<u16>,
    pub custom_smtp_tls: Option<TlsMode>,
    pub custom_smtp_username: Option<String>,
    pub has_custom_smtp_password: bool,
    pub signature_id: Option<SignatureId>,
    pub is_wildcard_domain: bool,
    pub from_fastmail_jmap: bool,
}

/// Persisted mail account configuration (secrets are NEVER stored here; see `SecretVault`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct MailAccount {
    pub id: AccountId,
    pub provider: MailProvider,
    pub auth_mode: AuthMode,
    pub email: String,
    pub display_name: String,
    pub account_name: String,
    pub username: String,
    pub imap_host: String,
    pub imap_port: u16,
    pub imap_tls: TlsMode,
    pub smtp_host: String,
    pub smtp_port: u16,
    pub smtp_tls: TlsMode,
    pub use_graph: bool,
    pub oauth_client_id_override: Option<String>,
    pub oauth_tenant_id_override: Option<String>,
    pub color_index: u8,
    pub avatar_url: Option<String>,
    pub enabled: bool,
    pub sort_order: i32,
    pub workspace_ids: Vec<WorkspaceId>,
    pub signature_id: Option<SignatureId>,
    pub reply_signature_id: Option<SignatureId>,
    pub default_alias_id: Option<String>,
    pub aliases: Vec<AccountAlias>,
    pub default_calendar_id: Option<CalendarId>,
    pub notification_mode: AccountNotificationMode,
    pub unread_count: u32,
    pub sync_state: AccountSyncState,
    #[ts(type = "number")]
    pub created_at: TimestampMs,
}
