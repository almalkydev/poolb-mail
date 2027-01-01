//! GitHub Releases auto-updater with strict host allowlisting, redirect re-validation,
//! SemVer 2.0.0 comparison, streaming SHA-256 verification (`ring`), and optional Ed25519
//! manifest signature verification.
//!
//! No external update server is required: Poolb Mail checks `latest.json` and the GitHub
//! Releases API for `almalkydev/poolb-mail` over `rustls` (`ring`) + OS certificate store.

use std::cmp::Ordering;
use std::io::Read as _;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering as AtomicOrdering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use base64::Engine as _;
use futures_util::StreamExt;
use poolb_core::UpdateChannel;
use reqwest::header::{ACCEPT, LOCATION};
use reqwest::redirect::Policy;
use reqwest::{Client, StatusCode};
use ring::digest::{Context as DigestContext, SHA256};
use ring::signature::{ED25519, UnparsedPublicKey};
use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Emitter, Manager};
use url::Url;

use crate::state::AppState;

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
    Preparing,
    Ready,
    Restarting,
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
pub struct StagedUpdate {
    pub version: String,
    pub asset_name: String,
    pub installer_path: String,
    pub sha256: String,
    pub total_bytes: u64,
    pub prepared_at: String,
    #[serde(default)]
    pub fast_update: bool,
    #[serde(default)]
    pub staged_dir: Option<String>,
    #[serde(default)]
    pub staged_exe_sha256: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RecentlyUpdatedInfo {
    pub from_version: String,
    pub to_version: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct AppliedUpdateMarker {
    from_version: String,
    to_version: String,
    asset_name: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UpdateDownloadInstallResult {
    pub started: bool,
    pub installer_path: String,
    pub verified_sha256: Option<String>,
    pub message: String,
    #[serde(default)]
    pub ready_to_restart: bool,
    #[serde(default)]
    pub version: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UpdateStatusResponse {
    pub current_version: String,
    pub repo: String,
    pub last_check: Option<UpdateCheckResult>,
    pub staged_update: Option<StagedUpdate>,
    pub recently_updated: Option<RecentlyUpdatedInfo>,
    pub auto_check: bool,
    pub channel: UpdateChannel,
}

// ---------------------------------------------------------------------------
// Shared Updater State
// ---------------------------------------------------------------------------

pub struct UpdaterState {
    current_version: String,
    last_check: Mutex<Option<UpdateCheckResult>>,
    staged_update: Mutex<Option<StagedUpdate>>,
    recently_updated: Mutex<Option<RecentlyUpdatedInfo>>,
    downloading: AtomicBool,
    applying: AtomicBool,
}

struct AtomicFlagGuard<'a>(&'a AtomicBool);

impl Drop for AtomicFlagGuard<'_> {
    fn drop(&mut self) {
        self.0.store(false, AtomicOrdering::SeqCst);
    }
}

impl UpdaterState {
    #[must_use]
    pub fn new(current_version: impl Into<String>) -> Self {
        let current = current_version.into();
        let (staged, recently) = reconcile_update_dir(&update_temp_dir(), &current);
        Self {
            current_version: current,
            last_check: Mutex::new(None),
            staged_update: Mutex::new(staged),
            recently_updated: Mutex::new(recently),
            downloading: AtomicBool::new(false),
            applying: AtomicBool::new(false),
        }
    }

    #[must_use]
    pub fn current_version(&self) -> &str {
        &self.current_version
    }

    pub fn set_last_check(&self, result: UpdateCheckResult) {
        // Keep staged update aligned with the latest discovered release (drop stale staged version
        // if a newer release shipped or if the current build is already up to date).
        if let Ok(mut staged_guard) = self.staged_update.lock()
            && let Some(ref staged) = *staged_guard
        {
            let keep = match result.status {
                UpdateCheckStatus::UpdateAvailable => {
                    result.latest_version.as_deref() == Some(staged.version.as_str())
                }
                UpdateCheckStatus::Error => true,
                UpdateCheckStatus::UpToDate => false,
            };
            if !keep {
                *staged_guard = None;
            }
        }
        if let Ok(mut guard) = self.last_check.lock() {
            *guard = Some(result);
        }
    }

    #[must_use]
    pub fn last_check(&self) -> Option<UpdateCheckResult> {
        self.last_check.lock().ok().and_then(|g| g.clone())
    }

    pub fn set_staged_update(&self, staged: Option<StagedUpdate>) {
        if let Ok(mut guard) = self.staged_update.lock() {
            *guard = staged;
        }
    }

    #[must_use]
    pub fn staged_update(&self) -> Option<StagedUpdate> {
        self.staged_update.lock().ok().and_then(|g| g.clone())
    }

    #[must_use]
    pub fn recently_updated(&self) -> Option<RecentlyUpdatedInfo> {
        self.recently_updated.lock().ok().and_then(|g| g.clone())
    }

    fn try_begin_download(&self) -> Option<AtomicFlagGuard<'_>> {
        self.downloading
            .compare_exchange(false, true, AtomicOrdering::SeqCst, AtomicOrdering::SeqCst)
            .ok()
            .map(|_| AtomicFlagGuard(&self.downloading))
    }

    #[must_use]
    pub fn is_applying(&self) -> bool {
        self.applying.load(AtomicOrdering::SeqCst)
    }

    #[must_use]
    pub fn status(&self, auto_check: bool, channel: UpdateChannel) -> UpdateStatusResponse {
        UpdateStatusResponse {
            current_version: self.current_version.clone(),
            repo: GITHUB_REPO.to_string(),
            last_check: self.last_check(),
            staged_update: self.staged_update(),
            recently_updated: self.recently_updated(),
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
    let lower = raw.to_ascii_lowercase();
    if !lower.ends_with(".exe") && !lower.ends_with(".zip") {
        return Err(format!("update asset filename must end with .exe or .zip: '{raw}'"));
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
    fast_update: Option<ManifestPlatform>,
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

fn select_fast_update_zip(assets: &[GithubAsset]) -> Option<&GithubAsset> {
    assets.iter().find(|asset| {
        let lower = asset.name.to_ascii_lowercase();
        lower.ends_with(".zip")
            && lower.contains("update")
            && (lower.contains("x64") || lower.contains("x86_64") || lower.contains("amd64"))
            && !lower.contains("arm64")
    })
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

fn current_install_dir_supports_fast_update() -> bool {
    let Ok(exe) = std::env::current_exe() else {
        return false;
    };
    let Some(dir) = exe.parent() else {
        return false;
    };
    is_dir_writable(dir)
}

fn is_dir_writable(dir: &Path) -> bool {
    let probe = dir.join(format!(".poolb-write-probe-{}", std::process::id()));
    match std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&probe)
    {
        Ok(_) => {
            let _ = std::fs::remove_file(&probe);
            true
        }
        Err(_) => false,
    }
}

fn parse_manifest_result(
    current_version: &str,
    channel: UpdateChannel,
    manifest: LatestManifest,
    configured_pubkey: Option<&str>,
) -> Result<UpdateCheckResult, String> {
    parse_manifest_result_with_fast(
        current_version,
        channel,
        manifest,
        configured_pubkey,
        current_install_dir_supports_fast_update(),
    )
}

fn parse_manifest_result_with_fast(
    current_version: &str,
    channel: UpdateChannel,
    manifest: LatestManifest,
    configured_pubkey: Option<&str>,
    prefer_fast_update: bool,
) -> Result<UpdateCheckResult, String> {
    let fast_plat = if prefer_fast_update {
        manifest
            .fast_update
            .as_ref()
            .or_else(|| manifest.platforms.get("windows-x86_64-fast"))
    } else {
        None
    };
    let plat = fast_plat.or_else(|| manifest.platforms.get("windows-x86_64"));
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

    let installer = if current_install_dir_supports_fast_update() {
        select_fast_update_zip(&release.assets).or_else(|| select_windows_installer(&release.assets))
    } else {
        select_windows_installer(&release.assets)
    };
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
// Seamless Background Download, SHA-256 Staging & Silent Apply on Restart
// ---------------------------------------------------------------------------

const STAGED_META_FILE: &str = "staged.json";
const APPLIED_MARKER_FILE: &str = "applied.json";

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

/// Computes lowercase hex SHA-256 and byte length of an existing file on disk.
fn sha256_file_blocking(path: &Path) -> Result<(String, u64), String> {
    let mut file =
        std::fs::File::open(path).map_err(|e| format!("failed opening update file: {e}"))?;
    let mut hasher = DigestContext::new(&SHA256);
    let mut buf = [0u8; 64 * 1024];
    let mut total: u64 = 0;
    loop {
        let n = file
            .read(&mut buf)
            .map_err(|e| format!("failed reading update file: {e}"))?;
        if n == 0 {
            break;
        }
        total = total.saturating_add(n as u64);
        hasher.update(&buf[..n]);
    }
    Ok((hex::encode(hasher.finish().as_ref()), total))
}

/// Reconciles `staged.json` and `applied.json` inside `dir` against `current_version`.
///
/// - If a prior silent update succeeded (`current_version >= marker.to_version`), deletes the
///   downloaded installer and markers and returns `RecentlyUpdatedInfo` for a one-time toast.
/// - If a previously staged update is still newer than `current_version` and exists on disk,
///   restores it (clamping `installer_path` to `dir/<safe_name>` so metadata cannot escape `dir`).
/// - Cleans up stale installers whose version is `<= current_version`.
fn reconcile_update_dir(
    dir: &Path,
    current_version: &str,
) -> (Option<StagedUpdate>, Option<RecentlyUpdatedInfo>) {
    let mut recently_updated = None;

    let applied_path = dir.join(APPLIED_MARKER_FILE);
    if let Ok(bytes) = std::fs::read(&applied_path) {
        let _ = std::fs::remove_file(&applied_path);
        if let Ok(marker) = serde_json::from_slice::<AppliedUpdateMarker>(&bytes) {
            let upgraded = match (SemVer::parse(current_version), SemVer::parse(&marker.to_version))
            {
                (Ok(cur), Ok(target)) => cur >= target,
                _ => false,
            };
            if upgraded {
                if let Ok(safe_name) = sanitize_asset_filename(&marker.asset_name) {
                    let candidate = dir.join(&safe_name);
                    if candidate.parent() == Some(dir) {
                        let _ = std::fs::remove_file(candidate);
                    }
                }
                let _ = std::fs::remove_file(dir.join(STAGED_META_FILE));
                let clean_from = marker.from_version.trim().trim_start_matches(['v', 'V']);
                let clean_cur = current_version.trim().trim_start_matches(['v', 'V']);
                if !clean_from.is_empty() && clean_from != clean_cur {
                    recently_updated = Some(RecentlyUpdatedInfo {
                        from_version: clean_from.to_string(),
                        to_version: clean_cur.to_string(),
                    });
                }
            }
        }
    }

    let mut restored_staged = None;
    let staged_path = dir.join(STAGED_META_FILE);
    if let Ok(bytes) = std::fs::read(&staged_path) {
        if let Ok(mut staged) = serde_json::from_slice::<StagedUpdate>(&bytes) {
            let is_still_newer = is_newer_version(current_version, &staged.version).unwrap_or(false);
            if is_still_newer {
                if let Ok(safe_name) = sanitize_asset_filename(&staged.asset_name)
                    && let Ok(norm_sha) = normalize_sha256(&staged.sha256)
                {
                    if staged.fast_update {
                        let valid_stage = staged
                            .staged_dir
                            .as_deref()
                            .map(PathBuf::from)
                            .filter(|d| d.join("poolb-desktop.exe").is_file());
                        let valid_exe_sha = staged
                            .staged_exe_sha256
                            .as_deref()
                            .and_then(|s| normalize_sha256(s).ok());
                        if let (Some(stage_dir), Some(exe_sha)) = (valid_stage, valid_exe_sha) {
                            staged.asset_name = safe_name;
                            staged.sha256 = norm_sha;
                            staged.staged_exe_sha256 = Some(exe_sha);
                            staged.installer_path = stage_dir
                                .join("poolb-desktop.exe")
                                .to_string_lossy()
                                .into_owned();
                            restored_staged = Some(staged);
                        } else {
                            let _ = std::fs::remove_file(&staged_path);
                        }
                    } else {
                        let candidate = dir.join(&safe_name);
                        if candidate.parent() == Some(dir) && candidate.is_file() {
                            staged.asset_name = safe_name;
                            staged.sha256 = norm_sha;
                            staged.installer_path = candidate.to_string_lossy().into_owned();
                            restored_staged = Some(staged);
                        } else {
                            let _ = std::fs::remove_file(&staged_path);
                        }
                    }
                } else {
                    let _ = std::fs::remove_file(&staged_path);
                }
            } else {
                // Already on or past this staged version — reclaim temp disk space.
                if let Ok(safe_name) = sanitize_asset_filename(&staged.asset_name) {
                    let candidate = dir.join(&safe_name);
                    if candidate.parent() == Some(dir) {
                        let _ = std::fs::remove_file(candidate);
                    }
                }
                let _ = std::fs::remove_file(&staged_path);
            }
        } else {
            let _ = std::fs::remove_file(&staged_path);
        }
    }

    (restored_staged, recently_updated)
}

fn cleanup_other_temp_installers(dir: &Path, keep_filename: &str) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let name = entry.file_name();
        let name_str = name.to_string_lossy();
        let lower = name_str.to_ascii_lowercase();
        if name_str == keep_filename
            || name_str == STAGED_META_FILE
            || name_str == APPLIED_MARKER_FILE
        {
            continue;
        }
        if lower.ends_with(".exe") || lower.ends_with(".zip") || lower.ends_with(".part") {
            let _ = std::fs::remove_file(entry.path());
        }
    }
}

/// Validates, streams, verifies SHA-256 via `ring`, and stages the update silently behind the app.
/// Never opens a setup wizard and never restarts until the user chooses "Restart to Update".
pub async fn download_and_prepare(
    app: &AppHandle,
    updater: &UpdaterState,
    download_url: &str,
    asset_name: &str,
    expected_sha256: Option<&str>,
    version: Option<&str>,
) -> Result<StagedUpdate, String> {
    let Some(_guard) = updater.try_begin_download() else {
        return Err("An update is already downloading in the background.".to_string());
    };
    let result = download_and_prepare_inner(
        app,
        updater,
        download_url,
        asset_name,
        expected_sha256,
        version,
    )
    .await;
    if let Err(ref msg) = result {
        emit_progress(app, UpdateProgressStage::Error, 0, None, 0.0, msg.clone());
    }
    result
}

async fn download_and_prepare_inner(
    app: &AppHandle,
    updater: &UpdaterState,
    download_url: &str,
    asset_name: &str,
    expected_sha256: Option<&str>,
    version_override: Option<&str>,
) -> Result<StagedUpdate, String> {
    let current_version = updater.current_version().to_string();
    let validated_url = validate_update_download_url(download_url)?;
    let safe_name = sanitize_asset_filename(asset_name)?;
    let normalized_expected = match expected_sha256.map(str::trim).filter(|s| !s.is_empty()) {
        Some(raw) => Some(normalize_sha256(raw)?),
        None => None,
    };

    if EMBEDDED_UPDATE_PUBKEY
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .is_some()
        && normalized_expected.is_none()
    {
        return Err("Signed update policy requires a verified SHA-256 checksum.".to_string());
    }

    let resolved_version = version_override
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(|s| s.trim_start_matches(['v', 'V']).to_string())
        .or_else(|| updater.last_check().and_then(|c| c.latest_version))
        .unwrap_or_else(|| "latest".to_string());

    let dir = update_temp_dir();
    tokio::fs::create_dir_all(&dir)
        .await
        .map_err(|e| format!("failed to create temp update folder: {e}"))?;
    let final_path = dir.join(&safe_name);
    let part_path = dir.join(format!("{safe_name}.part"));
    if final_path.parent() != Some(dir.as_path()) || part_path.parent() != Some(dir.as_path()) {
        return Err("installer destination escaped update directory".to_string());
    }

    // Fast path: if this exact verified update package is already pre-extracted or staged, reuse it!
    if let Some(existing) = updater
        .staged_update()
        .filter(|s| s.asset_name == safe_name && s.version == resolved_version)
    {
        if existing.fast_update
            && let Some(ref sdir) = existing.staged_dir
            && let Some(ref expected_exe_sha) = existing.staged_exe_sha256
        {
            let exe_path = PathBuf::from(sdir).join("poolb-desktop.exe");
            if exe_path.is_file()
                && let Ok(Ok((actual_exe_sha, _))) =
                    tokio::task::spawn_blocking(move || sha256_file_blocking(&exe_path)).await
                && constant_time_eq_hex(&actual_exe_sha, expected_exe_sha)
            {
                emit_progress(
                    app,
                    UpdateProgressStage::Ready,
                    existing.total_bytes,
                    Some(existing.total_bytes),
                    100.0,
                    format!(
                        "Update v{} is ready to install.",
                        existing.version
                    ),
                );
                return Ok(existing);
            }
        }
    }

    if final_path.is_file() && !safe_name.to_ascii_lowercase().ends_with(".zip") {
        let cached_sha = normalized_expected.clone().or_else(|| {
            updater
                .staged_update()
                .filter(|s| s.asset_name == safe_name && s.version == resolved_version)
                .map(|s| s.sha256)
        });
        if let Some(expected_hash) = cached_sha {
            let check_path = final_path.clone();
            if let Ok(Ok((actual_hash, total_bytes))) =
                tokio::task::spawn_blocking(move || sha256_file_blocking(&check_path)).await
                && constant_time_eq_hex(&actual_hash, &expected_hash)
            {
                let staged = persist_staged_metadata(
                    &dir,
                    updater,
                    resolved_version.clone(),
                    safe_name,
                    final_path,
                    actual_hash,
                    total_bytes,
                    false,
                    None,
                    None,
                )
                .await?;
                emit_progress(
                    app,
                    UpdateProgressStage::Ready,
                    total_bytes,
                    Some(total_bytes),
                    100.0,
                    format!("Update v{} is ready to install.", staged.version),
                );
                return Ok(staged);
            }
        }
    }

    emit_progress(
        app,
        UpdateProgressStage::Downloading,
        0,
        None,
        0.0,
        format!("Downloading update v{resolved_version}..."),
    );

    let client = build_http_client(DOWNLOAD_TIMEOUT, &current_version)?;
    let resp = get_following_validated_redirects(
        &client,
        validated_url.as_str(),
        "application/octet-stream",
        false,
    )
    .await?;
    if resp.status() != StatusCode::OK {
        return Err(format!(
            "update download returned HTTP {}",
            resp.status().as_u16()
        ));
    }

    let total_bytes = resp.content_length();
    if let Some(len) = total_bytes
        && len > MAX_INSTALLER_BYTES
    {
        return Err("update package exceeds maximum permitted size (512 MiB)".to_string());
    }

    let mut file = tokio::fs::File::create(&part_path)
        .await
        .map_err(|e| format!("failed to create update temp file: {e}"))?;

    let mut hasher = DigestContext::new(&SHA256);
    let mut stream = resp.bytes_stream();
    let mut downloaded: u64 = 0;
    let mut last_reported_pct: f64 = -1.0;
    let mut last_emit = Instant::now();

    while let Some(chunk_res) = stream.next().await {
        let chunk = match chunk_res {
            Ok(b) => b,
            Err(e) => {
                drop(file);
                let _ = tokio::fs::remove_file(&part_path).await;
                return Err(format!("download interrupted: {e}"));
            }
        };
        downloaded = downloaded.saturating_add(chunk.len() as u64);
        if downloaded > MAX_INSTALLER_BYTES {
            drop(file);
            let _ = tokio::fs::remove_file(&part_path).await;
            return Err("update package exceeds maximum permitted size (512 MiB)".to_string());
        }
        hasher.update(&chunk);
        if let Err(e) = tokio::io::AsyncWriteExt::write_all(&mut file, &chunk).await {
            drop(file);
            let _ = tokio::fs::remove_file(&part_path).await;
            return Err(format!("failed writing update to disk: {e}"));
        }
        let pct = match total_bytes {
            Some(t) if t > 0 => (downloaded as f64 / t as f64) * 100.0,
            _ => 0.0,
        };
        let should_emit = last_reported_pct < 0.0
            || (pct - last_reported_pct) >= 0.5
            || last_emit.elapsed() >= Duration::from_millis(80)
            || total_bytes == Some(downloaded);
        if should_emit {
            last_reported_pct = pct;
            last_emit = Instant::now();
            emit_progress(
                app,
                UpdateProgressStage::Downloading,
                downloaded,
                total_bytes,
                pct,
                format!("Downloading update v{resolved_version}..."),
            );
        }
    }

    if let Err(e) = tokio::io::AsyncWriteExt::flush(&mut file).await {
        drop(file);
        let _ = tokio::fs::remove_file(&part_path).await;
        return Err(format!("failed flushing update file: {e}"));
    }
    drop(file);

    emit_progress(
        app,
        UpdateProgressStage::Verifying,
        downloaded,
        total_bytes.or(Some(downloaded)),
        100.0,
        "Verifying update integrity...",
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

    let is_fast_zip = safe_name.to_ascii_lowercase().ends_with(".zip");
    emit_progress(
        app,
        UpdateProgressStage::Preparing,
        downloaded,
        total_bytes.or(Some(downloaded)),
        100.0,
        "Preparing update...",
    );

    if final_path.exists() {
        let _ = tokio::fs::remove_file(&final_path).await;
    }
    tokio::fs::rename(&part_path, &final_path)
        .await
        .map_err(|e| {
            let _ = std::fs::remove_file(&part_path);
            format!("failed to finalize update package: {e}")
        })?;

    cleanup_other_temp_installers(&dir, &safe_name);

    let staged = if is_fast_zip {
        let install_dir = std::env::current_exe()
            .ok()
            .and_then(|p| p.parent().map(Path::to_path_buf))
            .ok_or_else(|| "unable to determine Poolb Mail install folder".to_string())?;
        let stage_dir = install_dir.join(".update-staging");
        let zip_for_extract = final_path.clone();
        let stage_for_extract = stage_dir.clone();
        let staged_exe_sha = tokio::task::spawn_blocking(move || {
            extract_fast_update_zip(&zip_for_extract, &stage_for_extract)
        })
        .await
        .map_err(|e| format!("background update extraction task failed: {e}"))??;
        let _ = tokio::fs::remove_file(&final_path).await;

        persist_staged_metadata(
            &dir,
            updater,
            resolved_version,
            safe_name,
            stage_dir.join("poolb-desktop.exe"),
            computed_sha256,
            downloaded,
            true,
            Some(stage_dir.to_string_lossy().into_owned()),
            Some(staged_exe_sha),
        )
        .await?
    } else {
        persist_staged_metadata(
            &dir,
            updater,
            resolved_version,
            safe_name,
            final_path,
            computed_sha256,
            downloaded,
            false,
            None,
            None,
        )
        .await?
    };

    emit_progress(
        app,
        UpdateProgressStage::Ready,
        downloaded,
        total_bytes.or(Some(downloaded)),
        100.0,
        format!("Update v{} is ready to install.", staged.version),
    );

    Ok(staged)
}

#[allow(clippy::too_many_arguments)]
async fn persist_staged_metadata(
    dir: &Path,
    updater: &UpdaterState,
    version: String,
    asset_name: String,
    final_path: PathBuf,
    sha256: String,
    total_bytes: u64,
    fast_update: bool,
    staged_dir: Option<String>,
    staged_exe_sha256: Option<String>,
) -> Result<StagedUpdate, String> {
    let staged = StagedUpdate {
        version,
        asset_name,
        installer_path: final_path.to_string_lossy().into_owned(),
        sha256,
        total_bytes,
        prepared_at: chrono::Utc::now().to_rfc3339(),
        fast_update,
        staged_dir,
        staged_exe_sha256,
    };
    let meta_bytes = serde_json::to_vec_pretty(&staged)
        .map_err(|e| format!("failed serializing update state: {e}"))?;
    tokio::fs::write(dir.join(STAGED_META_FILE), meta_bytes)
        .await
        .map_err(|e| format!("failed saving staged update metadata: {e}"))?;
    updater.set_staged_update(Some(staged.clone()));
    Ok(staged)
}

/// Re-verifies the staged update package on disk, shuts down Poolb Mail cleanly, runs the
/// installer silently (`/S /UPDATE /R`) with zero setup wizard, and relaunches automatically.
pub async fn apply_staged_and_restart(
    app: &AppHandle,
    state: Arc<AppState>,
) -> Result<UpdateDownloadInstallResult, String> {
    if state
        .updater
        .applying
        .compare_exchange(false, true, AtomicOrdering::SeqCst, AtomicOrdering::SeqCst)
        .is_err()
    {
        return Err("Update is already restarting Poolb Mail.".to_string());
    }

    let result = apply_staged_and_restart_inner(app, Arc::clone(&state)).await;
    if let Err(ref msg) = result {
        state.updater.applying.store(false, AtomicOrdering::SeqCst);
        emit_progress(app, UpdateProgressStage::Error, 0, None, 0.0, msg.clone());
    }
    result
}

async fn apply_staged_and_restart_inner(
    app: &AppHandle,
    state: Arc<AppState>,
) -> Result<UpdateDownloadInstallResult, String> {
    let dir = update_temp_dir();
    let current_version = state.updater.current_version().to_string();

    let staged = state
        .updater
        .staged_update()
        .or_else(|| reconcile_update_dir(&dir, &current_version).0)
        .ok_or_else(|| "No downloaded update is ready to install yet.".to_string())?;

    let safe_name = sanitize_asset_filename(&staged.asset_name)?;
    let expected_sha256 = normalize_sha256(&staged.sha256)?;

    // Determine whether we have a pre-extracted fast-update staging folder on the same volume
    // (sub-second atomic swap) or a legacy NSIS installer .exe.
    let fast_plan = if staged.fast_update
        && let Some(ref sdir_raw) = staged.staged_dir
        && let Some(ref expected_exe_raw) = staged.staged_exe_sha256
    {
        let stage_dir = PathBuf::from(sdir_raw);
        let stage_exe = stage_dir.join("poolb-desktop.exe");
        let target_dir = std::env::current_exe()
            .ok()
            .and_then(|p| p.parent().map(Path::to_path_buf));
        if stage_exe.is_file()
            && let Some(tdir) = target_dir
        {
            Some((stage_dir, stage_exe, tdir, normalize_sha256(expected_exe_raw)?))
        } else {
            None
        }
    } else {
        None
    };

    let (launch_path, actual_sha256, total_bytes, fast_swap_dirs) =
        if let Some((stage_dir, stage_exe, target_dir, expected_exe_sha)) = fast_plan {
            // TOCTOU defense: re-verify pre-extracted poolb-desktop.exe SHA-256 (~25ms via ring).
            let verify_path = stage_exe.clone();
            let (actual_exe_sha, exe_bytes) =
                tokio::task::spawn_blocking(move || sha256_file_blocking(&verify_path))
                    .await
                    .map_err(|e| format!("checksum verification task failed: {e}"))??;
            if !constant_time_eq_hex(&actual_exe_sha, &expected_exe_sha) {
                let _ = std::fs::remove_dir_all(&stage_dir);
                let _ = tokio::fs::remove_file(dir.join(STAGED_META_FILE)).await;
                state.updater.set_staged_update(None);
                return Err(
                    "Staged update failed integrity re-check and was removed. Please download again."
                        .to_string(),
                );
            }
            (
                stage_exe,
                actual_exe_sha,
                exe_bytes,
                Some((target_dir, stage_dir)),
            )
        } else {
            let final_path = dir.join(&safe_name);
            if final_path.parent() != Some(dir.as_path()) || !final_path.is_file() {
                state.updater.set_staged_update(None);
                let _ = tokio::fs::remove_file(dir.join(STAGED_META_FILE)).await;
                return Err("Staged update file is missing — please download it again.".to_string());
            }
            let verify_path = final_path.clone();
            let (actual_sha, bytes) =
                tokio::task::spawn_blocking(move || sha256_file_blocking(&verify_path))
                    .await
                    .map_err(|e| format!("checksum verification task failed: {e}"))??;
            if !constant_time_eq_hex(&actual_sha, &expected_sha256) {
                let _ = tokio::fs::remove_file(&final_path).await;
                let _ = tokio::fs::remove_file(dir.join(STAGED_META_FILE)).await;
                state.updater.set_staged_update(None);
                return Err(
                    "Staged update failed integrity re-check and was removed. Please download again."
                        .to_string(),
                );
            }
            (final_path, actual_sha, bytes, None)
        };

    let marker = AppliedUpdateMarker {
        from_version: current_version.clone(),
        to_version: staged.version.clone(),
        asset_name: safe_name.clone(),
    };
    if let Ok(marker_bytes) = serde_json::to_vec(&marker) {
        let _ = tokio::fs::write(dir.join(APPLIED_MARKER_FILE), marker_bytes).await;
    }

    let message = format!(
        "Installing v{} and restarting...",
        staged.version
    );
    emit_progress(
        app,
        UpdateProgressStage::Restarting,
        total_bytes,
        Some(total_bytes),
        100.0,
        message.clone(),
    );

    let install_dir = std::env::current_exe()
        .ok()
        .and_then(|exe| resolve_silent_install_dir(&exe));
    let target_version = staged.version.clone();

    // Perform the handoff on a dedicated OS thread (never cancelled by Tokio or Tauri shutdown)
    // and ONLY hide windows (never `win.destroy()` before spawning!).
    let app_handle = app.clone();
    let helper_path = launch_path.clone();
    let shutdown_state = Arc::clone(&state);
    std::thread::Builder::new()
        .name("poolb-updater-handoff".to_string())
        .spawn(move || {
            // Brief 15ms yield so the IPC response settles cleanly to WebView2.
            std::thread::sleep(Duration::from_millis(15));

            // Allow the upcoming updater helper / relaunched Poolb Mail process to take
            // foreground focus while this process still owns foreground rights.
            #[cfg(windows)]
            allow_set_foreground_window();

            // 1. Hide tray icon and all windows instantly (<3ms visual disappearance).
            if let Some(tray) = app_handle.tray_by_id("poolb-tray") {
                let _ = tray.set_visible(false);
            }
            for (_, win) in app_handle.webview_windows() {
                let _ = win.hide();
            }

            // 2. Stop IMAP IDLE watchers and flush SQLite WAL cleanly inside an async block
            //    so `tokio::time::timeout` ALWAYS runs inside a live Tokio runtime context
            //    (constructing `tokio::time::timeout` directly on a plain OS thread panics!).
            crate::sync::shutdown_idle_watchers();
            let flush_budget = if fast_swap_dirs.is_some() {
                Duration::from_millis(150)
            } else {
                Duration::from_millis(350)
            };
            block_on_bounded(flush_budget, async move {
                shutdown_state.mail.shutdown();
                let _ = shutdown_state.mcp.stop_http().await;
                let db = Arc::clone(&shutdown_state.db);
                let _ = tokio::task::spawn_blocking(move || db.shutdown()).await;
            });

            // 3. Launch either the fast native atomic swapper or fallback silent NSIS installer
            //    BEFORE exiting.
            let spawn_res = if let Some((target_dir, stage_dir)) = fast_swap_dirs {
                launch_fast_apply_helper(
                    &helper_path,
                    std::process::id(),
                    &target_dir,
                    &stage_dir,
                    &target_version,
                )
            } else {
                launch_silent_updater(&helper_path, install_dir.as_deref())
            };

            if let Err(e) = spawn_res {
                tracing::error!("updater launch failed: {e}");
                if let Some(st) = app_handle.try_state::<Arc<AppState>>() {
                    st.updater.applying.store(false, AtomicOrdering::SeqCst);
                }
                if let Some(tray) = app_handle.tray_by_id("poolb-tray") {
                    let _ = tray.set_visible(true);
                }
                if let Some(main_win) = app_handle.get_webview_window("main") {
                    let _ = main_win.show();
                    let _ = main_win.set_focus();
                }
                emit_progress(
                    &app_handle,
                    UpdateProgressStage::Error,
                    0,
                    None,
                    0.0,
                    format!("Failed to start update: {e}"),
                );
                return;
            }

            // 4. Exit immediately so WaitForSingleObject wakes the helper within microseconds.
            std::process::exit(0);
        })
        .map_err(|e| format!("failed to spawn updater handoff thread: {e}"))?;

    Ok(UpdateDownloadInstallResult {
        started: true,
        installer_path: launch_path.to_string_lossy().into_owned(),
        verified_sha256: Some(actual_sha256),
        message,
        ready_to_restart: false,
        version: Some(staged.version),
    })
}

/// Legacy command entrypoint retained for compatibility: downloads, verifies, and stages silently
/// behind the app (no setup wizard). When `apply_immediately` is true, also restarts cleanly.
pub async fn download_and_install(
    app: &AppHandle,
    state: Arc<AppState>,
    download_url: &str,
    asset_name: &str,
    expected_sha256: Option<&str>,
    apply_immediately: bool,
) -> Result<UpdateDownloadInstallResult, String> {
    let staged = download_and_prepare(
        app,
        &state.updater,
        download_url,
        asset_name,
        expected_sha256,
        None,
    )
    .await?;
    if apply_immediately {
        return apply_staged_and_restart(app, state).await;
    }
    Ok(UpdateDownloadInstallResult {
        started: true,
        installer_path: staged.installer_path,
        verified_sha256: Some(staged.sha256),
        message: format!("Update v{} is ready to install.", staged.version),
        ready_to_restart: true,
        version: Some(staged.version),
    })
}

/// Safely executes an async future with a timeout from ANY thread (including plain OS threads
/// that are not attached to a Tokio runtime). Constructs `tokio::time::timeout` *inside* the
/// `async` block so Tokio's timer reactor is always entered before `timeout` is built.
fn block_on_bounded<F>(budget: Duration, fut: F)
where
    F: std::future::Future<Output = ()> + Send,
{
    let _ = tauri::async_runtime::block_on(async move {
        let _ = tokio::time::timeout(budget, fut).await;
    });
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

/// Resolves the target install folder for `/D=` when Poolb Mail is running from an NSIS install
/// (identified by a sibling `uninstall.exe`). Returns `None` for standalone/dev builds so NSIS
/// falls back cleanly to its registered install directory without polluting dev folders.
fn resolve_silent_install_dir(current_exe: &Path) -> Option<PathBuf> {
    let parent = current_exe.parent()?;
    if parent.join("uninstall.exe").is_file() {
        Some(parent.to_path_buf())
    } else {
        None
    }
}

/// Validates and normalizes an install directory for NSIS's unquoted trailing `/D=<path>` flag.
fn sanitize_nsis_install_dir(dir: &Path) -> Result<String, String> {
    if !dir.is_absolute() {
        return Err("install directory must be an absolute path".to_string());
    }
    if dir
        .components()
        .any(|c| matches!(c, std::path::Component::ParentDir))
    {
        return Err("install directory cannot contain parent traversal".to_string());
    }
    let raw = dir
        .to_str()
        .ok_or_else(|| "install directory is not valid UTF-8".to_string())?;
    let trimmed = raw.trim().trim_end_matches(['\\', '/']);
    if trimmed.len() <= 2 {
        return Err("refusing to target a drive root for silent update".to_string());
    }
    if trimmed.contains('"') || trimmed.bytes().any(|b| b < 0x20 || b == 0x7f) {
        return Err("install directory contains forbidden characters".to_string());
    }
    Ok(trimmed.to_string())
}

fn launch_silent_updater(path: &Path, install_dir: Option<&Path>) -> Result<(), String> {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt as _;
        use std::process::Stdio;
        const CREATE_NEW_PROCESS_GROUP: u32 = 0x0000_0200;

        let mut cmd = std::process::Command::new(path);
        // NSIS silent update flags supported directly by Tauri v2's generated installer.nsi:
        // - /S: completely silent (zero wizard pages, zero dialogs)
        // - /UPDATE: preserves shortcuts & autostart, skips uninstall/WebView2 prompts
        // - /R: automatically relaunches Poolb Mail on `.onInstSuccess` via `RunAsUser`
        cmd.arg("/S").arg("/UPDATE").arg("/R");
        if let Some(dir) = install_dir {
            // NSIS requires `/D=<path>` to be the final unquoted parameter, even with spaces.
            let clean = sanitize_nsis_install_dir(dir)?;
            cmd.raw_arg(format!("/D={clean}"));
        }
        // Null stdio ensures zero inherited pipe/console handles lock anything during parent exit.
        cmd.stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .creation_flags(CREATE_NEW_PROCESS_GROUP);
        cmd.spawn()
            .map_err(|e| format!("failed to launch silent updater: {e}"))?;
        Ok(())
    }
    #[cfg(not(windows))]
    {
        let _ = (path, install_dir);
        Err("Silent installer execution is only supported on Windows.".to_string())
    }
}

// ---------------------------------------------------------------------------
// Sub-Second Native Atomic Swapper (ZIP Pre-Extraction + `--apply-update`)
// ---------------------------------------------------------------------------

const ALLOWED_FAST_UPDATE_FILES: [&str; 3] = [
    "poolb-desktop.exe",
    "poolb.exe",
    "WebView2Loader.dll",
];
const MAX_FAST_ENTRY_BYTES: u64 = 128 * 1024 * 1024;
const MAX_FAST_TOTAL_BYTES: u64 = 256 * 1024 * 1024;

fn read_u16_le(buf: &[u8], off: usize) -> Option<u16> {
    let slice = buf.get(off..off + 2)?;
    Some(u16::from_le_bytes([slice[0], slice[1]]))
}

fn read_u32_le(buf: &[u8], off: usize) -> Option<u32> {
    let slice = buf.get(off..off + 4)?;
    Some(u32::from_le_bytes([slice[0], slice[1], slice[2], slice[3]]))
}

/// Safely extracts a verified fast-update `.zip` archive into `stage_dir` using `flate2`.
///
/// Enforces:
/// - Strict flat filename allowlist (`poolb-desktop.exe`, `poolb.exe`, `WebView2Loader.dll`).
/// - Rejects any path separator, `..`, or unknown entry.
/// - Verifies ZIP CRC-32 on every extracted file via `flate2::Crc`.
/// - Caps entry & total decompressed bytes to eliminate zip-bomb risk.
/// - Returns the SHA-256 hex digest of the extracted `poolb-desktop.exe`.
fn extract_fast_update_zip(zip_path: &Path, stage_dir: &Path) -> Result<String, String> {
    use flate2::Crc;
    use flate2::read::DeflateDecoder;
    use std::io::Write as _;

    let raw = std::fs::read(zip_path)
        .map_err(|e| format!("failed reading fast update archive: {e}"))?;
    if raw.len() < 22 {
        return Err("fast update archive is truncated".to_string());
    }

    // Locate End of Central Directory (EOCD) signature `0x06054b50` scanning backward from EOF.
    let search_start = raw.len().saturating_sub(65_557);
    let mut eocd_off = None;
    for pos in (search_start..=raw.len() - 22).rev() {
        if read_u32_le(&raw, pos) == Some(0x0605_4b50) {
            let comment_len = read_u16_le(&raw, pos + 20).unwrap_or(0) as usize;
            if pos + 22 + comment_len == raw.len() {
                eocd_off = Some(pos);
                break;
            }
        }
    }
    let eocd = eocd_off.ok_or_else(|| "invalid ZIP: EOCD signature not found".to_string())?;
    let entry_count = read_u16_le(&raw, eocd + 10).ok_or("invalid ZIP entry count")? as usize;
    let cd_size = read_u32_le(&raw, eocd + 12).ok_or("invalid ZIP CD size")? as usize;
    let cd_offset = read_u32_le(&raw, eocd + 16).ok_or("invalid ZIP CD offset")? as usize;
    let cd_end = cd_offset
        .checked_add(cd_size)
        .filter(|&end| end <= eocd)
        .ok_or_else(|| "invalid ZIP central directory bounds".to_string())?;

    if entry_count == 0 || entry_count > 16 {
        return Err(format!("unexpected fast update entry count: {entry_count}"));
    }

    // Clean and recreate staging folder cleanly.
    let _ = std::fs::remove_dir_all(stage_dir);
    std::fs::create_dir_all(stage_dir)
        .map_err(|e| format!("failed creating update staging folder: {e}"))?;

    let mut cursor = cd_offset;
    let mut total_written: u64 = 0;
    let mut desktop_exe_sha256: Option<String> = None;

    for _ in 0..entry_count {
        if cursor + 46 > cd_end || read_u32_le(&raw, cursor) != Some(0x0201_4b50) {
            let _ = std::fs::remove_dir_all(stage_dir);
            return Err("invalid ZIP central directory record".to_string());
        }
        let method = read_u16_le(&raw, cursor + 10).ok_or("invalid ZIP compression method")?;
        let expected_crc = read_u32_le(&raw, cursor + 16).ok_or("invalid ZIP CRC")?;
        let comp_size = read_u32_le(&raw, cursor + 20).ok_or("invalid ZIP compressed size")? as usize;
        let uncomp_size = read_u32_le(&raw, cursor + 24).ok_or("invalid ZIP uncompressed size")? as u64;
        let name_len = read_u16_le(&raw, cursor + 28).ok_or("invalid ZIP name len")? as usize;
        let extra_len = read_u16_le(&raw, cursor + 30).ok_or("invalid ZIP extra len")? as usize;
        let comment_len = read_u16_le(&raw, cursor + 32).ok_or("invalid ZIP comment len")? as usize;
        let local_off = read_u32_le(&raw, cursor + 42).ok_or("invalid ZIP local header offset")? as usize;

        let name_end = cursor + 46 + name_len;
        let name_bytes = raw
            .get(cursor + 46..name_end)
            .ok_or_else(|| "invalid ZIP filename slice".to_string())?;
        let entry_name = std::str::from_utf8(name_bytes)
            .map_err(|_| "invalid non-UTF8 ZIP filename".to_string())?;

        // Strict flat allowlist: reject any nested paths, traversal, or unexpected binaries!
        if entry_name.contains(['/', '\\', ':', '\0'])
            || entry_name.contains("..")
            || !ALLOWED_FAST_UPDATE_FILES.contains(&entry_name)
        {
            let _ = std::fs::remove_dir_all(stage_dir);
            return Err(format!("rejected disallowed file in update archive: '{entry_name}'"));
        }
        if uncomp_size > MAX_FAST_ENTRY_BYTES {
            let _ = std::fs::remove_dir_all(stage_dir);
            return Err(format!("update archive entry '{entry_name}' exceeds size cap"));
        }

        cursor = name_end + extra_len + comment_len;

        // Parse Local File Header (`0x04034b50`) to locate compressed payload bytes.
        if local_off + 30 > raw.len() || read_u32_le(&raw, local_off) != Some(0x0403_4b50) {
            let _ = std::fs::remove_dir_all(stage_dir);
            return Err(format!("invalid ZIP local header for '{entry_name}'"));
        }
        let local_name_len = read_u16_le(&raw, local_off + 26).unwrap_or(0) as usize;
        let local_extra_len = read_u16_le(&raw, local_off + 28).unwrap_or(0) as usize;
        let data_start = local_off + 30 + local_name_len + local_extra_len;
        let data_end = data_start
            .checked_add(comp_size)
            .filter(|&end| end <= raw.len())
            .ok_or_else(|| format!("ZIP payload out of bounds for '{entry_name}'"))?;
        let compressed = &raw[data_start..data_end];

        let out_path = stage_dir.join(entry_name);
        let mut out_file = std::fs::File::create(&out_path)
            .map_err(|e| format!("failed creating staged file '{entry_name}': {e}"))?;
        let mut crc = Crc::new();
        let mut sha = if entry_name == "poolb-desktop.exe" {
            Some(DigestContext::new(&SHA256))
        } else {
            None
        };
        let mut entry_written: u64 = 0;

        match method {
            0 => {
                // Stored (uncompressed)
                if compressed.len() as u64 > MAX_FAST_ENTRY_BYTES {
                    let _ = std::fs::remove_dir_all(stage_dir);
                    return Err(format!("stored entry '{entry_name}' exceeds size limit"));
                }
                crc.update(compressed);
                if let Some(ref mut h) = sha {
                    h.update(compressed);
                }
                out_file
                    .write_all(compressed)
                    .map_err(|e| format!("failed writing staged '{entry_name}': {e}"))?;
                entry_written = compressed.len() as u64;
            }
            8 => {
                // Deflate (standard ZIP compression)
                let mut decoder = DeflateDecoder::new(compressed).take(MAX_FAST_ENTRY_BYTES + 1);
                let mut buf = [0u8; 64 * 1024];
                loop {
                    let n = decoder
                        .read(&mut buf)
                        .map_err(|e| format!("failed decompressing '{entry_name}': {e}"))?;
                    if n == 0 {
                        break;
                    }
                    entry_written = entry_written.saturating_add(n as u64);
                    if entry_written > MAX_FAST_ENTRY_BYTES {
                        let _ = std::fs::remove_dir_all(stage_dir);
                        return Err(format!("decompressed '{entry_name}' exceeded size limit"));
                    }
                    crc.update(&buf[..n]);
                    if let Some(ref mut h) = sha {
                        h.update(&buf[..n]);
                    }
                    out_file
                        .write_all(&buf[..n])
                        .map_err(|e| format!("failed writing staged '{entry_name}': {e}"))?;
                }
            }
            other => {
                let _ = std::fs::remove_dir_all(stage_dir);
                return Err(format!("unsupported ZIP compression method {other} for '{entry_name}'"));
            }
        }
        out_file
            .flush()
            .map_err(|e| format!("failed flushing staged '{entry_name}': {e}"))?;
        drop(out_file);

        if entry_written != uncomp_size || crc.sum() != expected_crc {
            let _ = std::fs::remove_dir_all(stage_dir);
            return Err(format!("CRC-32 or size mismatch while extracting '{entry_name}'"));
        }
        total_written = total_written.saturating_add(entry_written);
        if total_written > MAX_FAST_TOTAL_BYTES {
            let _ = std::fs::remove_dir_all(stage_dir);
            return Err("total extracted update size exceeded safety cap".to_string());
        }
        if let Some(h) = sha {
            desktop_exe_sha256 = Some(hex::encode(h.finish().as_ref()));
        }
    }

    desktop_exe_sha256.ok_or_else(|| {
        let _ = std::fs::remove_dir_all(stage_dir);
        "fast update archive did not contain poolb-desktop.exe".to_string()
    })
}

fn launch_fast_apply_helper(
    staged_exe: &Path,
    old_pid: u32,
    target_dir: &Path,
    stage_dir: &Path,
    version: &str,
) -> Result<(), String> {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt as _;
        use std::process::Stdio;
        const CREATE_NEW_PROCESS_GROUP: u32 = 0x0000_0200;

        std::process::Command::new(staged_exe)
            .arg("--apply-update")
            .arg("--pid")
            .arg(old_pid.to_string())
            .arg("--target-dir")
            .arg(target_dir)
            .arg("--stage-dir")
            .arg(stage_dir)
            .arg("--version")
            .arg(version)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .creation_flags(CREATE_NEW_PROCESS_GROUP)
            .spawn()
            .map_err(|e| format!("failed to launch fast update helper: {e}"))?;
        Ok(())
    }
    #[cfg(not(windows))]
    {
        let _ = (staged_exe, old_pid, target_dir, stage_dir, version);
        Err("Fast atomic self-update is only implemented on Windows.".to_string())
    }
}

struct ApplyLog {
    started: Instant,
    lines: Vec<String>,
}

impl ApplyLog {
    fn new(old_pid: u32, target_dir: &Path, stage_dir: &Path, version: &str) -> Self {
        let mut s = Self {
            started: Instant::now(),
            lines: Vec::with_capacity(12),
        };
        s.record(format!(
            "start version={version} helper_pid={} old_pid={old_pid} target={} stage={}",
            std::process::id(),
            target_dir.display(),
            stage_dir.display()
        ));
        s
    }

    fn record(&mut self, msg: impl Into<String>) {
        self.lines.push(format!(
            "[+{:>5}ms] {}",
            self.started.elapsed().as_millis(),
            msg.into()
        ));
    }

    fn flush(&self) {
        let dir = update_temp_dir();
        let _ = std::fs::create_dir_all(&dir);
        let _ = std::fs::write(dir.join("last-apply.log"), self.lines.join("\n") + "\n");
    }
}

/// Runs inside the newly pre-extracted binary (`--apply-update`) before Tokio/Tauri/WebView2.
///
/// 1. Waits via Win32 `WaitForSingleObject` for `old_pid` to exit (microsecond wakeup).
/// 2. Atomically swaps `poolb-desktop.exe` (+ `poolb.exe` + changed `WebView2Loader.dll`) with
///    automatic rollback on any I/O failure.
/// 3. Updates Windows Uninstall `DisplayVersion` registry key (if present) and PATH CLI binary.
/// 4. Directly launches the newly installed `poolb-desktop.exe` (~200ms total wall clock).
pub fn run_apply_update_helper(
    old_pid: u32,
    target_dir: &Path,
    stage_dir: &Path,
    version: &str,
) -> Result<(), String> {
    let mut log = ApplyLog::new(old_pid, target_dir, stage_dir, version);
    let res = run_apply_update_helper_inner(old_pid, target_dir, stage_dir, version, &mut log);
    match &res {
        Ok(()) => log.record("done status=ok"),
        Err(e) => log.record(format!("done status=err error={e}")),
    }
    log.flush();
    res
}

fn run_apply_update_helper_inner(
    old_pid: u32,
    target_dir: &Path,
    stage_dir: &Path,
    version: &str,
    log: &mut ApplyLog,
) -> Result<(), String> {
    let _ = sanitize_nsis_install_dir(target_dir)?;
    let _ = sanitize_nsis_install_dir(stage_dir)?;
    let staged_desktop = stage_dir.join("poolb-desktop.exe");
    if !staged_desktop.is_file() {
        return Err("staged poolb-desktop.exe not found".to_string());
    }

    // 1. Wait for old Poolb Mail process to terminate cleanly (zero polling delay).
    #[cfg(windows)]
    if old_pid > 0 {
        wait_for_process_exit(old_pid, 8_000);
        log.record("old_pid_exited");
    }

    let live_desktop = target_dir.join("poolb-desktop.exe");
    let default_old = target_dir.join("poolb-desktop.exe.old");
    let old_desktop = if default_old.exists() && std::fs::remove_file(&default_old).is_err() {
        target_dir.join(format!("poolb-desktop.exe.old.{}", std::process::id()))
    } else {
        default_old
    };
    let new_desktop = target_dir.join("poolb-desktop.exe.new");
    let _ = std::fs::remove_file(&new_desktop);

    // 2. Rename live poolb-desktop.exe -> .old (retried at 15ms intervals up to 3s for transient locks).
    let had_existing = live_desktop.exists();
    if had_existing {
        let mut renamed = false;
        let mut last_err = None;
        for _ in 0..200 {
            match std::fs::rename(&live_desktop, &old_desktop) {
                Ok(()) => {
                    renamed = true;
                    break;
                }
                Err(e) => {
                    last_err = Some(e);
                    std::thread::sleep(Duration::from_millis(15));
                }
            }
        }
        if !renamed {
            log.record(format!("rename_live_failed err={last_err:?}"));
            let _ = spawn_relaunch_desktop(&live_desktop, target_dir);
            return Err("timed out waiting for poolb-desktop.exe to unlock".to_string());
        }
        log.record("renamed_live_to_old");
    }

    // 3. Move staged poolb-desktop.exe into place via O(1) same-volume NTFS rename (~0.3ms, zero
    //    bytes copied). Retries briefly and falls back to copy+rename if cross-volume or filtered.
    let mut swapped = false;
    let mut swap_err = None;
    for attempt in 0..30 {
        let res = if attempt == 0 {
            std::fs::rename(&staged_desktop, &live_desktop).or_else(|_| {
                std::fs::copy(&staged_desktop, &new_desktop)
                    .and_then(|_| std::fs::rename(&new_desktop, &live_desktop))
            })
        } else {
            let _ = std::fs::remove_file(&new_desktop);
            std::fs::copy(&staged_desktop, &new_desktop)
                .and_then(|_| std::fs::rename(&new_desktop, &live_desktop))
        };
        match res {
            Ok(()) => {
                swapped = true;
                break;
            }
            Err(e) => {
                swap_err = Some(e);
                std::thread::sleep(Duration::from_millis(20));
            }
        }
    }
    if !swapped {
        let _ = std::fs::remove_file(&new_desktop);
        if had_existing {
            let _ = std::fs::rename(&old_desktop, &live_desktop);
            let _ = spawn_relaunch_desktop(&live_desktop, target_dir);
        }
        return Err(format!("failed swapping poolb-desktop.exe: {swap_err:?}"));
    }
    log.record("swapped_desktop_exe");

    // 4. Swap poolb.exe (atomic same-volume rename, ~0.3ms) + refresh PATH copy if installed.
    let staged_cli = stage_dir.join("poolb.exe");
    if staged_cli.is_file() {
        let live_cli = target_dir.join("poolb.exe");
        let old_cli = target_dir.join("poolb.exe.old");
        let _ = std::fs::remove_file(&old_cli);
        if live_cli.exists() {
            let _ = std::fs::rename(&live_cli, &old_cli);
        }
        if std::fs::rename(&staged_cli, &live_cli).is_err() {
            let _ = std::fs::copy(&staged_cli, &live_cli);
        }
        // Best-effort sync of `%LOCALAPPDATA%\PoolbMail\bin\poolb.exe` if user installed CLI on PATH.
        if let Some(bin_dir) = crate::cli_path::cli_bin_dir() {
            let path_cli = bin_dir.join("poolb.exe");
            if path_cli.is_file() && live_cli.is_file() {
                let tmp = bin_dir.join("poolb.exe.tmp");
                if std::fs::copy(&live_cli, &tmp).is_ok() {
                    let _ = std::fs::rename(&tmp, &path_cli);
                }
            }
        }
        log.record("swapped_cli_exe");
    }

    // 5. Swap WebView2Loader.dll ONLY if its size differs (skips in 0ms on 99.9% of updates).
    let staged_dll = stage_dir.join("WebView2Loader.dll");
    if staged_dll.is_file() {
        let live_dll = target_dir.join("WebView2Loader.dll");
        let needs_dll = match (std::fs::metadata(&staged_dll), std::fs::metadata(&live_dll)) {
            (Ok(s), Ok(l)) => s.len() != l.len(),
            (Ok(_), Err(_)) => true,
            _ => false,
        };
        if needs_dll {
            let old_dll = target_dir.join("WebView2Loader.dll.old");
            let _ = std::fs::remove_file(&old_dll);
            if live_dll.exists() {
                let _ = std::fs::rename(&live_dll, &old_dll);
            }
            if std::fs::rename(&staged_dll, &live_dll).is_err() {
                let _ = std::fs::copy(&staged_dll, &live_dll);
            }
            log.record("swapped_webview2_dll");
        }
    }

    // 6. Keep Windows "Installed Apps" version in sync (~0.2ms).
    #[cfg(windows)]
    update_uninstall_display_version(version);

    // 7. Launch freshly updated Poolb Mail immediately and bring it to the foreground.
    #[cfg(windows)]
    allow_set_foreground_window();
    let relaunched_pid = spawn_relaunch_desktop(&live_desktop, target_dir)?;
    log.record(format!("relaunched pid={relaunched_pid}"));
    Ok(())
}

fn spawn_relaunch_desktop(exe: &Path, work_dir: &Path) -> Result<u32, String> {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt as _;
        use std::process::Stdio;
        const CREATE_NEW_PROCESS_GROUP: u32 = 0x0000_0200;

        let child = std::process::Command::new(exe)
            .current_dir(work_dir)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .creation_flags(CREATE_NEW_PROCESS_GROUP)
            .spawn()
            .map_err(|e| format!("failed to relaunch updated Poolb Mail: {e}"))?;
        Ok(child.id())
    }
    #[cfg(not(windows))]
    {
        let _ = (exe, work_dir);
        Ok(0)
    }
}

#[cfg(windows)]
fn allow_set_foreground_window() {
    use ::windows::Win32::UI::WindowsAndMessaging::{ASFW_ANY, AllowSetForegroundWindow};
    // SAFETY: plain Win32 call granting foreground activation rights to the spawned relaunch.
    unsafe {
        let _ = AllowSetForegroundWindow(ASFW_ANY);
    }
}

/// Cleans leftover `.old` binaries and `.update-staging` after a successful fast atomic update.
pub fn cleanup_post_update_artifacts() {
    let Ok(exe) = std::env::current_exe() else {
        return;
    };
    let Some(dir) = exe.parent() else {
        return;
    };
    if let Ok(entries) = std::fs::read_dir(dir) {
        for entry in entries.flatten() {
            let name = entry.file_name();
            let lower = name.to_string_lossy().to_ascii_lowercase();
            if lower == "poolb-desktop.exe.new"
                || lower.starts_with("poolb-desktop.exe.old")
                || lower.starts_with("poolb.exe.old")
                || lower.starts_with("webview2loader.dll.old")
            {
                let _ = std::fs::remove_file(entry.path());
            }
        }
    }

    // Only delete `.update-staging` when no pending newer fast update is staged.
    let stage_dir = dir.join(".update-staging");
    if stage_dir.is_dir() {
        let has_pending_fast = std::fs::read(update_temp_dir().join(STAGED_META_FILE))
            .ok()
            .and_then(|b| serde_json::from_slice::<StagedUpdate>(&b).ok())
            .is_some_and(|s| s.fast_update);
        if !has_pending_fast && std::fs::remove_dir_all(&stage_dir).is_err() {
            std::thread::sleep(Duration::from_millis(250));
            let _ = std::fs::remove_dir_all(&stage_dir);
        }
    }
}

#[cfg(windows)]
fn wait_for_process_exit(pid: u32, timeout_ms: u32) {
    use ::windows::Win32::Foundation::CloseHandle;
    use ::windows::Win32::System::Threading::{
        OpenProcess, PROCESS_SYNCHRONIZE, WaitForSingleObject,
    };

    // SAFETY: `OpenProcess` with `PROCESS_SYNCHRONIZE` returns a handle we wait on and close.
    unsafe {
        if let Ok(handle) = OpenProcess(PROCESS_SYNCHRONIZE, false, pid) {
            let _ = WaitForSingleObject(handle, timeout_ms);
            let _ = CloseHandle(handle);
        }
    }
}

#[cfg(windows)]
fn update_uninstall_display_version(version: &str) {
    use ::windows::Win32::Foundation::ERROR_SUCCESS;
    use ::windows::Win32::System::Registry::{
        HKEY, HKEY_CURRENT_USER, KEY_SET_VALUE, REG_SZ, RegCloseKey, RegOpenKeyExW, RegSetValueExW,
    };
    use ::windows::core::PCWSTR;

    let clean = version.trim().trim_start_matches(['v', 'V']);
    if clean.is_empty() || clean.contains('\0') {
        return;
    }
    let subkey: Vec<u16> = r"Software\Microsoft\Windows\CurrentVersion\Uninstall\Poolb Mail"
        .encode_utf16()
        .chain(std::iter::once(0))
        .collect();
    let val_name: Vec<u16> = "DisplayVersion"
        .encode_utf16()
        .chain(std::iter::once(0))
        .collect();
    let val_data: Vec<u16> = clean
        .encode_utf16()
        .chain(std::iter::once(0))
        .collect();
    let mut hkey = HKEY::default();
    // SAFETY: null-terminated UTF-16 slices live for the entire duration of the Win32 calls.
    unsafe {
        if RegOpenKeyExW(
            HKEY_CURRENT_USER,
            PCWSTR(subkey.as_ptr()),
            None,
            KEY_SET_VALUE,
            &mut hkey,
        ) == ERROR_SUCCESS
        {
            let bytes = std::slice::from_raw_parts(
                val_data.as_ptr().cast::<u8>(),
                val_data.len() * std::mem::size_of::<u16>(),
            );
            let _ = RegSetValueExW(hkey, PCWSTR(val_name.as_ptr()), None, REG_SZ, Some(bytes));
            let _ = RegCloseKey(hkey);
        }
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
            fast_update: None,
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
            fast_update: None,
            platforms: Default::default(),
        };
        assert!(
            parse_manifest_result("0.1.0", UpdateChannel::Stable, manifest, Some(&pubkey_hex))
                .is_err()
        );
    }

    #[test]
    fn sanitize_nsis_dir_accepts_spaces_and_rejects_injection() {
        assert_eq!(
            sanitize_nsis_install_dir(Path::new(r"C:\Users\zando\AppData\Local\Poolb Mail\"))
                .unwrap(),
            r"C:\Users\zando\AppData\Local\Poolb Mail"
        );
        assert!(sanitize_nsis_install_dir(Path::new("relative\\dir")).is_err());
        assert!(sanitize_nsis_install_dir(Path::new(r"C:\")).is_err());
        assert!(sanitize_nsis_install_dir(Path::new(r#"C:\Bad"Dir"#)).is_err());
        assert!(sanitize_nsis_install_dir(Path::new(r"C:\Users\..\Evil")).is_err());
    }

    #[test]
    fn reconcile_restores_newer_staged_and_cleans_up_after_upgrade() {
        let base = std::env::temp_dir().join(format!(
            "poolb-updater-test-{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&base);
        std::fs::create_dir_all(&base).unwrap();

        let asset = "Poolb-Mail-1.1.0-x64-setup.exe";
        let exe_path = base.join(asset);
        let payload = b"fake-nsis-installer-payload";
        std::fs::write(&exe_path, payload).unwrap();
        let digest = sha256_hex(payload);

        // 1. Staged update newer than 1.0.3 should be restored with canonical path inside `base`.
        let staged = StagedUpdate {
            version: "1.1.0".into(),
            asset_name: asset.into(),
            installer_path: r"C:\evil\ignored.exe".into(),
            sha256: digest.clone(),
            total_bytes: payload.len() as u64,
            prepared_at: "2026-12-27T00:00:00Z".into(),
            fast_update: false,
            staged_dir: None,
            staged_exe_sha256: None,
        };
        std::fs::write(
            base.join(STAGED_META_FILE),
            serde_json::to_vec(&staged).unwrap(),
        )
        .unwrap();

        let (restored, recently) = reconcile_update_dir(&base, "1.0.3");
        let restored = restored.expect("should restore newer staged update");
        assert_eq!(restored.version, "1.1.0");
        assert_eq!(restored.installer_path, exe_path.to_string_lossy());
        assert!(recently.is_none());

        // 2. After upgrade to 1.1.0 with applied.json, installer is deleted and toast info emitted.
        let marker = AppliedUpdateMarker {
            from_version: "1.0.3".into(),
            to_version: "1.1.0".into(),
            asset_name: asset.into(),
        };
        std::fs::write(
            base.join(APPLIED_MARKER_FILE),
            serde_json::to_vec(&marker).unwrap(),
        )
        .unwrap();

        let (after_staged, after_recent) = reconcile_update_dir(&base, "1.1.0");
        assert!(after_staged.is_none());
        let recent = after_recent.expect("should report recently updated");
        assert_eq!(recent.from_version, "1.0.3");
        assert_eq!(recent.to_version, "1.1.0");
        assert!(!exe_path.exists(), "installer should be cleaned up post-upgrade");
        assert!(!base.join(STAGED_META_FILE).exists());
        assert!(!base.join(APPLIED_MARKER_FILE).exists());

        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn resolve_install_dir_requires_sibling_uninstaller() {
        let base = std::env::temp_dir().join(format!(
            "poolb-install-dir-test-{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&base);
        std::fs::create_dir_all(&base).unwrap();
        let exe = base.join("poolb-desktop.exe");
        std::fs::write(&exe, b"exe").unwrap();

        // Standalone folder (no uninstall.exe) -> None.
        assert!(resolve_silent_install_dir(&exe).is_none());

        // Installed folder (has uninstall.exe) -> Some(base).
        std::fs::write(base.join("uninstall.exe"), b"uninst").unwrap();
        assert_eq!(resolve_silent_install_dir(&exe), Some(base.clone()));

        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn applying_flag_tracks_handoff_state() {
        let st = UpdaterState::new("1.0.7");
        assert!(!st.is_applying());
        st.applying.store(true, AtomicOrdering::SeqCst);
        assert!(st.is_applying());
        st.applying.store(false, AtomicOrdering::SeqCst);
        assert!(!st.is_applying());
    }

    fn build_test_zip(entries: &[(&str, &[u8], bool)]) -> Vec<u8> {
        use flate2::Crc;
        use flate2::Compression;
        use flate2::write::DeflateEncoder;
        use std::io::Write as _;

        let mut buf = Vec::new();
        let mut cd = Vec::new();

        for &(name, data, deflate) in entries {
            let local_off = buf.len() as u32;
            let mut crc = Crc::new();
            crc.update(data);
            let crc_val = crc.sum();
            let (method, payload): (u16, Vec<u8>) = if deflate {
                let mut enc = DeflateEncoder::new(Vec::new(), Compression::fast());
                enc.write_all(data).unwrap();
                (8, enc.finish().unwrap())
            } else {
                (0, data.to_vec())
            };
            let name_bytes = name.as_bytes();

            // Local file header
            buf.extend_from_slice(&0x0403_4b50u32.to_le_bytes());
            buf.extend_from_slice(&20u16.to_le_bytes());
            buf.extend_from_slice(&0u16.to_le_bytes());
            buf.extend_from_slice(&method.to_le_bytes());
            buf.extend_from_slice(&0u16.to_le_bytes());
            buf.extend_from_slice(&0u16.to_le_bytes());
            buf.extend_from_slice(&crc_val.to_le_bytes());
            buf.extend_from_slice(&(payload.len() as u32).to_le_bytes());
            buf.extend_from_slice(&(data.len() as u32).to_le_bytes());
            buf.extend_from_slice(&(name_bytes.len() as u16).to_le_bytes());
            buf.extend_from_slice(&0u16.to_le_bytes());
            buf.extend_from_slice(name_bytes);
            buf.extend_from_slice(&payload);

            // Central directory entry
            cd.extend_from_slice(&0x0201_4b50u32.to_le_bytes());
            cd.extend_from_slice(&20u16.to_le_bytes());
            cd.extend_from_slice(&20u16.to_le_bytes());
            cd.extend_from_slice(&0u16.to_le_bytes());
            cd.extend_from_slice(&method.to_le_bytes());
            cd.extend_from_slice(&0u16.to_le_bytes());
            cd.extend_from_slice(&0u16.to_le_bytes());
            cd.extend_from_slice(&crc_val.to_le_bytes());
            cd.extend_from_slice(&(payload.len() as u32).to_le_bytes());
            cd.extend_from_slice(&(data.len() as u32).to_le_bytes());
            cd.extend_from_slice(&(name_bytes.len() as u16).to_le_bytes());
            cd.extend_from_slice(&0u16.to_le_bytes());
            cd.extend_from_slice(&0u16.to_le_bytes());
            cd.extend_from_slice(&0u16.to_le_bytes());
            cd.extend_from_slice(&0u16.to_le_bytes());
            cd.extend_from_slice(&0u32.to_le_bytes());
            cd.extend_from_slice(&local_off.to_le_bytes());
            cd.extend_from_slice(name_bytes);
        }

        let cd_off = buf.len() as u32;
        buf.extend_from_slice(&cd);

        // End of Central Directory
        buf.extend_from_slice(&0x0605_4b50u32.to_le_bytes());
        buf.extend_from_slice(&0u16.to_le_bytes());
        buf.extend_from_slice(&0u16.to_le_bytes());
        buf.extend_from_slice(&(entries.len() as u16).to_le_bytes());
        buf.extend_from_slice(&(entries.len() as u16).to_le_bytes());
        buf.extend_from_slice(&(cd.len() as u32).to_le_bytes());
        buf.extend_from_slice(&cd_off.to_le_bytes());
        buf.extend_from_slice(&0u16.to_le_bytes());
        buf
    }

    #[test]
    fn fast_update_zip_extracts_verified_allowlisted_files_and_rejects_traversal() {
        let base = std::env::temp_dir().join(format!("poolb-fastzip-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        std::fs::create_dir_all(&base).unwrap();

        let desktop_bytes = b"MZ-new-poolb-desktop-payload-v1.0.7";
        let cli_bytes = b"MZ-new-poolb-cli-payload-v1.0.7";
        let good_zip = base.join("Poolb-Mail-1.0.7-x64-update.zip");
        std::fs::write(
            &good_zip,
            build_test_zip(&[
                ("poolb-desktop.exe", desktop_bytes, true),
                ("poolb.exe", cli_bytes, false),
            ]),
        )
        .unwrap();

        let stage = base.join(".update-staging");
        let sha = extract_fast_update_zip(&good_zip, &stage).expect("valid zip should extract");
        assert_eq!(sha, sha256_hex(desktop_bytes));
        assert_eq!(std::fs::read(stage.join("poolb-desktop.exe")).unwrap(), desktop_bytes);
        assert_eq!(std::fs::read(stage.join("poolb.exe")).unwrap(), cli_bytes);

        // Traversal / unexpected filename must be rejected cleanly
        let evil_zip = base.join("evil.zip");
        std::fs::write(
            &evil_zip,
            build_test_zip(&[
                ("poolb-desktop.exe", desktop_bytes, true),
                ("../evil.dll", b"pwn", false),
            ]),
        )
        .unwrap();
        assert!(extract_fast_update_zip(&evil_zip, &base.join("evil-stage")).is_err());

        // Fast update manifest selection prefers fast_update zip when writable
        let zip_url = "https://github.com/almalkydev/poolb-mail/releases/download/v1.0.7/Poolb-Mail-1.0.7-x64-update.zip";
        let exe_url = "https://github.com/almalkydev/poolb-mail/releases/download/v1.0.7/Poolb-Mail-1.0.7-x64-setup.exe";
        let manifest = LatestManifest {
            version: "1.0.7".into(),
            notes: None,
            pub_date: None,
            release_name: None,
            release_url: None,
            asset_name: Some("Poolb-Mail-1.0.7-x64-setup.exe".into()),
            asset_size: Some(100),
            url: Some(exe_url.into()),
            sha256: Some("a".repeat(64)),
            signature: None,
            fast_update: Some(ManifestPlatform {
                url: zip_url.into(),
                sha256: Some("b".repeat(64)),
                signature: None,
                asset_name: Some("Poolb-Mail-1.0.7-x64-update.zip".into()),
                asset_size: Some(90),
            }),
            platforms: Default::default(),
        };
        let picked_fast =
            parse_manifest_result_with_fast("1.0.6", UpdateChannel::Stable, manifest, None, true)
                .unwrap();
        assert_eq!(picked_fast.asset_name.as_deref(), Some("Poolb-Mail-1.0.7-x64-update.zip"));
        assert_eq!(picked_fast.sha256.as_deref(), Some("b".repeat(64).as_str()));

        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn bounded_shutdown_from_plain_os_thread_never_panics() {
        // Regression test for the fatal 0xc0000409 crash when `tokio::time::timeout` was
        // constructed on a bare OS thread before entering `tauri::async_runtime::block_on`.
        // Exercises a REAL `AppState` (SQLite WAL + MailEngine + McpServer) on a non-Tokio thread.
        let tmp = std::env::temp_dir().join(format!("poolb-shutdown-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&tmp);
        std::fs::create_dir_all(&tmp).unwrap();

        let state = tauri::async_runtime::block_on(async {
            let st = AppState::build(tmp.clone(), crate::state::VaultMode::InMemory).unwrap();
            st.start_services().await.unwrap();
            st
        });

        let completed = Arc::new(AtomicBool::new(false));
        let done_clone = Arc::clone(&completed);
        std::thread::spawn(move || {
            crate::sync::shutdown_idle_watchers();
            block_on_bounded(Duration::from_millis(250), async move {
                state.mail.shutdown();
                let _ = state.mcp.stop_http().await;
                let db = Arc::clone(&state.db);
                let _ = tokio::task::spawn_blocking(move || db.shutdown()).await;
                done_clone.store(true, AtomicOrdering::SeqCst);
            });
            // Also verify timeout expiration completes cleanly without panicking.
            block_on_bounded(Duration::from_millis(20), async {
                tokio::time::sleep(Duration::from_secs(5)).await;
            });
        })
        .join()
        .expect("bounded shutdown on bare OS thread must never panic");

        assert!(completed.load(AtomicOrdering::SeqCst));
        let _ = std::fs::remove_dir_all(&tmp);
    }
}
