//! Local CLI Agent Client Protocol (ACP) adapter for all 6 subscription CLI agents:
//! Claude Code, Codex, Antigravity (`agy`), Grok CLI, fx, and OpenCode.
//!
//! Security & process hygiene:
//! - Spawns each session in a fresh temp working directory (`%TEMP%\poolb-ai-<uuid>`), removed on drop.
//! - On Windows, binds every child process into a Win32 Job Object configured with
//!   `JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE` so no orphan child process trees ever leak.
//! - Exposes an ephemeral `127.0.0.1:0/mcp` loopback callback server guarded by a per-session
//!   CSPRNG Bearer token when tools are registered.
//! - Rejects EVERY `session/request_permission` call except registered `poolb` mail/calendar tools.

use std::collections::HashSet;
use std::future::Future;
use std::net::{Ipv4Addr, SocketAddr};
use std::path::{Path, PathBuf};
use std::pin::Pin;
use std::process::Stdio;
use std::sync::{Arc, LazyLock};
use std::time::Duration;

use axum::extract::{DefaultBodyLimit, State};
use axum::http::{HeaderMap, StatusCode, header};
use axum::routing::post;
use axum::{Json, Router};
use regex::Regex;
use secrecy::{ExposeSecret, SecretString};
use serde_json::{Value, json};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::net::TcpListener;
use tokio::process::{Child, Command};
use tokio::sync::mpsc;
use tokio_util::sync::CancellationToken;

use poolb_core::crypto::{constant_time_token_eq, generate_bearer_token};
use poolb_core::{AiProviderKind, AiProviderStatus};

use super::{LlmRequest, LlmResponse, LlmStreamDelta, LlmToolDefinition, ProviderError};

/// Callback used by ephemeral ACP loopback MCP server to invoke Poolb tools.
pub type AcpToolHandler = Arc<
    dyn Fn(String, Value) -> Pin<Box<dyn Future<Output = Result<String, String>> + Send>>
        + Send
        + Sync,
>;

static RE_ANSI: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"\x1b\[[0-9;?]*[A-Za-z]").expect("valid ANSI regex"));

/// Discovered ACP binary + launch specification.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AcpLaunchSpec {
    pub provider: AiProviderKind,
    pub detected_binary: PathBuf,
    pub command: PathBuf,
    pub args: Vec<String>,
}

/// Returns the primary CLI executable name used to detect installation of an ACP provider.
#[must_use]
pub const fn acp_detected_binary_name(provider: AiProviderKind) -> Option<&'static str> {
    match provider {
        AiProviderKind::ClaudeCode => Some("claude"),
        AiProviderKind::Codex => Some("codex"),
        AiProviderKind::Antigravity => Some("agy"),
        AiProviderKind::GrokCli => Some("grok"),
        AiProviderKind::Fx => Some("fx"),
        AiProviderKind::OpenCode => Some("opencode"),
        _ => None,
    }
}

/// Returns human-friendly CLI login instructions when an ACP provider reports `SignedOut`.
#[must_use]
pub const fn acp_login_instructions(provider: AiProviderKind) -> &'static str {
    match provider {
        AiProviderKind::ClaudeCode => "Run `claude login` in a terminal to sign in to Claude Code.",
        AiProviderKind::Codex => "Run `codex login` in a terminal to sign in to Codex.",
        AiProviderKind::Antigravity => {
            "Open Antigravity or run `agy login` in a terminal to sign in."
        }
        AiProviderKind::GrokCli => "Run `grok auth login` in a terminal to sign in to Grok CLI.",
        AiProviderKind::Fx => "Run `fx login` in a terminal to sign in to fx.",
        AiProviderKind::OpenCode => "Run `opencode auth login` in a terminal to sign in.",
        _ => "Sign in to your CLI agent in a terminal and try again.",
    }
}

/// Collects candidate binary search directories (`PATH` plus well-known Windows CLI locations).
#[must_use]
pub fn candidate_search_dirs() -> Vec<PathBuf> {
    let mut dirs_out = Vec::new();
    let mut seen = HashSet::new();

    if let Some(path_var) = std::env::var_os("PATH") {
        for dir in std::env::split_paths(&path_var) {
            if !dir.as_os_str().is_empty() && seen.insert(dir.clone()) {
                dirs_out.push(dir);
            }
        }
    }

    #[cfg(windows)]
    {
        let mut extras: Vec<PathBuf> = Vec::new();
        if let Ok(appdata) = std::env::var("APPDATA") {
            extras.push(PathBuf::from(&appdata).join("npm"));
        }
        if let Ok(local_appdata) = std::env::var("LOCALAPPDATA") {
            extras.push(PathBuf::from(&local_appdata).join("pnpm"));
            extras.push(
                PathBuf::from(&local_appdata)
                    .join("Programs")
                    .join("Antigravity")
                    .join("bin"),
            );
        }
        if let Ok(profile) = std::env::var("USERPROFILE") {
            let p = PathBuf::from(&profile);
            extras.push(p.join(".local").join("bin"));
            extras.push(p.join(".bun").join("bin"));
            extras.push(p.join(".volta").join("bin"));
            extras.push(p.join(".grok").join("bin"));
            extras.push(p.join(".opencode").join("bin"));
            extras.push(p.join("scoop").join("shims"));
        }
        if let Ok(program_files) = std::env::var("ProgramFiles") {
            extras.push(PathBuf::from(program_files).join("nodejs"));
        }
        for dir in extras {
            if seen.insert(dir.clone()) {
                dirs_out.push(dir);
            }
        }
    }

    #[cfg(not(windows))]
    {
        if let Some(home) = dirs::home_dir() {
            for rel in [
                ".local/bin",
                ".bun/bin",
                ".volta/bin",
                ".grok/bin",
                ".opencode/bin",
            ] {
                let p = home.join(rel);
                if seen.insert(p.clone()) {
                    dirs_out.push(p);
                }
            }
        }
    }

    dirs_out
}

/// Locates an executable by name across `search_dirs` (checking `.exe`, `.cmd`, `.bat` on Windows).
#[must_use]
pub fn find_binary_in_dirs(name: &str, search_dirs: &[PathBuf]) -> Option<PathBuf> {
    #[cfg(windows)]
    let exts: &[&str] = &["exe", "cmd", "bat", ""];
    #[cfg(not(windows))]
    let exts: &[&str] = &[""];

    for dir in search_dirs {
        for ext in exts {
            let candidate = if ext.is_empty() {
                dir.join(name)
            } else {
                dir.join(format!("{name}.{ext}"))
            };
            if candidate.is_file() {
                return Some(candidate);
            }
        }
    }
    None
}

/// Locates an executable on the system `PATH` and well-known Windows directories.
#[must_use]
pub fn find_binary(name: &str) -> Option<PathBuf> {
    let dirs = candidate_search_dirs();
    find_binary_in_dirs(name, &dirs)
}

/// Discovers whether an ACP CLI provider is installed and resolves its launch command.
#[must_use]
pub fn discover_acp_provider(provider: AiProviderKind) -> Option<AcpLaunchSpec> {
    let dirs = candidate_search_dirs();
    discover_acp_provider_in_dirs(provider, &dirs)
}

/// Deterministic directory-injectable discovery helper (used in tests and production).
#[must_use]
pub fn discover_acp_provider_in_dirs(
    provider: AiProviderKind,
    search_dirs: &[PathBuf],
) -> Option<AcpLaunchSpec> {
    let primary = acp_detected_binary_name(provider)?;
    let detected_binary = find_binary_in_dirs(primary, search_dirs)?;

    let (command, args) = match provider {
        AiProviderKind::ClaudeCode => {
            if let Some(acp_bin) = find_binary_in_dirs("claude-agent-acp", search_dirs) {
                (acp_bin, vec![])
            } else {
                let npx = find_binary_in_dirs("npx", search_dirs)?;
                (
                    npx,
                    vec![
                        "-y".to_string(),
                        "@agentclientprotocol/claude-agent-acp".to_string(),
                    ],
                )
            }
        }
        AiProviderKind::Codex => {
            if let Some(acp_bin) = find_binary_in_dirs("codex-acp", search_dirs) {
                (acp_bin, vec![])
            } else {
                let npx = find_binary_in_dirs("npx", search_dirs)?;
                (
                    npx,
                    vec!["-y".to_string(), "@agentclientprotocol/codex-acp".to_string()],
                )
            }
        }
        AiProviderKind::Antigravity => (
            detected_binary.clone(),
            vec![
                "acp".to_string(),
                "--sandbox".to_string(),
                "--app-data-dir".to_string(),
                "poolb".to_string(),
            ],
        ),
        AiProviderKind::GrokCli => (
            detected_binary.clone(),
            vec!["agent".to_string(), "stdio".to_string()],
        ),
        AiProviderKind::Fx => (detected_binary.clone(), vec!["acp".to_string()]),
        AiProviderKind::OpenCode => (detected_binary.clone(), vec!["acp".to_string()]),
        _ => return None,
    };

    Some(AcpLaunchSpec {
        provider,
        detected_binary,
        command,
        args,
    })
}

/// Returns installation readiness status for a local ACP CLI provider.
#[must_use]
pub fn acp_provider_status(provider: AiProviderKind) -> AiProviderStatus {
    if discover_acp_provider(provider).is_some() {
        AiProviderStatus::Ready
    } else {
        AiProviderStatus::NotInstalled
    }
}

/// Strips ANSI escape sequences from CLI stderr or JSON-RPC error strings.
#[must_use]
pub fn strip_ansi(input: &str) -> String {
    RE_ANSI.replace_all(input, "").into_owned()
}

/// Checks whether a JSON-RPC error code or message indicates the local CLI is signed out.
#[must_use]
pub fn is_signed_out_error(code: Option<i64>, message: &str) -> bool {
    if code == Some(-32000) {
        return true;
    }
    let lower = strip_ansi(message).to_ascii_lowercase();
    lower.contains("not logged in")
        || lower.contains("sign in")
        || lower.contains("signed out")
        || lower.contains("authentication required")
        || lower.contains("unauthorized")
        || lower.contains("please login")
        || lower.contains("run `claude login`")
        || lower.contains("api key missing")
}

/// Strict ACP permission gate: returns `true` ONLY if `tool_name` refers to one of the
/// Poolb-registered tools served by our ephemeral `poolb` MCP server.
#[must_use]
pub fn is_poolb_tool(tool_name: &str, registered_tools: &HashSet<String>) -> bool {
    let trimmed = tool_name.trim();
    if trimmed.is_empty() {
        return false;
    }
    let lower = trimmed.to_ascii_lowercase();

    // Accept namespaced forms: `mcp__poolb__<tool>`, `poolb__<tool>`, `poolb:<tool>`, `poolb/<tool>`, `poolb.<tool>`
    let prefixes = [
        "mcp__poolb__",
        "mcp_poolb_",
        "poolb__",
        "poolb:",
        "poolb/",
        "poolb.",
    ];
    for prefix in prefixes {
        if let Some(suffix) = lower.strip_prefix(prefix) {
            return registered_tools.contains(suffix);
        }
    }

    // Never allow bare shell/fs/web tool names even if somehow named similarly.
    false
}

/// Extracts tool name from an ACP `session/request_permission` params payload.
fn extract_permission_tool_name(params: &Value) -> String {
    let tool_call = params.get("toolCall").unwrap_or(params);
    if let Some(s) = tool_call.get("name").and_then(Value::as_str)
        && !s.is_empty()
    {
        return s.to_string();
    }
    if let Some(s) = tool_call
        .pointer("/_meta/claudeCode/toolName")
        .and_then(Value::as_str)
        && !s.is_empty()
    {
        return s.to_string();
    }
    if let Some(s) = tool_call.get("title").and_then(Value::as_str)
        && !s.is_empty()
    {
        return s.to_string();
    }
    String::new()
}

/// Picks the appropriate allow/reject option ID from ACP permission request options.
fn pick_permission_option(params: &Value, allow: bool) -> String {
    let preferred_kinds: &[&str] = if allow {
        &["allow_once", "allow_always"]
    } else {
        &["reject_once", "reject_always"]
    };

    if let Some(options) = params.get("options").and_then(Value::as_array) {
        for kind in preferred_kinds {
            for opt in options {
                if opt.get("kind").and_then(Value::as_str) == Some(*kind)
                    && let Some(id) = opt.get("optionId").and_then(Value::as_str)
                {
                    return id.to_string();
                }
            }
        }
    }

    if allow {
        "allow_once".to_string()
    } else {
        "reject_once".to_string()
    }
}

/// RAII temp directory cleaned up on drop.
struct TempWorkDir {
    path: PathBuf,
}

impl TempWorkDir {
    fn create() -> std::io::Result<Self> {
        let dir = std::env::temp_dir().join(format!("poolb-ai-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir)?;
        Ok(Self { path: dir })
    }

    fn path(&self) -> &Path {
        &self.path
    }
}

impl Drop for TempWorkDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.path);
    }
}

/// RAII Windows Job Object guard ensuring the spawned ACP child process tree terminates
/// immediately when dropped (`JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE`).
#[cfg(windows)]
pub struct Win32JobObjectGuard {
    handle: windows::Win32::Foundation::HANDLE,
}

#[cfg(windows)]
unsafe impl Send for Win32JobObjectGuard {}
#[cfg(windows)]
unsafe impl Sync for Win32JobObjectGuard {}

#[cfg(windows)]
impl Win32JobObjectGuard {
    /// Creates a new anonymous Job Object configured with `JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE`.
    pub fn new() -> Result<Self, String> {
        use windows::Win32::Foundation::CloseHandle;
        use windows::Win32::System::JobObjects::{
            CreateJobObjectW, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
            JOBOBJECT_EXTENDED_LIMIT_INFORMATION, JobObjectExtendedLimitInformation,
            SetInformationJobObject,
        };

        // SAFETY: Standard Win32 Job Object creation with null attributes/name.
        let handle = unsafe { CreateJobObjectW(None, None) }
            .map_err(|e| format!("CreateJobObjectW failed: {e}"))?;

        let mut info = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
        info.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;

        // SAFETY: `info` is properly initialized and sized for `JobObjectExtendedLimitInformation`.
        let set_res = unsafe {
            SetInformationJobObject(
                handle,
                JobObjectExtendedLimitInformation,
                std::ptr::from_ref(&info).cast(),
                std::mem::size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32,
            )
        };
        if let Err(err) = set_res {
            unsafe {
                let _ = CloseHandle(handle);
            }
            return Err(format!("SetInformationJobObject failed: {err}"));
        }

        Ok(Self { handle })
    }

    /// Assigns a `tokio::process::Child` to this Job Object.
    pub fn assign_child(&self, child: &Child) -> Result<(), String> {
        use windows::Win32::Foundation::HANDLE;
        use windows::Win32::System::JobObjects::AssignProcessToJobObject;

        let Some(raw) = child.raw_handle() else {
            return Err("child process handle unavailable".to_string());
        };
        // SAFETY: `raw` is a valid process handle owned by `child`, and `self.handle` is our Job Object.
        unsafe { AssignProcessToJobObject(self.handle, HANDLE(raw)) }
            .map_err(|e| format!("AssignProcessToJobObject failed: {e}"))
    }
}

#[cfg(windows)]
impl Drop for Win32JobObjectGuard {
    fn drop(&mut self) {
        use windows::Win32::Foundation::CloseHandle;
        if !self.handle.is_invalid() {
            // SAFETY: Closing our owned Job Object terminates all assigned child processes.
            unsafe {
                let _ = CloseHandle(self.handle);
            }
        }
    }
}

#[derive(Clone)]
struct EphemeralMcpState {
    bearer_token: Arc<SecretString>,
    tools: Arc<Vec<LlmToolDefinition>>,
    handler: AcpToolHandler,
}

struct EphemeralMcpServer {
    url: String,
    bearer_token: SecretString,
    shutdown: CancellationToken,
}

impl Drop for EphemeralMcpServer {
    fn drop(&mut self) {
        self.shutdown.cancel();
    }
}

async fn start_ephemeral_mcp_server(
    tools: Vec<LlmToolDefinition>,
    handler: AcpToolHandler,
) -> Result<EphemeralMcpServer, ProviderError> {
    let token = generate_bearer_token("poolb_acp")
        .map_err(|e| ProviderError::Internal(format!("failed to generate ACP MCP token: {e}")))?;
    let listener = TcpListener::bind(SocketAddr::from((Ipv4Addr::LOCALHOST, 0)))
        .await
        .map_err(|e| ProviderError::Internal(format!("failed to bind ephemeral MCP port: {e}")))?;
    let local_addr = listener
        .local_addr()
        .map_err(|e| ProviderError::Internal(e.to_string()))?;

    let state = EphemeralMcpState {
        bearer_token: Arc::new(token.clone()),
        tools: Arc::new(tools),
        handler,
    };

    let router = Router::new()
        .route("/mcp", post(handle_ephemeral_mcp))
        .layer(DefaultBodyLimit::max(10 * 1024 * 1024))
        .with_state(state);

    let shutdown = CancellationToken::new();
    let shutdown_clone = shutdown.clone();
    tokio::spawn(async move {
        let _ = axum::serve(listener, router)
            .with_graceful_shutdown(async move {
                shutdown_clone.cancelled().await;
            })
            .await;
    });

    Ok(EphemeralMcpServer {
        url: format!("http://127.0.0.1:{}/mcp", local_addr.port()),
        bearer_token: token,
        shutdown,
    })
}

fn is_ephemeral_loopback_host(raw: &str) -> bool {
    let trimmed = raw.trim().to_ascii_lowercase();
    if let Some(rest) = trimmed.strip_prefix("[::1]") {
        return rest.is_empty() || rest.strip_prefix(':').is_some_and(|p| p.parse::<u16>().is_ok());
    }
    let host_only = match trimmed.split_once(':') {
        Some((h, port)) => {
            if port.parse::<u16>().is_err() {
                return false;
            }
            h
        }
        None => trimmed.as_str(),
    };
    matches!(host_only, "127.0.0.1" | "localhost")
}

fn is_ephemeral_allowed_origin(raw: &str) -> bool {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return true;
    }
    if trimmed.eq_ignore_ascii_case("null") {
        return false;
    }
    let Ok(u) = url::Url::parse(trimmed) else {
        return false;
    };
    matches!(u.scheme(), "http" | "https")
        && u.host_str().is_some_and(|h| {
            matches!(
                h.to_ascii_lowercase().as_str(),
                "127.0.0.1" | "localhost" | "::1" | "[::1]"
            )
        })
}

async fn handle_ephemeral_mcp(
    State(state): State<EphemeralMcpState>,
    headers: HeaderMap,
    Json(body): Json<Value>,
) -> (StatusCode, Json<Value>) {
    let host_ok = headers
        .get(header::HOST)
        .and_then(|v| v.to_str().ok())
        .is_some_and(is_ephemeral_loopback_host);
    if !host_ok {
        return (
            StatusCode::FORBIDDEN,
            Json(json!({ "error": "forbidden host" })),
        );
    }
    if let Some(origin_hdr) = headers.get(header::ORIGIN)
        && !origin_hdr
            .to_str()
            .ok()
            .is_some_and(is_ephemeral_allowed_origin)
    {
        return (
            StatusCode::FORBIDDEN,
            Json(json!({ "error": "forbidden origin" })),
        );
    }

    let auth_ok = headers
        .get("authorization")
        .and_then(|v| v.to_str().ok())
        .and_then(|s| s.strip_prefix("Bearer "))
        .is_some_and(|tok| constant_time_token_eq(state.bearer_token.expose_secret(), tok));

    if !auth_ok {
        return (
            StatusCode::UNAUTHORIZED,
            Json(json!({ "error": "unauthorized" })),
        );
    }

    let id = body.get("id").cloned().unwrap_or(Value::Null);
    let method = body.get("method").and_then(Value::as_str).unwrap_or("");
    let params = body.get("params").cloned().unwrap_or(Value::Null);

    let resp = match method {
        "initialize" => json!({
            "jsonrpc": "2.0",
            "id": id,
            "result": {
                "protocolVersion": "2025-06-18",
                "capabilities": { "tools": { "listChanged": false } },
                "serverInfo": { "name": "poolb", "version": env!("CARGO_PKG_VERSION") }
            }
        }),
        "tools/list" => {
            let list: Vec<Value> = state
                .tools
                .iter()
                .map(|t| {
                    json!({
                        "name": t.name,
                        "description": t.description,
                        "inputSchema": t.parameters,
                    })
                })
                .collect();
            json!({
                "jsonrpc": "2.0",
                "id": id,
                "result": { "tools": list }
            })
        }
        "tools/call" => {
            let name = params
                .get("name")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string();
            let args = params
                .get("arguments")
                .cloned()
                .unwrap_or_else(|| json!({}));
            match (state.handler)(name, args).await {
                Ok(text) => json!({
                    "jsonrpc": "2.0",
                    "id": id,
                    "result": {
                        "content": [{ "type": "text", "text": text }],
                        "isError": false
                    }
                }),
                Err(err) => json!({
                    "jsonrpc": "2.0",
                    "id": id,
                    "result": {
                        "content": [{ "type": "text", "text": err }],
                        "isError": true
                    }
                }),
            }
        }
        _ => json!({
            "jsonrpc": "2.0",
            "id": id,
            "result": {}
        }),
    };

    (StatusCode::OK, Json(resp))
}

/// Runs a single prompt turn against a discovered local ACP CLI agent.
#[allow(clippy::too_many_arguments)]
pub async fn run_acp_prompt(
    provider: AiProviderKind,
    model: &str,
    request: &LlmRequest,
    tool_handler: Option<AcpToolHandler>,
    timeout: Duration,
    delta_tx: Option<&mpsc::UnboundedSender<LlmStreamDelta>>,
    cancel: &CancellationToken,
) -> Result<LlmResponse, ProviderError> {
    let spec = discover_acp_provider(provider).ok_or_else(|| {
        ProviderError::NotInstalled(format!(
            "{} CLI is not installed on this machine.",
            provider.display_name()
        ))
    })?;

    run_acp_command(
        provider,
        &spec.command,
        &spec.args,
        model,
        request,
        tool_handler,
        timeout,
        delta_tx,
        cancel,
    )
    .await
}

/// Executes the full ACP JSON-RPC 2.0 session against a specific executable & arguments.
/// Exposed for both production execution and deterministic unit tests.
#[allow(clippy::too_many_arguments)]
pub async fn run_acp_command(
    provider: AiProviderKind,
    command: &Path,
    args: &[String],
    model: &str,
    request: &LlmRequest,
    tool_handler: Option<AcpToolHandler>,
    timeout: Duration,
    delta_tx: Option<&mpsc::UnboundedSender<LlmStreamDelta>>,
    cancel: &CancellationToken,
) -> Result<LlmResponse, ProviderError> {
    let work_dir = TempWorkDir::create()
        .map_err(|e| ProviderError::Internal(format!("failed to create ACP temp dir: {e}")))?;

    let registered_tools: HashSet<String> = request
        .tools
        .iter()
        .map(|t| t.name.to_ascii_lowercase())
        .collect();

    let ephemeral_mcp = if !request.tools.is_empty()
        && let Some(handler) = tool_handler
    {
        Some(start_ephemeral_mcp_server(request.tools.clone(), handler).await?)
    } else {
        None
    };

    let mut cmd = Command::new(command);
    cmd.args(args)
        .current_dir(work_dir.path())
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true);

    let mut child = cmd.spawn().map_err(|e| {
        ProviderError::NotRunning(format!(
            "Failed to launch {} ({}): {e}",
            provider.display_name(),
            command.display()
        ))
    })?;

    #[cfg(windows)]
    let _job_guard = {
        let job = Win32JobObjectGuard::new().map_err(ProviderError::Internal)?;
        if let Err(err) = job.assign_child(&child) {
            tracing::warn!("could not assign ACP child to Win32 Job Object: {err}");
        }
        job
    };

    let mut stdin = child
        .stdin
        .take()
        .ok_or_else(|| ProviderError::Internal("ACP child stdin unavailable".to_string()))?;
    let stdout = child
        .stdout
        .take()
        .ok_or_else(|| ProviderError::Internal("ACP child stdout unavailable".to_string()))?;
    let mut reader = BufReader::new(stdout).lines();

    // 1. ACP `initialize` handshake
    send_rpc(
        &mut stdin,
        &json!({
            "jsonrpc": "2.0",
            "id": 1,
            "method": "initialize",
            "params": {
                "protocolVersion": 1,
                "clientCapabilities": {
                    "fs": {
                        "readTextFile": false,
                        "writeTextFile": false
                    },
                    "terminal": false
                }
            }
        }),
    )
    .await?;

    let init_resp = read_rpc_response(
        &mut reader,
        &mut stdin,
        1,
        &registered_tools,
        timeout,
        None,
        cancel,
    )
    .await?;
    check_acp_rpc_error(provider, &init_resp)?;
    let supports_session_delete = init_resp
        .pointer("/result/agentCapabilities/sessionDelete")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    let supports_system_prompt = init_resp
        .pointer("/result/agentCapabilities/systemPrompt")
        .is_some();

    // 2. ACP `session/new`
    let mut mcp_servers = Vec::new();
    if let Some(mcp) = &ephemeral_mcp {
        mcp_servers.push(json!({
            "type": "http",
            "name": "poolb",
            "url": mcp.url,
            "headers": [
                {
                    "name": "Authorization",
                    "value": format!("Bearer {}", mcp.bearer_token.expose_secret())
                }
            ]
        }));
    }

    let mut session_params = json!({
        "cwd": work_dir.path().to_string_lossy(),
        "mcpServers": mcp_servers,
    });

    if let Some(sys) = &request.system
        && !sys.trim().is_empty()
        && supports_system_prompt
    {
        session_params["systemPrompt"] = json!({
            "mode": "override",
            "content": sys,
        });
    }
    if provider == AiProviderKind::ClaudeCode {
        session_params["_meta"] = json!({
            "claudeCode": {
                "options": {
                    "tools": [],
                    "settingSources": [],
                    "persistSession": false
                }
            }
        });
    }

    send_rpc(
        &mut stdin,
        &json!({
            "jsonrpc": "2.0",
            "id": 2,
            "method": "session/new",
            "params": session_params,
        }),
    )
    .await?;

    let new_resp = read_rpc_response(
        &mut reader,
        &mut stdin,
        2,
        &registered_tools,
        timeout,
        None,
        cancel,
    )
    .await?;
    check_acp_rpc_error(provider, &new_resp)?;
    let session_id = new_resp
        .pointer("/result/sessionId")
        .and_then(Value::as_str)
        .unwrap_or("default")
        .to_string();

    // 3. Optional model selection
    let mut next_id = 3i64;
    if !model.trim().is_empty() {
        let model_req_id = next_id;
        next_id += 1;
        send_rpc(
            &mut stdin,
            &json!({
                "jsonrpc": "2.0",
                "id": model_req_id,
                "method": "session/set_model",
                "params": {
                    "sessionId": session_id,
                    "modelId": model,
                }
            }),
        )
        .await?;
        let _ = read_rpc_response(
            &mut reader,
            &mut stdin,
            model_req_id,
            &registered_tools,
            Duration::from_secs(10),
            None,
            cancel,
        )
        .await;
    }

    // 4. Assemble prompt text (injecting instructions & tool restriction if agent lacks systemPrompt)
    let prompt_text = build_acp_prompt_text(request, supports_system_prompt);
    let prompt_req_id = next_id;
    next_id += 1;

    send_rpc(
        &mut stdin,
        &json!({
            "jsonrpc": "2.0",
            "id": prompt_req_id,
            "method": "session/prompt",
            "params": {
                "sessionId": session_id,
                "prompt": [
                    { "type": "text", "text": prompt_text }
                ]
            }
        }),
    )
    .await?;

    let mut streamed_text = String::new();
    let prompt_resp = read_rpc_response(
        &mut reader,
        &mut stdin,
        prompt_req_id,
        &registered_tools,
        timeout,
        Some((&mut streamed_text, delta_tx)),
        cancel,
    )
    .await?;
    check_acp_rpc_error(provider, &prompt_resp)?;

    // Also capture final text if the agent returned it only in the result object
    if streamed_text.is_empty()
        && let Some(final_text) = prompt_resp
            .pointer("/result/text")
            .or_else(|| prompt_resp.pointer("/result/content/0/text"))
            .and_then(Value::as_str)
    {
        streamed_text.push_str(final_text);
        if let Some(tx) = delta_tx {
            let _ = tx.send(LlmStreamDelta::Text(final_text.to_string()));
        }
    }

    // 5. Clean up remote/local CLI session
    if supports_session_delete {
        let _ = send_rpc(
            &mut stdin,
            &json!({
                "jsonrpc": "2.0",
                "id": next_id,
                "method": "session/delete",
                "params": { "sessionId": session_id }
            }),
        )
        .await;
    } else if provider == AiProviderKind::OpenCode && session_id != "default" {
        let sid = session_id.clone();
        let cmd_path = command.to_path_buf();
        let _ = tokio::time::timeout(
            Duration::from_secs(10),
            Command::new(cmd_path)
                .args(["session", "delete", &sid])
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .status(),
        )
        .await;
    }

    drop(stdin);
    let _ = child.kill().await;
    drop(ephemeral_mcp);

    if let Some(tx) = delta_tx {
        let _ = tx.send(LlmStreamDelta::Done);
    }

    Ok(LlmResponse {
        text: streamed_text,
        tool_calls: Vec::new(),
        input_tokens: 0,
        output_tokens: 0,
        model_used: if model.trim().is_empty() {
            provider.display_name().to_string()
        } else {
            model.to_string()
        },
    })
}

fn build_acp_prompt_text(request: &LlmRequest, supports_system_prompt: bool) -> String {
    let mut parts = Vec::new();
    if !supports_system_prompt
        && let Some(sys) = &request.system
        && !sys.trim().is_empty()
    {
        parts.push(format!(
            "{sys}\n\nFor their mail, use only the poolb tools: don't run commands, read files or browse the web."
        ));
    }

    let has_images = request.messages.iter().any(|m| !m.images.is_empty());
    if has_images {
        parts.push(
            "(Note: This subscription CLI provider cannot view attached images. Tell the user to switch to an API-key provider such as Gemini, OpenAI, or Claude if they need image analysis.)"
                .to_string(),
        );
    }

    for msg in &request.messages {
        let prefix = match msg.role {
            super::LlmRole::System => continue,
            super::LlmRole::User => "User",
            super::LlmRole::Assistant => "Assistant",
            super::LlmRole::Tool => "Tool",
        };
        if !msg.content.trim().is_empty() {
            parts.push(format!("{prefix}: {}", msg.content));
        }
    }

    parts.join("\n\n")
}

async fn send_rpc(stdin: &mut tokio::process::ChildStdin, msg: &Value) -> Result<(), ProviderError> {
    let mut line = serde_json::to_string(msg)
        .map_err(|e| ProviderError::Internal(format!("JSON encode failed: {e}")))?;
    line.push('\n');
    stdin
        .write_all(line.as_bytes())
        .await
        .map_err(|e| ProviderError::Network(format!("ACP stdin write failed: {e}")))?;
    stdin
        .flush()
        .await
        .map_err(|e| ProviderError::Network(format!("ACP stdin flush failed: {e}")))?;
    Ok(())
}

#[allow(clippy::too_many_arguments)]
async fn read_rpc_response(
    reader: &mut tokio::io::Lines<BufReader<tokio::process::ChildStdout>>,
    stdin: &mut tokio::process::ChildStdin,
    expected_id: i64,
    registered_tools: &HashSet<String>,
    timeout: Duration,
    mut stream_sink: Option<(&mut String, Option<&mpsc::UnboundedSender<LlmStreamDelta>>)>,
    cancel: &CancellationToken,
) -> Result<Value, ProviderError> {
    loop {
        let next_line = tokio::select! {
            _ = cancel.cancelled() => return Err(ProviderError::Cancelled),
            res = tokio::time::timeout(timeout, reader.next_line()) => {
                match res {
                    Ok(Ok(Some(line))) => line,
                    Ok(Ok(None)) => {
                        return Err(ProviderError::Network(
                            "ACP agent closed stdout before responding".to_string(),
                        ));
                    }
                    Ok(Err(e)) => {
                        return Err(ProviderError::Network(format!("ACP stdout read error: {e}")));
                    }
                    Err(_) => {
                        return Err(ProviderError::Timeout(
                            "ACP agent timed out waiting for response".to_string(),
                        ));
                    }
                }
            }
        };

        let trimmed = next_line.trim();
        if trimmed.is_empty() {
            continue;
        }
        let Ok(val) = serde_json::from_str::<Value>(trimmed) else {
            continue;
        };

        // Incoming notification from agent (e.g. `session/update`)
        if val.get("id").is_none() || val.get("id") == Some(&Value::Null) {
            if val.get("method").and_then(Value::as_str) == Some("session/update")
                && let Some(update) = val.pointer("/params/update")
                && update.get("sessionUpdate").and_then(Value::as_str)
                    == Some("agent_message_chunk")
                && update.pointer("/content/type").and_then(Value::as_str) == Some("text")
                && let Some(chunk) = update.pointer("/content/text").and_then(Value::as_str)
                && !chunk.is_empty()
                && let Some((ref mut acc, delta_tx)) = stream_sink
            {
                acc.push_str(chunk);
                if let Some(tx) = delta_tx {
                    let _ = tx.send(LlmStreamDelta::Text(chunk.to_string()));
                }
            }
            continue;
        }

        // Server-initiated JSON-RPC request (`method` + `id`), e.g. `session/request_permission`
        if let Some(method) = val.get("method").and_then(Value::as_str) {
            let req_id = val.get("id").cloned().unwrap_or(Value::Null);
            let params = val.get("params").cloned().unwrap_or(Value::Null);
            if method == "session/request_permission" {
                let tool_name = extract_permission_tool_name(&params);
                let allow = is_poolb_tool(&tool_name, registered_tools);
                let option_id = pick_permission_option(&params, allow);
                send_rpc(
                    stdin,
                    &json!({
                        "jsonrpc": "2.0",
                        "id": req_id,
                        "result": {
                            "outcome": {
                                "outcome": "selected",
                                "optionId": option_id
                            }
                        }
                    }),
                )
                .await?;
            } else {
                // Deny any unsupported client capability request (fs/terminal/etc.)
                send_rpc(
                    stdin,
                    &json!({
                        "jsonrpc": "2.0",
                        "id": req_id,
                        "error": {
                            "code": -32601,
                            "message": format!("Poolb Mail disallows ACP client method '{method}'")
                        }
                    }),
                )
                .await?;
            }
            continue;
        }

        // Response matching our `expected_id`
        if val.get("id").and_then(Value::as_i64) == Some(expected_id) {
            return Ok(val);
        }
    }
}

fn check_acp_rpc_error(provider: AiProviderKind, resp: &Value) -> Result<(), ProviderError> {
    if let Some(err) = resp.get("error") {
        let code = err.get("code").and_then(Value::as_i64);
        let msg = strip_ansi(
            err.get("message")
                .and_then(Value::as_str)
                .unwrap_or("ACP error"),
        );
        if is_signed_out_error(code, &msg) {
            return Err(ProviderError::SignedOut(format!(
                "{}: {}",
                msg,
                acp_login_instructions(provider)
            )));
        }
        return Err(ProviderError::Http {
            status: 500,
            message: msg,
        });
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn acp_permission_gate_allows_only_registered_poolb_tools() {
        let tools: HashSet<String> = ["list_emails".to_string(), "read_email".to_string()]
            .into_iter()
            .collect();

        assert!(is_poolb_tool("mcp__poolb__list_emails", &tools));
        assert!(is_poolb_tool("poolb:read_email", &tools));
        assert!(is_poolb_tool("poolb/list_emails", &tools));
        assert!(!is_poolb_tool("mcp__poolb__delete_all", &tools));
        assert!(!is_poolb_tool("bash", &tools));
        assert!(!is_poolb_tool("read_file", &tools));
        assert!(!is_poolb_tool("list_emails", &tools));
    }

    #[test]
    fn ansi_stripping_and_signed_out_detection() {
        let raw = "\x1b[31mError: Not logged in\x1b[0m";
        assert_eq!(strip_ansi(raw), "Error: Not logged in");
        assert!(is_signed_out_error(Some(-32000), "auth"));
        assert!(is_signed_out_error(None, raw));
        assert!(!is_signed_out_error(Some(-32602), "invalid params"));
    }

    #[test]
    fn all_6_acp_providers_have_binary_names() {
        for p in AiProviderKind::acp_cli_providers() {
            assert!(acp_detected_binary_name(p).is_some());
            assert!(!acp_login_instructions(p).is_empty());
        }
    }

    #[cfg(windows)]
    #[test]
    fn win32_job_object_creates_and_drops_cleanly() {
        let job = Win32JobObjectGuard::new().expect("create Win32 Job Object");
        drop(job);
    }
}
