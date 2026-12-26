//! GitHub Releases auto-updater with strict host allowlisting, redirect re-validation,
//! SemVer 2.0.0 comparison, streaming SHA-256 verification (`ring`), and optional Ed25519
//! manifest signature verification.
//!
//! No external update server is required: Poolb Mail checks `latest.json` and the GitHub
//! Releases API for `almalkydev/poolb-mail` over `rustls` (`ring`) + OS certificate store.

use std::cmp::Ordering;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::Duration;

use base64::Engine as _;
use futures_util::StreamExt;
use poolb_core::UpdateChannel;
use reqwest::header::{ACCEPT, LOCATION};
use reqwest::redirect::Policy;
use reqwest::{Client, StatusCode};
use ring::digest::{Context as DigestContext, SHA256};
use ring::signature::{ED25519, UnparsedPublicKey};
use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Emitter};
use url::Url;

/// Canonical GitHub repository hosting releases and update manifests.
pub const GITHUB_REPO: &str = "almalkydev/poolb-mail";
/// Static manifest URL for the latest stable GitHub Release.
pub const LATEST_MANIFEST_URL: &str =
    "https://github.com/almalkydev/poolb-mail/releases/latest/download/latest.json";
/// GitHub REST API endpoint for the latest stable release.
pub const GITHUB_API_LATEST_URL: &str =
    "https://api.github.com/repos/almalkydev/poolb-mail/releases/latest";
/// GitHub REST API endpoint listing recent releases (including prereleases).
pub const GITHUB_API_RELEASES_URL: &str =
    "https://api.github.com/repos/almalkydev/poolb-mail/releases?per_page=10";
/// Tauri event emitted while downloading, verifying, and launching an installer.
pub const UPDATE_PROGRESS_EVENT: &str = "poolb:update-progress";

/// Optional build-time Ed25519 public key (base64 or hex, 32 raw bytes) for signed manifests.
const EMBEDDED_UPDATE_PUBKEY: Option<&str> = option_env!("POOLB_UPDATE_PUBKEY");

const MAX_REDIRECT_HOPS: usize = 5;
const MAX_INSTALLER_BYTES: u64 = 512 * 1024 * 1024;
const MAX_METADATA_BYTES: usize = 2 * 1024 * 1024;
const CHECK_TIMEOUT: Duration = Duration::from_secs(12);
const DOWNLOAD_TIMEOUT: Duration = Duration::from_secs(300);

// ---------------------------------------------------------------------------
// Frozen IPC DTOs
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum UpdateCheckStatus {
    #[default]
    UpToDate,
    UpdateAvailable,
    Error,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum VerifiedSource {
    SignedManifest,
    GithubSha256,
    GithubUnsigned,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UpdateCheckResult {
    pub status: UpdateCheckStatus,
    pub current_version: String,
    pub latest_version: Option<String>,
    pub channel: UpdateChannel,
    pub release_name: Option<String>,
    pub release_notes: Option<String>,
    pub release_url: Option<String>,
    pub published_at: Option<String>,
    pub asset_name: Option<String>,
    pub asset_size: Option<u64>,
    pub download_url: Option<String>,
    pub sha256: Option<String>,
    pub verified_source: Option<VerifiedSource>,
    pub checked_at: String,
    pub error: Option<String>,
    pub repo: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum UpdateProgressStage {
    Downloading,
    Verifying,
    Launching,
    Error,
    Done,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UpdateProgressEvent {
    pub stage: UpdateProgressStage,
    pub downloaded_bytes: u64,
    pub total_bytes: Option<u64>,
    pub percent: f64,
    pub message: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UpdateDownloadInstallResult {
    pub started: bool,
    pub installer_path: String,
    pub verified_sha256: Option<String>,
    pub message: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UpdateStatusResponse {
    pub current_version: String,
    pub repo: String,
    pub last_check: Option<UpdateCheckResult>,
    pub auto_check: bool,
    pub channel: UpdateChannel,
}

// ---------------------------------------------------------------------------
// Shared Updater State
// ---------------------------------------------------------------------------

pub struct UpdaterState {
    current_version: String,
    last_check: Mutex<Option<UpdateCheckResult>>,
}

impl UpdaterState {
    #[must_use]
    pub fn new(current_version: impl Into<String>) -> Self {
        Self {
            current_version: current_version.into(),
            last_check: Mutex::new(None),
        }
    }

    #[must_use]
    pub fn current_version(&self) -> &str {
        &self.current_version
    }

    pub fn set_last_check(&self, result: UpdateCheckResult) {
        if let Ok(mut guard) = self.last_check.lock() {
            *guard = Some(result);
        }
    }

    #[must_use]
    pub fn last_check(&self) -> Option<UpdateCheckResult> {
        self.last_check.lock().ok().and_then(|g| g.clone())
    }

    #[must_use]
    pub fn status(&self, auto_check: bool, channel: UpdateChannel) -> UpdateStatusResponse {
        UpdateStatusResponse {
            current_version: self.current_version.clone(),
            repo: GITHUB_REPO.to_string(),
            last_check: self.last_check(),
            auto_check,
            channel,
        }
    }
}

// ---------------------------------------------------------------------------
// SemVer 2.0.0 Parser & Comparator
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq, Eq)]
enum PreIdent {
    Numeric(u64),
    Alpha(String),
}

impl Ord for PreIdent {
    fn cmp(&self, other: &Self) -> Ordering {
        match (self, other) {
            (Self::Numeric(a), Self::Numeric(b)) => a.cmp(b),
            // SemVer 2.0.0: numeric identifiers always have lower precedence than non-numeric.
            (Self::Numeric(_), Self::Alpha(_)) => Ordering::Less,
            (Self::Alpha(_), Self::Numeric(_)) => Ordering::Greater,
            (Self::Alpha(a), Self::Alpha(b)) => a.cmp(b),
        }
    }
}

impl PartialOrd for PreIdent {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SemVer {
    pub major: u64,
    pub minor: u64,
    pub patch: u64,
    pre: Vec<PreIdent>,
}

impl SemVer {
    pub fn parse(raw: &str) -> Result<Self, String> {
        let trimmed = raw.trim();
        let stripped = trimmed
            .strip_prefix('v')
            .or_else(|| trimmed.strip_prefix('V'))
            .unwrap_or(trimmed);
        // Ignore build metadata (`+...`) per SemVer 2.0.0 precedence rules.
        let without_build = stripped.split('+').next().unwrap_or(stripped);
        let (core, pre_str) = match without_build.split_once('-') {
            Some((c, p)) => (c, Some(p)),
            None => (without_build, None),
        };
        let mut parts = core.split('.');
        let major = parse_numeric_part(parts.next(), "major", raw)?;
        let minor = parse_numeric_part(parts.next(), "minor", raw)?;
        let patch = parse_numeric_part(parts.next(), "patch", raw)?;
        if parts.next().is_some() {
            return Err(format!("invalid version '{raw}': expected major.minor.patch"));
        }

        let mut pre = Vec::new();
        if let Some(p) = pre_str {
            if p.is_empty() {
                return Err(format!("invalid version '{raw}': empty prerelease"));
            }
            for seg in p.split('.') {
                if seg.is_empty()
                    || !seg
                        .bytes()
                        .all(|b| b.is_ascii_alphanumeric() || b == b'-')
                {
                    return Err(format!(
                        "invalid prerelease identifier '{seg}' in version '{raw}'"
                    ));
                }
                if seg.bytes().all(|b| b.is_ascii_digit()) {
                    let n = seg
                        .parse::<u64>()
                        .map_err(|_| format!("numeric prerelease overflow in '{raw}'"))?;
                    pre.push(PreIdent::Numeric(n));
                } else {
                    pre.push(PreIdent::Alpha(seg.to_string()));
                }
            }
        }

        Ok(Self {
            major,
            minor,
            patch,
            pre,
        })
    }

    #[cfg(test)]
    #[must_use]
    pub fn is_prerelease(&self) -> bool {
        !self.pre.is_empty()
    }
}

fn parse_numeric_part(part: Option<&str>, label: &str, raw: &str) -> Result<u64, String> {
    let s = part.ok_or_else(|| format!("invalid version '{raw}': missing {label}"))?;
    if s.is_empty() || !s.bytes().all(|b| b.is_ascii_digit()) {
        return Err(format!("invalid {label} component '{s}' in version '{raw}'"));
    }
    s.parse::<u64>()
        .map_err(|_| format!("{label} component overflow in version '{raw}'"))
}

impl Ord for SemVer {
    fn cmp(&self, other: &Self) -> Ordering {
        (self.major, self.minor, self.patch)
            .cmp(&(other.major, other.minor, other.patch))
            .then_with(|| match (self.pre.is_empty(), other.pre.is_empty()) {
                (true, true) => Ordering::Equal,
                // Release > prerelease.
                (true, false) => Ordering::Greater,
                (false, true) => Ordering::Less,
                (false, false) => {
                    for (a, b) in self.pre.iter().zip(other.pre.iter()) {
                        let ord = a.cmp(b);
                        if ord != Ordering::Equal {
                            return ord;
                        }
                    }
                    self.pre.len().cmp(&other.pre.len())
                }
            })
    }
}

impl PartialOrd for SemVer {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

/// Returns `true` when `candidate` is strictly newer than `current` under SemVer 2.0.0.
pub fn is_newer_version(current: &str, candidate: &str) -> Result<bool, String> {
    Ok(SemVer::parse(candidate)? > SemVer::parse(current)?)
}

// ---------------------------------------------------------------------------
// Security Helpers: URL Allowlist, Filename Hygiene, SHA-256, Ed25519
// ---------------------------------------------------------------------------

/// Strictly validates a release binary download URL (anti-SSRF / anti-hijack).
///
/// Only HTTPS URLs (default port 443, no userinfo) targeting:
/// - `https://github.com/almalkydev/poolb-mail/...`
/// - `https://objects.githubusercontent.com/...`
/// - `https://release-assets.githubusercontent.com/...`
///
/// are accepted.
pub fn validate_update_download_url(raw: &str) -> Result<Url, String> {
    validate_url_with_hosts(raw, false)
}

fn validate_metadata_url(raw: &str) -> Result<Url, String> {
    validate_url_with_hosts(raw, true)
}

fn validate_url_with_hosts(raw: &str, allow_api: bool) -> Result<Url, String> {
    if raw.bytes().any(|b| b < 0x20 || b == 0x7f) {
        return Err("update URL contains control characters".to_string());
    }
    let parsed = Url::parse(raw.trim()).map_err(|e| format!("invalid update URL: {e}"))?;
    if parsed.scheme() != "https" {
        return Err("update URL must use HTTPS".to_string());
    }
    if !parsed.username().is_empty() || parsed.password().is_some() {
        return Err("update URL must not contain embedded credentials".to_string());
    }
    if parsed.port_or_known_default() != Some(443) {
        return Err("update URL must use standard HTTPS port 443".to_string());
    }
    let host = parsed
        .host_str()
        .ok_or_else(|| "update URL missing host".to_string())?
        .to_ascii_lowercase();
    let path = parsed.path();
    if path.contains('\\')
        || path.split('/').any(|seg| seg == "..")
        || path.contains("%2e%2e")
        || path.contains("%2E%2E")
    {
        return Err("update URL path traversal rejected".to_string());
    }

    let allowed = match host.as_str() {
        "github.com" => {
            let repo_prefix = format!("/{GITHUB_REPO}/");
            path.to_ascii_lowercase()
                .starts_with(&repo_prefix.to_ascii_lowercase())
        }
        "objects.githubusercontent.com"
        | "release-assets.githubusercontent.com"
        | "github-releases.githubusercontent.com" => {
            path.starts_with('/') && path.len() > 1
        }
        "api.github.com" if allow_api => {
            let api_prefix = format!("/repos/{GITHUB_REPO}/");
            path.to_ascii_lowercase()
                .starts_with(&api_prefix.to_ascii_lowercase())
        }
        _ => false,
    };
    if !allowed {
        return Err(format!("untrusted update host or path: {host}{path}"));
    }
    Ok(parsed)
}

/// Validates and returns a safe `.exe` installer filename with zero path traversal risk.
pub fn sanitize_asset_filename(raw: &str) -> Result<String, String> {
    if raw.is_empty() || raw.len() > 180 {
        return Err("installer filename must be 1..=180 bytes".to_string());
    }
    if raw.starts_with(' ')
        || raw.ends_with(' ')
        || raw.ends_with('.')
        || raw.contains(['/', '\\', ':', '*', '?', '"', '<', '>', '|'])
        || raw.bytes().any(|b| b < 0x20 || b == 0x7f)
        || raw.contains("..")
    {
        return Err(format!("unsafe installer filename rejected: '{raw}'"));
    }
    if !raw.to_ascii_lowercase().ends_with(".exe") {
        return Err(format!("installer filename must end with .exe: '{raw}'"));
    }
    let stem = raw.split('.').next().unwrap_or("").to_ascii_uppercase();
    let reserved = matches!(
        stem.as_str(),
        "CON"
            | "PRN"
            | "AUX"
            | "NUL"
            | "COM1"
            | "COM2"
            | "COM3"
            | "COM4"
            | "COM5"
            | "COM6"
            | "COM7"
            | "COM8"
            | "COM9"
            | "LPT1"
            | "LPT2"
            | "LPT3"
            | "LPT4"
            | "LPT5"
            | "LPT6"
            | "LPT7"
            | "LPT8"
            | "LPT9"
    );
    if reserved {
        return Err(format!("reserved Windows filename rejected: '{raw}'"));
    }
    Ok(raw.to_string())
}

/// Normalizes a SHA-256 hex digest (accepts optional `sha256:` prefix).
pub fn normalize_sha256(raw: &str) -> Result<String, String> {
    let trimmed = raw.trim();
    let body = trimmed
        .strip_prefix("sha256:")
        .or_else(|| trimmed.strip_prefix("SHA256:"))
        .unwrap_or(trimmed)
        .trim();
    if body.len() != 64 || !body.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err(format!("invalid SHA-256 digest '{raw}'"));
    }
    Ok(body.to_ascii_lowercase())
}

/// Computes lowercase hex SHA-256 of bytes using `ring`.
#[cfg(test)]
#[must_use]
pub fn sha256_hex(bytes: &[u8]) -> String {
    let mut ctx = DigestContext::new(&SHA256);
    ctx.update(bytes);
    hex::encode(ctx.finish().as_ref())
}

/// Canonical payload signed by optional Ed25519 release signing in CI.
#[must_use]
pub fn canonical_manifest_payload(version: &str, download_url: &str, sha256: &str) -> Vec<u8> {
    format!(
        "poolb-mail-update:v1\n{}\n{}\n{}",
        version.trim(),
        download_url.trim(),
        sha256.trim().to_ascii_lowercase()
    )
    .into_bytes()
}

fn decode_hex_or_base64(raw: &str) -> Result<Vec<u8>, String> {
    let cleaned = raw.trim();
    if cleaned.is_empty() {
        return Err("empty encoded key/signature".to_string());
    }
    if cleaned.len().is_multiple_of(2) && cleaned.bytes().all(|b| b.is_ascii_hexdigit()) {
        return hex::decode(cleaned).map_err(|e| format!("invalid hex encoding: {e}"));
    }
    base64::engine::general_purpose::STANDARD
        .decode(cleaned)
        .map_err(|e| format!("invalid base64 encoding: {e}"))
}

/// Verifies an Ed25519 signature over `payload` using `ring`.
/// Accepts either hex or standard base64 for both `pubkey` (32 bytes) and `signature` (64 bytes).
pub fn verify_ed25519_signature(
    pubkey_encoded: &str,
    payload: &[u8],
    signature_encoded: &str,
) -> Result<(), String> {
    let pubkey_bytes = decode_hex_or_base64(pubkey_encoded)?;
    if pubkey_bytes.len() != 32 {
        return Err(format!(
            "Ed25519 public key must be 32 bytes, got {}",
            pubkey_bytes.len()
        ));
    }
    let sig_bytes = decode_hex_or_base64(signature_encoded)?;
    if sig_bytes.len() != 64 {
        return Err(format!(
            "Ed25519 signature must be 64 bytes, got {}",
            sig_bytes.len()
        ));
    }
    let key = UnparsedPublicKey::new(&ED25519, &pubkey_bytes);
    key.verify(payload, &sig_bytes)
        .map_err(|_| "Ed25519 manifest signature verification failed".to_string())
}

// ---------------------------------------------------------------------------
// Manifest & GitHub API Parsing
// ---------------------------------------------------------------------------

#[derive(Debug, Deserialize)]
struct LatestManifest {
    version: String,
    #[serde(default)]
    notes: Option<String>,
    #[serde(default, alias = "pubDate")]
    pub_date: Option<String>,
    #[serde(default, alias = "releaseName")]
    release_name: Option<String>,
    #[serde(default, alias = "releaseUrl")]
    release_url: Option<String>,
    #[serde(default, alias = "assetName")]
    asset_name: Option<String>,
    #[serde(default, alias = "assetSize")]
    asset_size: Option<u64>,
    #[serde(default)]
    url: Option<String>,
    #[serde(default)]
    sha256: Option<String>,
    #[serde(default)]
    signature: Option<String>,
    #[serde(default)]
    platforms: std::collections::BTreeMap<String, ManifestPlatform>,
}

#[derive(Debug, Deserialize)]
struct ManifestPlatform {
    url: String,
    #[serde(default)]
    sha256: Option<String>,
    #[serde(default)]
    signature: Option<String>,
    #[serde(default, alias = "assetName")]
    asset_name: Option<String>,
    #[serde(default, alias = "assetSize")]
    asset_size: Option<u64>,
}

#[derive(Debug, Deserialize)]
struct GithubRelease {
    tag_name: String,
    #[serde(default)]
    name: Option<String>,
    #[serde(default)]
    body: Option<String>,
    #[serde(default)]
    html_url: Option<String>,
    #[serde(default)]
    published_at: Option<String>,
    #[serde(default)]
    draft: bool,
    #[serde(default)]
    prerelease: bool,
    #[serde(default)]
    assets: Vec<GithubAsset>,
}

#[derive(Debug, Clone, Deserialize)]
struct GithubAsset {
    name: String,
    #[serde(default)]
    size: u64,
    browser_download_url: String,
    #[serde(default)]
    digest: Option<String>,
}

fn select_windows_installer(assets: &[GithubAsset]) -> Option<&GithubAsset> {
    let mut best: Option<(u8, &GithubAsset)> = None;
    for asset in assets {
        let lower = asset.name.to_ascii_lowercase();
        if !lower.ends_with(".exe") {
            continue;
        }
        if lower == "poolb.exe" || lower.starts_with("poolb-cli") {
            continue;
        }
        let is_setup = lower.contains("setup") || lower.contains("installer") || lower.contains("nsis");
        let is_x64 = lower.contains("x64") || lower.contains("x86_64") || lower.contains("amd64");
        let is_other_arch = lower.contains("arm64") || lower.contains("aarch64") || lower.contains("x86") || lower.contains("i686");
        let score = if is_setup && is_x64 {
            4
        } else if is_setup && !is_other_arch {
            3
        } else if is_x64 {
            2
        } else if !is_other_arch {
            1
        } else {
            0
        };
        if best.is_none_or(|(best_score, _)| score > best_score) {
            best = Some((score, asset));
        }
    }
    best.map(|(_, a)| a)
}

fn parse_sha256_sums(text: &str, target_filename: &str) -> Option<String> {
    let wanted = target_filename.trim().to_ascii_lowercase();
    for line in text.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let mut parts = line.split_whitespace();
        let Some(hash) = parts.next() else {
            continue;
        };
        let Some(file_raw) = parts.next() else {
            continue;
        };
        let file = file_raw
            .trim_start_matches('*')
            .trim_start_matches("./")
            .rsplit(['/', '\\'])
            .next()
            .unwrap_or(file_raw)
            .to_ascii_lowercase();
        if file == wanted
            && let Ok(norm) = normalize_sha256(hash)
        {
            return Some(norm);
        }
    }
    None
}

fn build_http_client(timeout: Duration, current_version: &str) -> Result<Client, String> {
    let tls = poolb_mail::build_tls_config().map_err(|e| format!("TLS init failed: {e}"))?;
    Client::builder()
        .use_preconfigured_tls(tls)
        .redirect(Policy::none())
        .timeout(timeout)
        .user_agent(format!("PoolbMail/{current_version}"))
        .build()
        .map_err(|e| format!("HTTP client build failed: {e}"))
}

async fn get_following_validated_redirects(
    client: &Client,
    initial_url: &str,
    accept: &str,
    allow_api: bool,
) -> Result<reqwest::Response, String> {
    let mut url = if allow_api {
        validate_metadata_url(initial_url)?
    } else {
        validate_update_download_url(initial_url)?
    };
    for _ in 0..=MAX_REDIRECT_HOPS {
        let resp = client
            .get(url.clone())
            .header(ACCEPT, accept)
            .send()
            .await
            .map_err(|e| format!("network request failed: {e}"))?;
        if resp.status().is_redirection() {
            let loc = resp
                .headers()
                .get(LOCATION)
                .and_then(|v| v.to_str().ok())
                .ok_or_else(|| "redirect response missing Location header".to_string())?;
            let next = url
                .join(loc)
                .map_err(|e| format!("invalid redirect URL: {e}"))?;
            url = if allow_api {
                validate_metadata_url(next.as_str())?
            } else {
                validate_update_download_url(next.as_str())?
            };
            continue;
        }
        return Ok(resp);
    }
    Err("too many redirects while contacting GitHub Releases".to_string())
}

async fn read_body_limited(resp: reqwest::Response, max_bytes: usize) -> Result<Vec<u8>, String> {
    let mut stream = resp.bytes_stream();
    let mut out = Vec::new();
    while let Some(chunk) = stream.next().await {
        let bytes = chunk.map_err(|e| format!("failed reading response body: {e}"))?;
        if out.len().saturating_add(bytes.len()) > max_bytes {
            return Err("metadata response exceeded size limit".to_string());
        }
        out.extend_from_slice(&bytes);
    }
    Ok(out)
}

fn error_result(current_version: &str, channel: UpdateChannel, message: String) -> UpdateCheckResult {
    UpdateCheckResult {
        status: UpdateCheckStatus::Error,
        current_version: current_version.to_string(),
        latest_version: None,
        channel,
        release_name: None,
        release_notes: None,
        release_url: Some(format!("https://github.com/{GITHUB_REPO}/releases")),
        published_at: None,
        asset_name: None,
        asset_size: None,
        download_url: None,
        sha256: None,
        verified_source: None,
        checked_at: chrono::Utc::now().to_rfc3339(),
        error: Some(message),
        repo: GITHUB_REPO.to_string(),
    }
}

fn parse_manifest_result(
    current_version: &str,
    channel: UpdateChannel,
    manifest: LatestManifest,
    configured_pubkey: Option<&str>,
) -> Result<UpdateCheckResult, String> {
    let plat = manifest.platforms.get("windows-x86_64");
    let raw_url = plat
        .map(|p| p.url.as_str())
        .or(manifest.url.as_deref())
        .ok_or_else(|| "latest.json missing Windows download URL".to_string())?;
    let validated_url = validate_update_download_url(raw_url)?;

    let derived_asset_name = plat
        .and_then(|p| p.asset_name.as_deref())
        .or(manifest.asset_name.as_deref())
        .or_else(|| validated_url.path_segments().and_then(|mut s| s.next_back()))
        .ok_or_else(|| "latest.json missing installer asset name".to_string())?;
    let asset_name = sanitize_asset_filename(derived_asset_name)?;
    let asset_size = plat.and_then(|p| p.asset_size).or(manifest.asset_size);

    let sha256_raw = plat
        .and_then(|p| p.sha256.as_deref())
        .or(manifest.sha256.as_deref())
        .filter(|s| !s.trim().is_empty());
    let sha256 = match sha256_raw {
        Some(s) => Some(normalize_sha256(s)?),
        None => None,
    };

    let sig_raw = plat
        .and_then(|p| p.signature.as_deref())
        .or(manifest.signature.as_deref())
        .map(str::trim)
        .filter(|s| !s.is_empty());

    let verified_source = if let Some(pk) = configured_pubkey.map(str::trim).filter(|s| !s.is_empty()) {
        let hash = sha256
            .as_deref()
            .ok_or_else(|| "signed update policy requires sha256 in latest.json".to_string())?;
        let sig = sig_raw
            .ok_or_else(|| "signed update policy requires signature in latest.json".to_string())?;
        let payload = canonical_manifest_payload(&manifest.version, validated_url.as_str(), hash);
        verify_ed25519_signature(pk, &payload, sig)?;
        VerifiedSource::SignedManifest
    } else if sha256.is_some() {
        VerifiedSource::GithubSha256
    } else {
        VerifiedSource::GithubUnsigned
    };

    let is_newer = is_newer_version(current_version, &manifest.version)?;
    let clean_version = manifest
        .version
        .trim()
        .trim_start_matches(['v', 'V'])
        .to_string();

    Ok(UpdateCheckResult {
        status: if is_newer {
            UpdateCheckStatus::UpdateAvailable
        } else {
            UpdateCheckStatus::UpToDate
        },
        current_version: current_version.to_string(),
        latest_version: Some(clean_version.clone()),
        channel,
        release_name: manifest
            .release_name
            .or_else(|| Some(format!("Poolb Mail v{clean_version}"))),
        release_notes: manifest.notes,
        release_url: manifest.release_url.or_else(|| {
            Some(format!(
                "https://github.com/{GITHUB_REPO}/releases/tag/v{clean_version}"
            ))
        }),
        published_at: manifest.pub_date,
        asset_name: Some(asset_name),
        asset_size,
        download_url: Some(validated_url.to_string()),
        sha256,
        verified_source: Some(verified_source),
        checked_at: chrono::Utc::now().to_rfc3339(),
        error: None,
        repo: GITHUB_REPO.to_string(),
    })
}

async fn try_fetch_latest_manifest(
    client: &Client,
    current_version: &str,
    channel: UpdateChannel,
) -> Result<UpdateCheckResult, String> {
    let resp = get_following_validated_redirects(
        client,
        LATEST_MANIFEST_URL,
        "application/json",
        false,
    )
    .await?;
    if resp.status() != StatusCode::OK {
        return Err(format!("latest.json returned HTTP {}", resp.status().as_u16()));
    }
    let body = read_body_limited(resp, MAX_METADATA_BYTES).await?;
    let clean_body = body.strip_prefix(&[0xEF, 0xBB, 0xBF]).unwrap_or(&body);
    let manifest: LatestManifest =
        serde_json::from_slice(clean_body).map_err(|e| format!("invalid latest.json: {e}"))?;
    parse_manifest_result(current_version, channel, manifest, EMBEDDED_UPDATE_PUBKEY)
}

async fn resolve_github_release(
    client: &Client,
    current_version: &str,
    channel: UpdateChannel,
    release: GithubRelease,
) -> Result<UpdateCheckResult, String> {
    let latest_semver = SemVer::parse(&release.tag_name)?;
    let is_newer = latest_semver > SemVer::parse(current_version)?;
    let clean_version = release
        .tag_name
        .trim()
        .trim_start_matches(['v', 'V'])
        .to_string();

    let installer = select_windows_installer(&release.assets);
    let (asset_name, asset_size, download_url, mut sha256) = if let Some(asset) = installer {
        let safe_name = sanitize_asset_filename(&asset.name)?;
        let safe_url = validate_update_download_url(&asset.browser_download_url)?;
        let digest = asset
            .digest
            .as_deref()
            .and_then(|d| normalize_sha256(d).ok());
        (
            Some(safe_name),
            Some(asset.size),
            Some(safe_url.to_string()),
            digest,
        )
    } else {
        (None, None, None, None)
    };

    // Fallback: look up SHA256SUMS.txt / checksums.txt asset if GitHub API did not include digest.
    if sha256.is_none()
        && let Some(ref wanted_name) = asset_name
        && let Some(sums_asset) = release.assets.iter().find(|a| {
            let l = a.name.to_ascii_lowercase();
            l == "sha256sums.txt" || l == "sha256sums" || l == "checksums.txt"
        })
        && let Ok(resp) = get_following_validated_redirects(
            client,
            &sums_asset.browser_download_url,
            "text/plain",
            false,
        )
        .await
        && resp.status() == StatusCode::OK
        && let Ok(bytes) = read_body_limited(resp, 256 * 1024).await
        && let Ok(text) = std::str::from_utf8(&bytes)
    {
        sha256 = parse_sha256_sums(text, wanted_name);
    }

    let verified_source = if download_url.is_some() {
        Some(if sha256.is_some() {
            VerifiedSource::GithubSha256
        } else {
            VerifiedSource::GithubUnsigned
        })
    } else {
        None
    };

    let status = if is_newer && download_url.is_some() {
        UpdateCheckStatus::UpdateAvailable
    } else if is_newer {
        // Newer tag exists without a Windows .exe asset yet.
        return Ok(UpdateCheckResult {
            status: UpdateCheckStatus::Error,
            current_version: current_version.to_string(),
            latest_version: Some(clean_version),
            channel,
            release_name: release.name,
            release_notes: release.body,
            release_url: release.html_url,
            published_at: release.published_at,
            asset_name: None,
            asset_size: None,
            download_url: None,
            sha256: None,
            verified_source: None,
            checked_at: chrono::Utc::now().to_rfc3339(),
            error: Some("A newer release exists on GitHub, but no Windows .exe installer asset is attached yet.".to_string()),
            repo: GITHUB_REPO.to_string(),
        });
    } else {
        UpdateCheckStatus::UpToDate
    };

    Ok(UpdateCheckResult {
        status,
        current_version: current_version.to_string(),
        latest_version: Some(clean_version),
        channel,
        release_name: release.name,
        release_notes: release.body,
        release_url: release.html_url,
        published_at: release.published_at,
        asset_name,
        asset_size,
        download_url,
        sha256,
        verified_source,
        checked_at: chrono::Utc::now().to_rfc3339(),
        error: None,
        repo: GITHUB_REPO.to_string(),
    })
}

/// Checks GitHub Releases for a newer version of Poolb Mail and caches the result on `state`.
pub async fn check_for_updates(
    state: &UpdaterState,
    channel: UpdateChannel,
    include_prerelease: bool,
) -> UpdateCheckResult {
    let current = state.current_version().to_string();
    let wants_prerelease = include_prerelease || channel == UpdateChannel::Beta;
    let client = match build_http_client(CHECK_TIMEOUT, &current) {
        Ok(c) => c,
        Err(e) => {
            let res = error_result(&current, channel, e);
            state.set_last_check(res.clone());
            return res;
        }
    };

    // Stable channel tries the static latest.json manifest first (zero GitHub API rate limit!).
    if !wants_prerelease {
        match try_fetch_latest_manifest(&client, &current, channel).await {
            Ok(res) => {
                state.set_last_check(res.clone());
                return res;
            }
            Err(manifest_err) => {
                // Only abort immediately if a pinned Ed25519 signature check failed!
                if manifest_err.contains("signed update policy")
                    || manifest_err.contains("signature verification failed")
                {
                    let res = error_result(&current, channel, manifest_err);
                    state.set_last_check(res.clone());
                    return res;
                }
                tracing::debug!("latest.json unavailable, falling back to GitHub API: {manifest_err}");
            }
        }
    }

    let result = if wants_prerelease {
        check_via_releases_list(&client, &current, channel).await
    } else {
        check_via_latest_release(&client, &current, channel).await
    };

    let final_result = match result {
        Ok(res) => res,
        Err(msg) => error_result(&current, channel, msg),
    };
    state.set_last_check(final_result.clone());
    final_result
}

async fn check_via_latest_release(
    client: &Client,
    current: &str,
    channel: UpdateChannel,
) -> Result<UpdateCheckResult, String> {
    let resp = get_following_validated_redirects(
        client,
        GITHUB_API_LATEST_URL,
        "application/vnd.github+json",
        true,
    )
    .await?;
    match resp.status() {
        StatusCode::OK => {
            let body = read_body_limited(resp, MAX_METADATA_BYTES).await?;
            let release: GithubRelease = serde_json::from_slice(&body)
                .map_err(|e| format!("failed to parse GitHub release JSON: {e}"))?;
            resolve_github_release(client, current, channel, release).await
        }
        StatusCode::NOT_FOUND => Err(format!(
            "No published releases found yet on github.com/{GITHUB_REPO}. Push a v* tag to publish your first release."
        )),
        StatusCode::FORBIDDEN | StatusCode::TOO_MANY_REQUESTS => Err(
            "GitHub API rate limit reached. Try again later or publish latest.json in the release assets."
                .to_string(),
        ),
        code => Err(format!("GitHub Releases returned HTTP {}", code.as_u16())),
    }
}

async fn check_via_releases_list(
    client: &Client,
    current: &str,
    channel: UpdateChannel,
) -> Result<UpdateCheckResult, String> {
    let resp = get_following_validated_redirects(
        client,
        GITHUB_API_RELEASES_URL,
        "application/vnd.github+json",
        true,
    )
    .await?;
    match resp.status() {
        StatusCode::OK => {
            let body = read_body_limited(resp, MAX_METADATA_BYTES).await?;
            let releases: Vec<GithubRelease> = serde_json::from_slice(&body)
                .map_err(|e| format!("failed to parse GitHub releases JSON: {e}"))?;
            let best = releases
                .into_iter()
                .filter(|r| !r.draft)
                .filter_map(|r| SemVer::parse(&r.tag_name).ok().map(|v| (v, r)))
                .max_by(|(va, _), (vb, _)| va.cmp(vb))
                .map(|(_, r)| r);
            match best {
                Some(release) => {
                    let _ = release.prerelease;
                    resolve_github_release(client, current, channel, release).await
                }
                None => Err(format!(
                    "No published releases found yet on github.com/{GITHUB_REPO}."
                )),
            }
        }
        StatusCode::NOT_FOUND => Err(format!(
            "No published releases found yet on github.com/{GITHUB_REPO}. Push a v* tag to publish your first release."
        )),
        StatusCode::FORBIDDEN | StatusCode::TOO_MANY_REQUESTS => Err(
            "GitHub API rate limit reached. Try again shortly.".to_string(),
        ),
        code => Err(format!("GitHub Releases returned HTTP {}", code.as_u16())),
    }
}

// ---------------------------------------------------------------------------
// Download, SHA-256 Verification & Installer Launch
// ---------------------------------------------------------------------------

fn emit_progress(
    app: &AppHandle,
    stage: UpdateProgressStage,
    downloaded_bytes: u64,
    total_bytes: Option<u64>,
    percent: f64,
    message: impl Into<String>,
) {
    let _ = app.emit(
        UPDATE_PROGRESS_EVENT,
        UpdateProgressEvent {
            stage,
            downloaded_bytes,
            total_bytes,
            percent: percent.clamp(0.0, 100.0),
            message: message.into(),
        },
    );
}

fn update_temp_dir() -> PathBuf {
    std::env::temp_dir().join("poolb-mail-update")
}

/// Validates, streams, verifies SHA-256 via `ring`, and launches the Windows setup `.exe`.
pub async fn download_and_install(
    app: &AppHandle,
    current_version: &str,
    download_url: &str,
    asset_name: &str,
    expected_sha256: Option<&str>,
    silent: bool,
) -> Result<UpdateDownloadInstallResult, String> {
    let result = download_and_install_inner(
        app,
        current_version,
        download_url,
        asset_name,
        expected_sha256,
        silent,
    )
    .await;
    if let Err(ref msg) = result {
        emit_progress(app, UpdateProgressStage::Error, 0, None, 0.0, msg.clone());
    }
    result
}

async fn download_and_install_inner(
    app: &AppHandle,
    current_version: &str,
    download_url: &str,
    asset_name: &str,
    expected_sha256: Option<&str>,
    silent: bool,
) -> Result<UpdateDownloadInstallResult, String> {
    let validated_url = validate_update_download_url(download_url)?;
    let safe_name = sanitize_asset_filename(asset_name)?;
    let normalized_expected = match expected_sha256.map(str::trim).filter(|s| !s.is_empty()) {
        Some(raw) => Some(normalize_sha256(raw)?),
        None => None,
    };

    let dir = update_temp_dir();
    tokio::fs::create_dir_all(&dir)
        .await
        .map_err(|e| format!("failed to create temp update folder: {e}"))?;
    let final_path = dir.join(&safe_name);
    let part_path = dir.join(format!("{safe_name}.part"));
    if final_path.parent() != Some(dir.as_path()) || part_path.parent() != Some(dir.as_path()) {
        return Err("installer destination escaped update directory".to_string());
    }

    emit_progress(
        app,
        UpdateProgressStage::Downloading,
        0,
        None,
        0.0,
        format!("Connecting to download {safe_name}..."),
    );

    let client = build_http_client(DOWNLOAD_TIMEOUT, current_version)?;
    let resp = get_following_validated_redirects(
        &client,
        validated_url.as_str(),
        "application/octet-stream",
        false,
    )
    .await?;
    if resp.status() != StatusCode::OK {
        return Err(format!(
            "installer download returned HTTP {}",
            resp.status().as_u16()
        ));
    }

    let total_bytes = resp.content_length();
    if let Some(len) = total_bytes
        && len > MAX_INSTALLER_BYTES
    {
        return Err("installer exceeds maximum permitted size (512 MiB)".to_string());
    }

    let mut file = tokio::fs::File::create(&part_path)
        .await
        .map_err(|e| format!("failed to create installer temp file: {e}"))?;

    let mut hasher = DigestContext::new(&SHA256);
    let mut stream = resp.bytes_stream();
    let mut downloaded: u64 = 0;
    let mut last_reported_pct: f64 = -1.0;

    while let Some(chunk_res) = stream.next().await {
        let chunk = match chunk_res {
            Ok(b) => b,
            Err(e) => {
                drop(file);
                let _ = tokio::fs::remove_file(&part_path).await;
                return Err(format!("download stream interrupted: {e}"));
            }
        };
        downloaded = downloaded.saturating_add(chunk.len() as u64);
        if downloaded > MAX_INSTALLER_BYTES {
            drop(file);
            let _ = tokio::fs::remove_file(&part_path).await;
            return Err("installer exceeded maximum permitted size (512 MiB)".to_string());
        }
        hasher.update(&chunk);
        if let Err(e) = tokio::io::AsyncWriteExt::write_all(&mut file, &chunk).await {
            drop(file);
            let _ = tokio::fs::remove_file(&part_path).await;
            return Err(format!("failed writing installer to disk: {e}"));
        }
        let pct = match total_bytes {
            Some(t) if t > 0 => (downloaded as f64 / t as f64) * 100.0,
            _ => 0.0,
        };
        if last_reported_pct < 0.0 || (pct - last_reported_pct) >= 1.0 || total_bytes == Some(downloaded) {
            last_reported_pct = pct;
            emit_progress(
                app,
                UpdateProgressStage::Downloading,
                downloaded,
                total_bytes,
                pct,
                format!("Downloading {safe_name}..."),
            );
        }
    }

    if let Err(e) = tokio::io::AsyncWriteExt::flush(&mut file).await {
        drop(file);
        let _ = tokio::fs::remove_file(&part_path).await;
        return Err(format!("failed flushing installer file: {e}"));
    }
    drop(file);

    emit_progress(
        app,
        UpdateProgressStage::Verifying,
        downloaded,
        total_bytes.or(Some(downloaded)),
        100.0,
        "Verifying SHA-256 checksum...",
    );

    let computed_sha256 = hex::encode(hasher.finish().as_ref());
    if let Some(ref expected) = normalized_expected
        && !constant_time_eq_hex(&computed_sha256, expected)
    {
        let _ = tokio::fs::remove_file(&part_path).await;
        return Err(format!(
            "SHA-256 verification failed: expected {expected}, got {computed_sha256}"
        ));
    }

    if final_path.exists() {
        let _ = tokio::fs::remove_file(&final_path).await;
    }
    tokio::fs::rename(&part_path, &final_path)
        .await
        .map_err(|e| {
            let _ = std::fs::remove_file(&part_path);
            format!("failed to finalize installer file: {e}")
        })?;

    emit_progress(
        app,
        UpdateProgressStage::Launching,
        downloaded,
        total_bytes.or(Some(downloaded)),
        100.0,
        if silent {
            "Launching silent installer..."
        } else {
            "Launching setup wizard..."
        },
    );

    launch_installer(&final_path, silent)?;

    let message = format!("Launched installer {safe_name}. Poolb Mail will update shortly.");
    emit_progress(
        app,
        UpdateProgressStage::Done,
        downloaded,
        total_bytes.or(Some(downloaded)),
        100.0,
        message.clone(),
    );

    Ok(UpdateDownloadInstallResult {
        started: true,
        installer_path: final_path.to_string_lossy().into_owned(),
        verified_sha256: Some(computed_sha256),
        message,
    })
}

fn constant_time_eq_hex(a: &str, b: &str) -> bool {
    let ab = a.as_bytes();
    let bb = b.as_bytes();
    if ab.len() != bb.len() {
        return false;
    }
    let mut diff = 0u8;
    for (x, y) in ab.iter().zip(bb.iter()) {
        diff |= x ^ y;
    }
    diff == 0
}

fn launch_installer(path: &Path, silent: bool) -> Result<(), String> {
    #[cfg(windows)]
    {
        let mut cmd = std::process::Command::new(path);
        if silent {
            cmd.arg("/S");
        }
        cmd.spawn()
            .map_err(|e| format!("failed to launch installer: {e}"))?;
        Ok(())
    }
    #[cfg(not(windows))]
    {
        let _ = (path, silent);
        Err("Installer execution is only supported on Windows.".to_string())
    }
}

// ---------------------------------------------------------------------------
// Unit Tests
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;
    use ring::rand::SystemRandom;
    use ring::signature::{Ed25519KeyPair, KeyPair};

    #[test]
    fn semver_parsing_and_precedence() {
        assert!(is_newer_version("0.1.0", "0.1.1").unwrap());
        assert!(is_newer_version("0.1.0", "v0.1.1").unwrap());
        assert!(is_newer_version("0.1.0", "v0.1.1-beta.1").unwrap());
        assert!(is_newer_version("0.1.1-beta.1", "0.1.1-beta.2").unwrap());
        assert!(is_newer_version("0.1.1-beta.2", "0.1.1-beta.10").unwrap());
        assert!(is_newer_version("0.1.1-beta.10", "0.1.1").unwrap());
        assert!(is_newer_version("0.1.1-alpha", "0.1.1-alpha.1").unwrap());
        assert!(is_newer_version("0.1.1-1", "0.1.1-alpha").unwrap());
        assert!(!is_newer_version("0.1.1", "0.1.1").unwrap());
        assert!(!is_newer_version("0.1.1", "v0.1.1+build.42").unwrap());
        assert!(!is_newer_version("0.2.0", "0.1.9").unwrap());
        assert!(!is_newer_version("0.1.1", "0.1.1-rc.1").unwrap());
        assert!(SemVer::parse("v0.1.1-beta.1").unwrap().is_prerelease());
        assert!(!SemVer::parse("0.1.1").unwrap().is_prerelease());
        assert!(is_newer_version("0.1.0", "not-a-version").is_err());
    }

    #[test]
    fn url_validator_allows_github_and_blocks_ssrf_or_hijack() {
        assert!(
            validate_update_download_url(
                "https://github.com/almalkydev/poolb-mail/releases/download/v0.1.1/Poolb.Mail_0.1.1_x64-setup.exe"
            )
            .is_ok()
        );
        assert!(
            validate_update_download_url(
                "https://objects.githubusercontent.com/github-production-release-asset-2e65be/12345"
            )
            .is_ok()
        );
        assert!(
            validate_update_download_url(
                "https://release-assets.githubusercontent.com/github-production-release-asset/12345"
            )
            .is_ok()
        );

        let blocked = [
            "http://github.com/almalkydev/poolb-mail/releases/download/v0.1.1/setup.exe",
            "https://github.com/evil/poolb-mail/releases/download/v0.1.1/setup.exe",
            "https://github.com/almalkydev/other-repo/releases/download/v0.1.1/setup.exe",
            "https://github.com/almalkydev/poolb-mail/../../evil/repo/setup.exe",
            "https://evil.example.com/setup.exe",
            "https://127.0.0.1/setup.exe",
            "https://169.254.169.254/latest/meta-data",
            "https://user:pass@github.com/almalkydev/poolb-mail/releases/download/v1/a.exe",
            "https://github.com:8443/almalkydev/poolb-mail/releases/download/v1/a.exe",
        ];
        for bad in blocked {
            assert!(
                validate_update_download_url(bad).is_err(),
                "expected URL to be rejected: {bad}"
            );
        }
    }

    #[test]
    fn filename_sanitizer_rejects_traversal_and_non_exe() {
        assert_eq!(
            sanitize_asset_filename("Poolb.Mail_0.1.1_x64-setup.exe").unwrap(),
            "Poolb.Mail_0.1.1_x64-setup.exe"
        );
        for bad in [
            "",
            "../evil.exe",
            r"sub\setup.exe",
            "setup.msi",
            "setup.exe.bat",
            "CON.exe",
            "bad:name.exe",
            "trailing.exe ",
        ] {
            assert!(
                sanitize_asset_filename(bad).is_err(),
                "expected filename to be rejected: {bad}"
            );
        }
    }

    #[test]
    fn sha256_and_checksums_parser() {
        let digest = sha256_hex(b"poolb-mail-update");
        assert_eq!(digest.len(), 64);
        assert_eq!(
            normalize_sha256(&format!("SHA256:{}", digest.to_ascii_uppercase())).unwrap(),
            digest
        );
        assert!(normalize_sha256("not-hex").is_err());

        let sums = format!(
            "{} *Poolb.Mail_0.1.1_x64-setup.exe\n{}  poolb.exe\n",
            digest, "0".repeat(64)
        );
        assert_eq!(
            parse_sha256_sums(&sums, "Poolb.Mail_0.1.1_x64-setup.exe"),
            Some(digest)
        );
        assert_eq!(parse_sha256_sums(&sums, "missing.exe"), None);
    }

    #[test]
    fn selects_x64_setup_exe_over_cli() {
        let assets = vec![
            GithubAsset {
                name: "poolb.exe".into(),
                size: 100,
                browser_download_url: "https://github.com/almalkydev/poolb-mail/releases/download/v1.0.0/poolb.exe".into(),
                digest: None,
            },
            GithubAsset {
                name: "Poolb-Mail-1.0.0-arm64-setup.exe".into(),
                size: 200,
                browser_download_url: "https://github.com/almalkydev/poolb-mail/releases/download/v1.0.0/Poolb-Mail-1.0.0-arm64-setup.exe".into(),
                digest: None,
            },
            GithubAsset {
                name: "Poolb-Mail-1.0.0-x64-setup.exe".into(),
                size: 300,
                browser_download_url: "https://github.com/almalkydev/poolb-mail/releases/download/v1.0.0/Poolb-Mail-1.0.0-x64-setup.exe".into(),
                digest: Some(format!("sha256:{}", "a".repeat(64))),
            },
        ];
        let picked = select_windows_installer(&assets).expect("should select x64 setup");
        assert_eq!(picked.name, "Poolb-Mail-1.0.0-x64-setup.exe");
    }

    #[test]
    fn ed25519_manifest_signature_verification() {
        let rng = SystemRandom::new();
        let pkcs8 = Ed25519KeyPair::generate_pkcs8(&rng).expect("generate keypair");
        let kp = Ed25519KeyPair::from_pkcs8(pkcs8.as_ref()).expect("parse pkcs8");
        let pubkey_b64 = base64::engine::general_purpose::STANDARD.encode(kp.public_key().as_ref());
        let pubkey_hex = hex::encode(kp.public_key().as_ref());

        let url = "https://github.com/almalkydev/poolb-mail/releases/download/v0.1.1/Poolb.Mail_0.1.1_x64-setup.exe";
        let hash = sha256_hex(b"installer-bytes");
        let payload = canonical_manifest_payload("0.1.1", url, &hash);
        let sig = kp.sign(&payload);
        let sig_b64 = base64::engine::general_purpose::STANDARD.encode(sig.as_ref());
        let sig_hex = hex::encode(sig.as_ref());

        assert!(verify_ed25519_signature(&pubkey_b64, &payload, &sig_b64).is_ok());
        assert!(verify_ed25519_signature(&pubkey_hex, &payload, &sig_hex).is_ok());

        // Tampered payload must fail.
        let tampered = canonical_manifest_payload("0.1.2", url, &hash);
        assert!(verify_ed25519_signature(&pubkey_b64, &tampered, &sig_b64).is_err());

        // Manifest integration with pinned key.
        let manifest = LatestManifest {
            version: "0.1.1".into(),
            notes: Some("Fixes and updates".into()),
            pub_date: Some("2026-12-21T20:00:00Z".into()),
            release_name: Some("Poolb Mail v0.1.1".into()),
            release_url: None,
            asset_name: Some("Poolb.Mail_0.1.1_x64-setup.exe".into()),
            asset_size: Some(42),
            url: Some(url.into()),
            sha256: Some(hash),
            signature: Some(sig_b64),
            platforms: Default::default(),
        };
        let parsed = parse_manifest_result("0.1.0", UpdateChannel::Stable, manifest, Some(&pubkey_b64))
            .expect("signed manifest should verify");
        assert_eq!(parsed.status, UpdateCheckStatus::UpdateAvailable);
        assert_eq!(parsed.verified_source, Some(VerifiedSource::SignedManifest));
    }

    #[test]
    fn pinned_key_rejects_unsigned_manifest() {
        let rng = SystemRandom::new();
        let pkcs8 = Ed25519KeyPair::generate_pkcs8(&rng).unwrap();
        let kp = Ed25519KeyPair::from_pkcs8(pkcs8.as_ref()).unwrap();
        let pubkey_hex = hex::encode(kp.public_key().as_ref());
        let manifest = LatestManifest {
            version: "0.1.1".into(),
            notes: None,
            pub_date: None,
            release_name: None,
            release_url: None,
            asset_name: Some("Poolb.Mail_0.1.1_x64-setup.exe".into()),
            asset_size: None,
            url: Some("https://github.com/almalkydev/poolb-mail/releases/download/v0.1.1/Poolb.Mail_0.1.1_x64-setup.exe".into()),
            sha256: Some("b".repeat(64)),
            signature: None,
            platforms: Default::default(),
        };
        assert!(
            parse_manifest_result("0.1.0", UpdateChannel::Stable, manifest, Some(&pubkey_hex))
                .is_err()
        );
    }
}
