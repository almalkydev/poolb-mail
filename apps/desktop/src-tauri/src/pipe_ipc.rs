//! Per-user Windows Named Pipe (`\\.\pipe\poolb-mail-ipc-<user>`) serving the `poolb` CLI.
//!
//! Protocol: newline-delimited JSON-RPC 2.0. `poolb/*` methods are handled locally; everything
//! else (`initialize`, `tools/list`, `tools/call`, ...) goes to the MCP dispatcher with the
//! `Cli` audit source, so CLI access obeys `settings.cli.enabled` and the capability matrix.

use std::sync::Arc;

use poolb_core::{AccountStore, MailStore, McpAuditSource, SettingsStore};
use poolb_mcp::server::{JsonRpcDispatchResult, McpRequestContext};
use serde_json::{Value, json};
#[cfg(windows)]
use tauri::Emitter;
use tauri::AppHandle;

use crate::state::AppState;
use crate::windows;

/// Maximum accepted request line, in bytes.
pub const MAX_REQUEST_BYTES: usize = 4 * 1024 * 1024;

/// Pipe name scoped to the current Windows user.
#[must_use]
pub fn pipe_name() -> String {
    let user: String = std::env::var("USERNAME")
        .unwrap_or_else(|_| "user".into())
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() || c == '-' || c == '_' { c } else { '_' })
        .collect();
    format!(r"\\.\pipe\poolb-mail-ipc-{user}")
}

fn rpc_ok(id: &Value, result: Value) -> Value {
    json!({ "jsonrpc": "2.0", "id": id, "result": result })
}

fn rpc_err(id: &Value, code: i32, message: &str) -> Value {
    json!({ "jsonrpc": "2.0", "id": id, "error": { "code": code, "message": message } })
}

/// Handles one JSON-RPC request line and returns `Some(response)` or `None` for notifications.
pub async fn handle_request(
    state: &Arc<AppState>,
    app: Option<&AppHandle>,
    payload: Value,
) -> Option<Value> {
    let id = payload.get("id").cloned().unwrap_or(Value::Null);
    let method = payload.get("method").and_then(Value::as_str).unwrap_or("");

    match method {
        "poolb/status" => {
            let settings = state.db.load_settings().await;
            let mcp = state.mcp.status().await.ok();
            let accounts = state.db.list_accounts().await.map(|a| a.len()).unwrap_or(0);
            let messages = state
                .db
                .storage_stats()
                .await
                .map(|s| s.total_messages)
                .unwrap_or(0);
            Some(rpc_ok(
                &id,
                json!({
                    "app": "poolb-desktop",
                    "version": env!("CARGO_PKG_VERSION"),
                    "pid": std::process::id(),
                    "uptimeSecs": state.started_at.elapsed().as_secs(),
                    "cliEnabled": settings.as_ref().map(|s| s.cli.enabled).unwrap_or(false),
                    "mcp": mcp,
                    "accounts": accounts,
                    "messages": messages,
                }),
            ))
        }
        "poolb/show" => {
            if let Some(app) = app {
                windows::show_main(app);
            }
            Some(rpc_ok(&id, json!({ "shown": app.is_some() })))
        }
        "poolb/compose" => {
            let cli_enabled = state
                .db
                .load_settings()
                .await
                .map(|s| s.cli.enabled)
                .unwrap_or(false);
            if !cli_enabled {
                return Some(rpc_err(
                    &id,
                    -32001,
                    "CLI IPC is disabled in Poolb Mail Settings -> Command Line.",
                ));
            }
            if let Some(app) = app {
                windows::show_main(app);
                #[cfg(windows)]
                let _ = app.emit(
                    crate::tray::UI_COMMAND_EVENT,
                    json!({ "command": "compose", "params": payload.get("params") }),
                );
            }
            Some(rpc_ok(&id, json!({ "ok": app.is_some() })))
        }
        "poolb/sync" => {
            let cli_enabled = state
                .db
                .load_settings()
                .await
                .map(|s| s.cli.enabled)
                .unwrap_or(false);
            if !cli_enabled {
                return Some(rpc_err(
                    &id,
                    -32001,
                    "CLI IPC is disabled in Poolb Mail Settings -> Command Line.",
                ));
            }
            let account_id = payload
                .pointer("/params/accountId")
                .and_then(Value::as_str)
                .map(str::to_string);
            let st = Arc::clone(state);
            tauri::async_runtime::spawn(async move {
                crate::sync::sync_accounts(st, account_id).await;
            });
            Some(rpc_ok(&id, json!({ "started": true })))
        }
        "" => Some(rpc_err(&id, -32600, "Invalid Request: missing method")),
        _ => {
            let ctx = McpRequestContext {
                source: McpAuditSource::Cli,
                client_name: "poolb-cli".into(),
            };
            match state.mcp.handle_jsonrpc(payload, &ctx).await {
                JsonRpcDispatchResult::Response(v) => Some(v),
                JsonRpcDispatchResult::AcceptedNotification => None,
            }
        }
    }
}

#[cfg(windows)]
mod server {
    use std::ffi::c_void;
    use std::io;

    use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};
    use tokio::net::windows::named_pipe::{NamedPipeServer, ServerOptions};
    use ::windows::Win32::Foundation::{HLOCAL, LocalFree};
    use ::windows::Win32::Security::Authorization::{
        ConvertStringSecurityDescriptorToSecurityDescriptorW, SDDL_REVISION_1,
    };
    use ::windows::Win32::Security::{PSECURITY_DESCRIPTOR, SECURITY_ATTRIBUTES};
    use ::windows::core::w;

    use super::*;

    /// Creates a pipe instance whose DACL grants access only to the creating user and SYSTEM.
    fn create_instance(name: &str, first: bool) -> io::Result<NamedPipeServer> {
        let mut descriptor = PSECURITY_DESCRIPTOR::default();
        // SAFETY: the SDDL literal is valid; `descriptor` receives a LocalAlloc'd buffer that is
        // freed below once the pipe instance has copied the security attributes.
        unsafe {
            ConvertStringSecurityDescriptorToSecurityDescriptorW(
                w!("D:P(A;;GA;;;OW)(A;;GA;;;SY)"),
                SDDL_REVISION_1,
                &mut descriptor,
                None,
            )
        }
        .map_err(io::Error::other)?;

        let mut attrs = SECURITY_ATTRIBUTES {
            nLength: u32::try_from(std::mem::size_of::<SECURITY_ATTRIBUTES>()).unwrap_or(0),
            lpSecurityDescriptor: descriptor.0,
            bInheritHandle: false.into(),
        };
        // SAFETY: `attrs` outlives the call and points at a valid security descriptor.
        let created = unsafe {
            ServerOptions::new()
                .first_pipe_instance(first)
                .reject_remote_clients(true)
                .create_with_security_attributes_raw(name, std::ptr::addr_of_mut!(attrs).cast::<c_void>())
        };
        // SAFETY: `descriptor.0` was allocated by the conversion call above.
        unsafe {
            let _ = LocalFree(Some(HLOCAL(descriptor.0)));
        }
        created
    }

    async fn serve_connection(
        state: Arc<AppState>,
        app: Option<AppHandle>,
        pipe: NamedPipeServer,
    ) -> io::Result<()> {
        let (read_half, mut write_half) = tokio::io::split(pipe);
        let mut reader = BufReader::new(read_half);
        loop {
            let mut line = String::new();
            let n = (&mut reader)
                .take(MAX_REQUEST_BYTES as u64)
                .read_line(&mut line)
                .await?;
            if n == 0 {
                return Ok(());
            }
            let response = match serde_json::from_str::<Value>(line.trim()) {
                Ok(payload) => handle_request(&state, app.as_ref(), payload).await,
                Err(e) => Some(rpc_err(&Value::Null, -32700, &format!("Parse error: {e}"))),
            };
            if let Some(resp) = response {
                let mut out = serde_json::to_vec(&resp).unwrap_or_default();
                out.push(b'\n');
                write_half.write_all(&out).await?;
                write_half.flush().await?;
            }
        }
    }

    pub async fn run(state: Arc<AppState>, app: Option<AppHandle>) {
        let name = pipe_name();
        let mut server = match create_instance(&name, true) {
            Ok(s) => s,
            Err(e) => {
                tracing::warn!("named pipe {name} unavailable: {e}");
                return;
            }
        };
        loop {
            if let Err(e) = server.connect().await {
                tracing::warn!("named pipe accept failed: {e}");
                tokio::time::sleep(std::time::Duration::from_millis(250)).await;
                if let Ok(fresh) = create_instance(&name, false) {
                    server = fresh;
                }
                continue;
            }
            let connected = server;
            server = match create_instance(&name, false) {
                Ok(s) => s,
                Err(e) => {
                    tracing::error!("named pipe re-arm failed: {e}");
                    return;
                }
            };
            let st = Arc::clone(&state);
            let handle = app.clone();
            tauri::async_runtime::spawn(async move {
                if let Err(e) = serve_connection(st, handle, connected).await {
                    tracing::debug!("pipe client ended: {e}");
                }
            });
        }
    }

    /// Sends one JSON-RPC line to an already running instance; `None` when none is listening.
    pub async fn send_to_running(request: &Value) -> Option<Value> {
        use tokio::net::windows::named_pipe::ClientOptions;
        let name = pipe_name();
        let mut client = None;
        for attempt in 0..3 {
            match ClientOptions::new().open(&name) {
                Ok(c) => {
                    client = Some(c);
                    break;
                }
                Err(e) if e.raw_os_error() == Some(231) && attempt < 2 => {
                    tokio::time::sleep(std::time::Duration::from_millis(35)).await;
                }
                Err(_) => return None,
            }
        }
        let mut client = client?;
        let mut line = serde_json::to_vec(request).ok()?;
        line.push(b'\n');
        let io_fut = async move {
            client.write_all(&line).await.ok()?;
            client.flush().await.ok()?;
            let mut reader = BufReader::new(client);
            let mut resp = String::new();
            reader.read_line(&mut resp).await.ok()?;
            serde_json::from_str::<Value>(resp.trim()).ok()
        };
        tokio::time::timeout(std::time::Duration::from_millis(1500), io_fut)
            .await
            .ok()
            .flatten()
    }
}

/// Starts the pipe server on the shared async runtime.
pub fn spawn(state: Arc<AppState>, app: Option<AppHandle>) {
    #[cfg(windows)]
    tauri::async_runtime::spawn(server::run(state, app));
    #[cfg(not(windows))]
    let _ = (state, app);
}

/// Asks an already running instance to show its window. Returns `true` when one answered.
pub fn focus_running_instance() -> bool {
    #[cfg(windows)]
    {
        let request = json!({ "jsonrpc": "2.0", "id": 1, "method": "poolb/show" });
        tauri::async_runtime::block_on(server::send_to_running(&request)).is_some()
    }
    #[cfg(not(windows))]
    {
        false
    }
}

/// Queries the running desktop instance over the per-user Named Pipe for its live MCP HTTP port.
pub async fn query_mcp_port() -> Option<u16> {
    #[cfg(windows)]
    {
        let request = json!({ "jsonrpc": "2.0", "id": 1, "method": "poolb/status" });
        let resp = server::send_to_running(&request).await?;
        resp.pointer("/result/mcp/port")
            .and_then(Value::as_u64)
            .and_then(|p| u16::try_from(p).ok())
            .filter(|&p| p >= 1024)
    }
    #[cfg(not(windows))]
    {
        None
    }
}
