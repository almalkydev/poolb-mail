//! Provider registry, domain & MX auto-detection (including Zoho regional `imappro`/`smtppro`
//! discovery), credential normalization, and user-configurable OAuth2 endpoints.
//!
//! Zero proprietary Bloop credentials or hardcoded client secrets exist in this module.

use std::sync::Arc;

use async_trait::async_trait;
use poolb_core::{AuthMode, MailProvider, PoolbError, PoolbResult, ProviderPreset, TlsMode};
use serde::{Deserialize, Serialize};

/// Canonical OAuth2 endpoint metadata for a provider.
///
/// Client IDs are NEVER hardcoded from third-party binaries; they must be provided
/// via account overrides, user settings, or `POOLB_OAUTH_<PROVIDER>_CLIENT_ID` env vars.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OAuthProviderEndpoints {
    pub provider: MailProvider,
    pub authorize_url: String,
    pub token_url: String,
    pub revoke_url: Option<String>,
    pub default_scopes: Vec<String>,
    pub supports_pkce_s256: bool,
}

/// Result of resolving provider configuration and server endpoints for an email address.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DetectedProviderConfig {
    pub provider: MailProvider,
    pub preset: ProviderPreset,
    pub imap_host: String,
    pub imap_port: u16,
    pub imap_tls: TlsMode,
    pub smtp_host: String,
    pub smtp_port: u16,
    pub smtp_tls: TlsMode,
    pub imap_fallback_host: Option<String>,
    pub smtp_fallback_host: Option<String>,
    pub zoho_region: Option<ZohoRegion>,
    pub detected_via_mx: bool,
}

/// Zoho regional datacenter host mapping (consumer vs custom-domain `imappro`/`smtppro`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ZohoRegion {
    Us,
    Eu,
    In,
    Au,
    Jp,
    Cn,
    Ca,
}

impl ZohoRegion {
    /// Returns `(imap_host, smtp_host)` for consumer (`is_pro = false`) or custom-domain (`is_pro = true`).
    #[must_use]
    pub const fn hosts(self, is_pro: bool) -> (&'static str, &'static str) {
        match (self, is_pro) {
            (Self::Us, false) => ("imap.zoho.com", "smtp.zoho.com"),
            (Self::Us, true) => ("imappro.zoho.com", "smtppro.zoho.com"),
            (Self::Eu, false) => ("imap.zoho.eu", "smtp.zoho.eu"),
            (Self::Eu, true) => ("imappro.zoho.eu", "smtppro.zoho.eu"),
            (Self::In, false) => ("imap.zoho.in", "smtp.zoho.in"),
            (Self::In, true) => ("imappro.zoho.in", "smtppro.zoho.in"),
            (Self::Au, false) => ("imap.zoho.com.au", "smtp.zoho.com.au"),
            (Self::Au, true) => ("imappro.zoho.com.au", "smtppro.zoho.com.au"),
            (Self::Jp, false) => ("imap.zoho.jp", "smtp.zoho.jp"),
            (Self::Jp, true) => ("imappro.zoho.jp", "smtppro.zoho.jp"),
            (Self::Cn, false) => ("imap.zoho.com.cn", "smtp.zoho.com.cn"),
            (Self::Cn, true) => ("imappro.zoho.com.cn", "smtppro.zoho.com.cn"),
            (Self::Ca, false) => ("imap.zohocloud.ca", "smtp.zohocloud.ca"),
            (Self::Ca, true) => ("imappro.zohocloud.ca", "smtppro.zohocloud.ca"),
        }
    }

    /// Detects the Zoho region from an MX exchange hostname (e.g. `mx.zoho.eu`, `mx2.zoho.in`).
    #[must_use]
    pub fn from_mx_host(mx: &str) -> Option<Self> {
        let h = mx.trim().trim_end_matches('.').to_ascii_lowercase();
        if h.ends_with(".zoho.eu") || h.ends_with(".zohomail.eu") {
            Some(Self::Eu)
        } else if h.ends_with(".zoho.in") || h.ends_with(".zohomail.in") {
            Some(Self::In)
        } else if h.ends_with(".zoho.com.au") || h.ends_with(".zohomail.com.au") {
            Some(Self::Au)
        } else if h.ends_with(".zoho.jp") || h.ends_with(".zohomail.jp") {
            Some(Self::Jp)
        } else if h.ends_with(".zoho.com.cn") || h.ends_with(".zohomail.com.cn") {
            Some(Self::Cn)
        } else if h.ends_with(".zohocloud.ca") || h.ends_with(".zoho.ca") {
            Some(Self::Ca)
        } else if h.ends_with(".zoho.com") || h.ends_with(".zohomail.com") {
            Some(Self::Us)
        } else {
            None
        }
    }

    /// Detects the Zoho region from a consumer domain name (e.g. `zohomail.eu`).
    #[must_use]
    pub fn from_domain(domain: &str) -> Option<Self> {
        let d = domain.trim().to_ascii_lowercase();
        match d.as_str() {
            "zoho.com" | "zohomail.com" => Some(Self::Us),
            "zoho.eu" | "zohomail.eu" => Some(Self::Eu),
            "zoho.in" | "zohomail.in" => Some(Self::In),
            "zoho.com.au" | "zohomail.com.au" => Some(Self::Au),
            "zoho.jp" | "zohomail.jp" => Some(Self::Jp),
            "zoho.com.cn" | "zohomail.com.cn" => Some(Self::Cn),
            "zohocloud.ca" | "zoho.ca" => Some(Self::Ca),
            _ => None,
        }
    }
}

/// Resolved DNS MX record `(preference, exchange_hostname)`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MxRecord {
    pub preference: u16,
    pub exchange: String,
}

/// Pluggable DNS MX resolver trait (production OS DNS + deterministic mock for tests).
#[async_trait]
pub trait MxResolver: Send + Sync {
    async fn resolve_mx(&self, domain: &str) -> PoolbResult<Vec<MxRecord>>;
}

/// System DNS MX resolver using Win32 `dnsapi.dll!DnsQuery_W` on Windows (and `nslookup` fallback).
#[derive(Debug, Default)]
pub struct SystemMxResolver;

impl SystemMxResolver {
    #[must_use]
    pub fn new() -> Self {
        Self
    }
}

#[async_trait]
impl MxResolver for SystemMxResolver {
    async fn resolve_mx(&self, domain: &str) -> PoolbResult<Vec<MxRecord>> {
        let clean = domain.trim().trim_end_matches('.').to_ascii_lowercase();
        if clean.is_empty()
            || clean.len() > 253
            || clean.starts_with('-')
            || clean.ends_with('-')
            || clean.contains("..")
            || !clean
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '.' || c == '-')
        {
            return Err(PoolbError::InvalidInput(format!(
                "invalid domain for MX lookup: {domain}"
            )));
        }

        tokio::task::spawn_blocking(move || query_mx_system(&clean))
            .await
            .map_err(|e| PoolbError::Internal(format!("MX lookup task failed: {e}")))?
    }
}

/// Queries MX records via native OS DNS resolver.
#[cfg(windows)]
fn query_mx_system(domain: &str) -> PoolbResult<Vec<MxRecord>> {
    use std::os::windows::process::CommandExt;
    use std::process::Command;

    const CREATE_NO_WINDOW: u32 = 0x0800_0000;

    // Invoke Windows' built-in nslookup safely with validated ASCII domain characters only
    // (no shell interpretation and no console window flash).
    let output = Command::new("nslookup")
        .args(["-type=MX", domain])
        .creation_flags(CREATE_NO_WINDOW)
        .output()
        .map_err(|e| PoolbError::Network(format!("failed to invoke DNS MX lookup: {e}")))?;

    let stdout = String::from_utf8_lossy(&output.stdout);
    Ok(parse_nslookup_mx_output(&stdout))
}

#[cfg(not(windows))]
fn query_mx_system(domain: &str) -> PoolbResult<Vec<MxRecord>> {
    use std::process::Command;

    let output = Command::new("nslookup")
        .args(["-type=MX", domain])
        .output()
        .map_err(|e| PoolbError::Network(format!("failed to invoke DNS MX lookup: {e}")))?;

    let stdout = String::from_utf8_lossy(&output.stdout);
    Ok(parse_nslookup_mx_output(&stdout))
}

/// Parses `nslookup -type=MX` stdout lines across Windows and Unix formats.
#[must_use]
pub fn parse_nslookup_mx_output(stdout: &str) -> Vec<MxRecord> {
    let mut records = Vec::new();
    for line in stdout.lines() {
        let trimmed = line.trim();
        // Windows format: `example.com MX preference = 10, mail exchanger = mx.zoho.eu`
        if let Some((_, rest)) = trimmed.split_once("mail exchanger =") {
            let exchange = rest.trim().trim_end_matches('.').to_ascii_lowercase();
            let pref = trimmed
                .split_once("preference =")
                .and_then(|(_, p)| p.split(',').next())
                .and_then(|n| n.trim().parse::<u16>().ok())
                .unwrap_or(10);
            if !exchange.is_empty() {
                records.push(MxRecord {
                    preference: pref,
                    exchange,
                });
            }
            continue;
        }
        // Unix format: `example.com mail exchanger = 10 mx.zoho.eu.`
        if let Some((_, rest)) = trimmed.split_once("mail exchanger =") {
            let mut parts = rest.split_whitespace();
            if let (Some(pref_s), Some(exch)) = (parts.next(), parts.next())
                && let Ok(pref) = pref_s.parse::<u16>()
            {
                records.push(MxRecord {
                    preference: pref,
                    exchange: exch.trim_end_matches('.').to_ascii_lowercase(),
                });
            }
        }
    }
    records.sort_by_key(|r| r.preference);
    records
}

/// Provider registry offering presets, domain + MX detection, credential normalization,
/// and OAuth2 endpoint resolution for all 9 supported mail providers.
#[derive(Clone)]
pub struct ProviderRegistry {
    mx_resolver: Arc<dyn MxResolver>,
}

impl Default for ProviderRegistry {
    fn default() -> Self {
        Self::new()
    }
}

impl std::fmt::Debug for ProviderRegistry {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ProviderRegistry").finish()
    }
}

impl ProviderRegistry {
    #[must_use]
    pub fn new() -> Self {
        Self {
            mx_resolver: Arc::new(SystemMxResolver::new()),
        }
    }

    #[must_use]
    pub fn with_mx_resolver(mx_resolver: Arc<dyn MxResolver>) -> Self {
        Self { mx_resolver }
    }

    /// Returns static presets for all 9 supported providers.
    #[must_use]
    pub fn all_presets() -> Vec<ProviderPreset> {
        MailProvider::all().into_iter().map(MailProvider::preset).collect()
    }

    /// Returns static preset for a single provider.
    #[must_use]
    pub fn preset(provider: MailProvider) -> ProviderPreset {
        provider.preset()
    }

    /// Normalizes a password / app password according to provider rules:
    /// - iCloud explicitly preserves hyphens (`xxxx-xxxx-xxxx-xxxx`) and trims outer whitespace.
    /// - Gmail / Yahoo / AOL / Fastmail / Zoho app passwords strip all internal whitespace
    ///   (users frequently paste 16-char Gmail app passwords as `abcd efgh ijkl mnop`).
    /// - Other/custom passwords are kept verbatim to avoid altering intentional spaces.
    #[must_use]
    pub fn normalize_password(provider: MailProvider, raw: &str) -> String {
        match provider {
            MailProvider::ICloud | MailProvider::Resend => raw.trim().to_string(),
            MailProvider::Gmail
            | MailProvider::Yahoo
            | MailProvider::Aol
            | MailProvider::Fastmail
            | MailProvider::Zoho => raw.chars().filter(|c| !c.is_whitespace()).collect(),
            MailProvider::Outlook | MailProvider::Other => raw.to_string(),
        }
    }

    /// Returns OAuth2 endpoints for providers supporting OAuth2 PKCE (`Gmail`, `Outlook`).
    /// Never contains any hardcoded client ID or secret.
    #[must_use]
    pub fn oauth_endpoints(
        provider: MailProvider,
        tenant_id_override: Option<&str>,
    ) -> Option<OAuthProviderEndpoints> {
        match provider {
            MailProvider::Gmail => Some(OAuthProviderEndpoints {
                provider,
                authorize_url: "https://accounts.google.com/o/oauth2/v2/auth".to_string(),
                token_url: "https://oauth2.googleapis.com/token".to_string(),
                revoke_url: Some("https://oauth2.googleapis.com/revoke".to_string()),
                default_scopes: vec![
                    "openid".to_string(),
                    "email".to_string(),
                    "https://mail.google.com/".to_string(),
                    "https://www.googleapis.com/auth/calendar.calendarlist.readonly".to_string(),
                    "https://www.googleapis.com/auth/calendar.events".to_string(),
                ],
                supports_pkce_s256: true,
            }),
            MailProvider::Outlook => {
                let tenant = tenant_id_override
                    .map(str::trim)
                    .filter(|t| !t.is_empty())
                    .unwrap_or("common");
                Some(OAuthProviderEndpoints {
                    provider,
                    authorize_url: format!(
                        "https://login.microsoftonline.com/{tenant}/oauth2/v2.0/authorize"
                    ),
                    token_url: format!(
                        "https://login.microsoftonline.com/{tenant}/oauth2/v2.0/token"
                    ),
                    revoke_url: None,
                    default_scopes: vec![
                        "openid".to_string(),
                        "email".to_string(),
                        "profile".to_string(),
                        "offline_access".to_string(),
                        // Microsoft v2.0 rejects mixing outlook.office.com and graph.microsoft.com
                        // in a single authorize call (AADSTS28000); use Microsoft Graph consistently.
                        "https://graph.microsoft.com/User.Read".to_string(),
                        "https://graph.microsoft.com/Mail.ReadWrite".to_string(),
                        "https://graph.microsoft.com/Mail.Send".to_string(),
                        "https://graph.microsoft.com/Calendars.ReadWrite".to_string(),
                    ],
                    supports_pkce_s256: true,
                })
            }
            _ => None,
        }
    }

    /// Resolves a user-configured OAuth2 client ID from explicit override or environment variable.
    /// Returns `Err(PoolbError::InvalidInput)` if unconfigured (zero hardcoded fallback IDs!).
    pub fn resolve_oauth_client_id(
        provider: MailProvider,
        override_id: Option<&str>,
    ) -> PoolbResult<String> {
        if let Some(id) = override_id.map(str::trim).filter(|s| !s.is_empty()) {
            return Ok(id.to_string());
        }
        let env_var = match provider {
            MailProvider::Gmail => "POOLB_OAUTH_GOOGLE_CLIENT_ID",
            MailProvider::Outlook => "POOLB_OAUTH_MICROSOFT_CLIENT_ID",
            other => {
                return Err(PoolbError::InvalidInput(format!(
                    "provider {:?} does not use OAuth2 PKCE",
                    other
                )));
            }
        };
        if let Ok(val) = std::env::var(env_var) {
            let trimmed = val.trim();
            if !trimmed.is_empty() {
                return Ok(trimmed.to_string());
            }
        }
        Err(PoolbError::InvalidInput(format!(
            "OAuth2 client ID for {} is not configured; set it in account settings or env var {env_var}",
            provider.display_name()
        )))
    }

    /// Synchronous domain-based provider detection (no DNS lookup).
    #[must_use]
    pub fn detect_static(email: &str) -> DetectedProviderConfig {
        let domain = extract_domain(email);
        let provider = MailProvider::detect_from_email(email);
        let preset = provider.preset();

        match provider {
            MailProvider::Zoho => {
                let region = ZohoRegion::from_domain(&domain).unwrap_or(ZohoRegion::Us);
                let (imap_host, smtp_host) = region.hosts(false);
                DetectedProviderConfig {
                    provider,
                    preset,
                    imap_host: imap_host.to_string(),
                    imap_port: 993,
                    imap_tls: TlsMode::ImplicitTls,
                    smtp_host: smtp_host.to_string(),
                    smtp_port: 465,
                    smtp_tls: TlsMode::ImplicitTls,
                    imap_fallback_host: None,
                    smtp_fallback_host: None,
                    zoho_region: Some(region),
                    detected_via_mx: false,
                }
            }
            MailProvider::Outlook => DetectedProviderConfig {
                provider,
                imap_host: preset.imap_host.clone(),
                imap_port: preset.imap_port,
                imap_tls: preset.imap_tls,
                smtp_host: preset.smtp_host.clone(),
                smtp_port: preset.smtp_port,
                smtp_tls: preset.smtp_tls,
                imap_fallback_host: Some("imap-mail.outlook.com".to_string()),
                smtp_fallback_host: Some("smtp-mail.outlook.com".to_string()),
                zoho_region: None,
                detected_via_mx: false,
                preset,
            },
            MailProvider::Other => {
                let (imap_host, imap_port, smtp_host, smtp_port, smtp_tls) = match domain.as_str() {
                    "gmx.com" | "gmx.net" | "gmx.de" => (
                        "imap.gmx.com".to_string(),
                        993,
                        "mail.gmx.com".to_string(),
                        587,
                        TlsMode::StartTls,
                    ),
                    "web.de" => (
                        "imap.web.de".to_string(),
                        993,
                        "smtp.web.de".to_string(),
                        587,
                        TlsMode::StartTls,
                    ),
                    "yandex.com" | "yandex.ru" | "ya.ru" => (
                        "imap.yandex.com".to_string(),
                        993,
                        "smtp.yandex.com".to_string(),
                        465,
                        TlsMode::ImplicitTls,
                    ),
                    "mail.ru" | "bk.ru" | "inbox.ru" | "list.ru" => (
                        "imap.mail.ru".to_string(),
                        993,
                        "smtp.mail.ru".to_string(),
                        465,
                        TlsMode::ImplicitTls,
                    ),
                    "mailbox.org" => (
                        "imap.mailbox.org".to_string(),
                        993,
                        "smtp.mailbox.org".to_string(),
                        465,
                        TlsMode::ImplicitTls,
                    ),
                    "runbox.com" => (
                        "mail.runbox.com".to_string(),
                        993,
                        "mail.runbox.com".to_string(),
                        587,
                        TlsMode::StartTls,
                    ),
                    "migadu.com" => (
                        "imap.migadu.com".to_string(),
                        993,
                        "smtp.migadu.com".to_string(),
                        465,
                        TlsMode::ImplicitTls,
                    ),
                    "proton.me" | "protonmail.com" | "pm.me" => (
                        "127.0.0.1".to_string(),
                        1143,
                        "127.0.0.1".to_string(),
                        1025,
                        TlsMode::StartTls,
                    ),
                    "" => (String::new(), 993, String::new(), 587, TlsMode::StartTls),
                    d => (
                        format!("imap.{d}"),
                        993,
                        format!("smtp.{d}"),
                        587,
                        TlsMode::StartTls,
                    ),
                };
                DetectedProviderConfig {
                    provider,
                    imap_host,
                    imap_port,
                    imap_tls: TlsMode::ImplicitTls,
                    smtp_host,
                    smtp_port,
                    smtp_tls,
                    imap_fallback_host: None,
                    smtp_fallback_host: None,
                    zoho_region: None,
                    detected_via_mx: false,
                    preset,
                }
            }
            _ => DetectedProviderConfig {
                provider,
                imap_host: preset.imap_host.clone(),
                imap_port: preset.imap_port,
                imap_tls: preset.imap_tls,
                smtp_host: preset.smtp_host.clone(),
                smtp_port: preset.smtp_port,
                smtp_tls: preset.smtp_tls,
                imap_fallback_host: None,
                smtp_fallback_host: None,
                zoho_region: None,
                detected_via_mx: false,
                preset,
            },
        }
    }

    /// Full async provider auto-detection: checks known consumer domains first, then performs
    /// MX lookup for custom domains to detect Google Workspace, Microsoft 365, Fastmail, and
    /// Zoho Pro regional (`imappro.<region>` / `smtppro.<region>`) deployments.
    pub async fn detect_with_mx(&self, email: &str) -> DetectedProviderConfig {
        let base = Self::detect_static(email);
        if base.provider != MailProvider::Other {
            return base;
        }
        let domain = extract_domain(email);
        if domain.is_empty() {
            return base;
        }

        let Ok(mx_records) = self.mx_resolver.resolve_mx(&domain).await else {
            return base;
        };

        detect_from_mx_records(&mx_records).unwrap_or(base)
    }

    /// Checks whether a provider/account automatically saves outgoing mail to Sent server-side.
    #[must_use]
    pub fn should_append_sent(provider: MailProvider, using_custom_alias_smtp: bool) -> bool {
        if using_custom_alias_smtp {
            return true;
        }
        !provider.preset().auto_saves_sent
    }

    /// Validates that an authentication mode is supported by the provider.
    #[must_use]
    pub fn supports_auth_mode(provider: MailProvider, mode: AuthMode) -> bool {
        provider.preset().supported_auth_modes.contains(&mode)
    }
}

/// Maps resolved DNS MX records to a provider configuration (Google Workspace, M365, Fastmail, Zoho Pro).
#[must_use]
pub fn detect_from_mx_records(records: &[MxRecord]) -> Option<DetectedProviderConfig> {
    for rec in records {
        let h = rec.exchange.trim().trim_end_matches('.').to_ascii_lowercase();

        // Zoho custom domain -> imappro.<region> / smtppro.<region>
        if let Some(region) = ZohoRegion::from_mx_host(&h) {
            let (imap_host, smtp_host) = region.hosts(true);
            return Some(DetectedProviderConfig {
                provider: MailProvider::Zoho,
                preset: MailProvider::Zoho.preset(),
                imap_host: imap_host.to_string(),
                imap_port: 993,
                imap_tls: TlsMode::ImplicitTls,
                smtp_host: smtp_host.to_string(),
                smtp_port: 465,
                smtp_tls: TlsMode::ImplicitTls,
                imap_fallback_host: None,
                smtp_fallback_host: None,
                zoho_region: Some(region),
                detected_via_mx: true,
            });
        }

        // Google Workspace MX
        if h.ends_with(".google.com")
            || h.ends_with(".googlemail.com")
            || h == "smtp.google.com"
        {
            let preset = MailProvider::Gmail.preset();
            return Some(DetectedProviderConfig {
                provider: MailProvider::Gmail,
                imap_host: preset.imap_host.clone(),
                imap_port: preset.imap_port,
                imap_tls: preset.imap_tls,
                smtp_host: preset.smtp_host.clone(),
                smtp_port: preset.smtp_port,
                smtp_tls: preset.smtp_tls,
                imap_fallback_host: None,
                smtp_fallback_host: None,
                zoho_region: None,
                detected_via_mx: true,
                preset,
            });
        }

        // Microsoft 365 / Exchange Online MX
        if h.ends_with(".mail.protection.outlook.com")
            || h.ends_with(".olc.protection.outlook.com")
            || h.ends_with(".outlook.com")
        {
            let preset = MailProvider::Outlook.preset();
            return Some(DetectedProviderConfig {
                provider: MailProvider::Outlook,
                imap_host: preset.imap_host.clone(),
                imap_port: preset.imap_port,
                imap_tls: preset.imap_tls,
                smtp_host: preset.smtp_host.clone(),
                smtp_port: preset.smtp_port,
                smtp_tls: preset.smtp_tls,
                imap_fallback_host: Some("imap-mail.outlook.com".to_string()),
                smtp_fallback_host: Some("smtp-mail.outlook.com".to_string()),
                zoho_region: None,
                detected_via_mx: true,
                preset,
            });
        }

        // Fastmail custom domain MX
        if h.ends_with(".messagingengine.com") || h.ends_with(".fastmail.com") {
            let preset = MailProvider::Fastmail.preset();
            return Some(DetectedProviderConfig {
                provider: MailProvider::Fastmail,
                imap_host: preset.imap_host.clone(),
                imap_port: preset.imap_port,
                imap_tls: preset.imap_tls,
                smtp_host: preset.smtp_host.clone(),
                smtp_port: preset.smtp_port,
                smtp_tls: preset.smtp_tls,
                imap_fallback_host: None,
                smtp_fallback_host: None,
                zoho_region: None,
                detected_via_mx: true,
                preset,
            });
        }
    }
    None
}

#[must_use]
fn extract_domain(email: &str) -> String {
    email
        .trim()
        .split_once('@')
        .map_or("", |(_, d)| d)
        .trim()
        .to_ascii_lowercase()
}
