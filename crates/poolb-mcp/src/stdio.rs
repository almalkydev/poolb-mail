//! Stdio JSON-RPC 2.0 MCP Server & Thin HTTP Bridge for `--mcp` CLI invocations.

use std::future::Future;
use std::sync::Arc;
use std::time::Duration;

use secrecy::{ExposeSecret, SecretString};
use serde_json::Value;
use tokio::io::{AsyncBufRead, AsyncBufReadExt, AsyncWrite, AsyncWriteExt, BufReader};

use poolb_core::{McpAuditSource, PoolbError, PoolbResult, SecretScope, SecretVault};

use crate::server::{JsonRpcDispatchResult, McpDispatcher, McpRequestContext, jsonrpc_error};

/// Runs an in-process MCP JSON-RPC 2.0 server over `stdin` / `stdout`.
pub async fn run_stdio(dispatcher: Arc<McpDispatcher>) -> PoolbResult<()> {
    let stdin = BufReader::new(tokio::io::stdin());
    let stdout = tokio::io::stdout();
    run_stdio_io(dispatcher, stdin, stdout).await
}

/// Generic stdio server loop over any `AsyncBufRead` + `AsyncWrite` (enables fast unit tests).
pub async fn run_stdio_io<R, W>(
    dispatcher: Arc<McpDispatcher>,
    reader: R,
    mut writer: W,
) -> PoolbResult<()>
where
    R: AsyncBufRead + Unpin,
    W: AsyncWrite + Unpin,
{
    let mut lines = reader.lines();
    let ctx = McpRequestContext {
        source: McpAuditSource::McpStdio,
        client_name: "mcp-stdio".to_string(),
    };

    while let Some(line) = lines.next_line().await? {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        let payload: Value = match serde_json::from_str(trimmed) {
            Ok(v) => v,
            Err(e) => {
                let err_resp =
                    jsonrpc_error(Value::Null, -32700, &format!("Parse error: {e}"));
                write_json_line(&mut writer, &err_resp).await?;
                continue;
            }
        };

        if let JsonRpcDispatchResult::Response(resp) = dispatcher.dispatch(payload, &ctx).await {
            write_json_line(&mut writer, &resp).await?;
        }
    }

    Ok(())
}

/// Thin stdio-to-HTTP bridge for `poolb --mcp` targeting a fixed loopback port.
pub async fn run_stdio_bridge(
    port: u16,
    secrets: Arc<dyn SecretVault>,
) -> PoolbResult<()> {
    let stdin = BufReader::new(tokio::io::stdin());
    let stdout = tokio::io::stdout();
    run_stdio_bridge_io(port, secrets, stdin, stdout).await
}

/// Thin stdio-to-HTTP bridge with dynamic port resolution so changing the MCP port in
/// Poolb Mail Settings automatically reconnects without restarting external AI clients.
pub async fn run_stdio_bridge_dynamic<F, Fut>(
    resolve_port: F,
    secrets: Arc<dyn SecretVault>,
) -> PoolbResult<()>
where
    F: Fn() -> Fut,
    Fut: Future<Output = u16>,
{
    let stdin = BufReader::new(tokio::io::stdin());
    let stdout = tokio::io::stdout();
    run_stdio_bridge_io_dynamic(resolve_port, secrets, stdin, stdout).await
}

/// Generic stdio-to-HTTP bridge loop over arbitrary async streams (enables integration tests).
pub async fn run_stdio_bridge_io<R, W>(
    port: u16,
    secrets: Arc<dyn SecretVault>,
    reader: R,
    writer: W,
) -> PoolbResult<()>
where
    R: AsyncBufRead + Unpin,
    W: AsyncWrite + Unpin,
{
    run_stdio_bridge_io_dynamic(move || async move { port }, secrets, reader, writer).await
}

/// Generic stdio-to-HTTP bridge with dynamic port resolution and lazy Bearer token loading.
///
/// Key resilience guarantees:
/// - Never crashes on startup if MCP has not been enabled yet; loads the token lazily from
///   `SecretVault` when requests arrive and recovers seamlessly once the user turns MCP ON.
/// - Re-reads the Bearer token once on HTTP `401` (supports live token rotation).
/// - Re-resolves the loopback port once on connection failure (supports live port changes).
/// - Never emits JSON-RPC error responses for JSON-RPC notifications (no `id` or `notifications/*`).
pub async fn run_stdio_bridge_io_dynamic<R, W, F, Fut>(
    resolve_port: F,
    secrets: Arc<dyn SecretVault>,
    reader: R,
    mut writer: W,
) -> PoolbResult<()>
where
    R: AsyncBufRead + Unpin,
    W: AsyncWrite + Unpin,
    F: Fn() -> Fut,
    Fut: Future<Output = u16>,
{
    poolb_ai::providers::ensure_rustls_ring_provider();

    let client = reqwest::Client::builder()
        .timeout(Duration::from_secs(120))
        .build()
        .map_err(|e| PoolbError::Internal(format!("failed to build bridge HTTP client: {e}")))?;

    let mut current_port = resolve_port().await;
    let mut cached_token: Option<SecretString> = secrets
        .get_secret(&SecretScope::McpBearerToken, "default")
        .await
        .ok()
        .flatten();

    let mut lines = reader.lines();

    while let Some(line) = lines.next_line().await? {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }

        let parsed = serde_json::from_str::<Value>(trimmed).ok();
        let is_notification = parsed.as_ref().is_some_and(is_jsonrpc_notification);
        let req_id = parsed
            .as_ref()
            .and_then(|v| v.get("id").cloned())
            .unwrap_or(Value::Null);

        if cached_token.is_none() {
            cached_token = secrets
                .get_secret(&SecretScope::McpBearerToken, "default")
                .await
                .ok()
                .flatten();
        }
        let Some(token) = cached_token.as_ref() else {
            if !is_notification {
                let rpc_err = jsonrpc_error(
                    req_id,
                    -32001,
                    "MCP bearer token not found in SecretVault. Enable MCP in Poolb Mail Settings -> MCP first.",
                );
                write_json_line(&mut writer, &rpc_err).await?;
            }
            continue;
        };

        let mut endpoint = format!("http://127.0.0.1:{current_port}/mcp");
        let mut resp = post_bridge_frame(&client, &endpoint, token.expose_secret(), trimmed).await;

        // If connection failed, check whether the user changed the MCP port in Settings and retry once.
        if resp.is_err() {
            let fresh_port = resolve_port().await;
            if fresh_port != current_port {
                current_port = fresh_port;
                endpoint = format!("http://127.0.0.1:{current_port}/mcp");
                resp = post_bridge_frame(&client, &endpoint, token.expose_secret(), trimmed).await;
            }
        }

        // Recover seamlessly once if the user rotated the MCP bearer token while connected.
        if let Ok(ref http_resp) = resp
            && http_resp.status() == reqwest::StatusCode::UNAUTHORIZED
            && let Ok(Some(fresh)) = secrets
                .get_secret(&SecretScope::McpBearerToken, "default")
                .await
            && cached_token
                .as_ref()
                .is_none_or(|old| fresh.expose_secret() != old.expose_secret())
        {
            cached_token = Some(fresh);
            if let Some(tok) = cached_token.as_ref() {
                resp = post_bridge_frame(&client, &endpoint, tok.expose_secret(), trimmed).await;
            }
        }

        match resp {
            Ok(http_resp) => {
                let status = http_resp.status();
                if status == reqwest::StatusCode::ACCEPTED || is_notification {
                    continue;
                }
                let text = http_resp.text().await.unwrap_or_default();
                let trimmed_text = text.trim();
                if !status.is_success() {
                    let is_jsonrpc = serde_json::from_str::<Value>(trimmed_text)
                        .ok()
                        .is_some_and(|v| v.is_object() && v.get("jsonrpc").is_some());
                    if is_jsonrpc {
                        let single_line = trimmed_text.replace(['\r', '\n'], " ");
                        writer.write_all(single_line.as_bytes()).await?;
                        writer.write_all(b"\n").await?;
                        writer.flush().await?;
                    } else {
                        let detail = if trimmed_text.is_empty() {
                            status.canonical_reason().unwrap_or("HTTP error")
                        } else {
                            trimmed_text
                        };
                        let rpc_err = jsonrpc_error(
                            req_id,
                            -32001,
                            &format!("MCP HTTP {status}: {detail}"),
                        );
                        write_json_line(&mut writer, &rpc_err).await?;
                    }
                    continue;
                }
                if !trimmed_text.is_empty() {
                    let single_line = trimmed_text.replace(['\r', '\n'], " ");
                    writer.write_all(single_line.as_bytes()).await?;
                    writer.write_all(b"\n").await?;
                    writer.flush().await?;
                }
            }
            Err(err) => {
                if !is_notification {
                    let rpc_err = jsonrpc_error(
                        req_id,
                        -32001,
                        &format!(
                            "Poolb Mail MCP server at {endpoint} is unreachable (is Poolb Mail running with MCP enabled?): {err}"
                        ),
                    );
                    write_json_line(&mut writer, &rpc_err).await?;
                }
            }
        }
    }

    Ok(())
}

async fn post_bridge_frame(
    client: &reqwest::Client,
    endpoint: &str,
    bearer_token: &str,
    frame: &str,
) -> Result<reqwest::Response, reqwest::Error> {
    client
        .post(endpoint)
        .header("Content-Type", "application/json")
        .header("X-Poolb-Client", "poolb-mcp-stdio-bridge")
        .bearer_auth(bearer_token)
        .body(frame.to_string())
        .send()
        .await
}

fn is_jsonrpc_notification(val: &Value) -> bool {
    let Some(obj) = val.as_object() else {
        return false;
    };
    obj.get("id").is_none()
        || obj
            .get("method")
            .and_then(Value::as_str)
            .is_some_and(|m| m.starts_with("notifications/"))
}

async fn write_json_line<W: AsyncWrite + Unpin>(writer: &mut W, value: &Value) -> PoolbResult<()> {
    let mut s = serde_json::to_string(value)?;
    s.push('\n');
    writer.write_all(s.as_bytes()).await?;
    writer.flush().await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use poolb_core::InMemorySecretVault;

    #[tokio::test]
    async fn stdio_bridge_handles_missing_token_without_crashing_and_silences_notifications() {
        let vault: Arc<dyn SecretVault> = Arc::new(InMemorySecretVault::new());
        let input = concat!(
            r#"{"jsonrpc":"2.0","method":"notifications/initialized"}"#,
            "\n",
            r#"{"jsonrpc":"2.0","id":7,"method":"ping"}"#,
            "\n"
        );
        let reader = BufReader::new(input.as_bytes());
        let mut output: Vec<u8> = Vec::new();

        run_stdio_bridge_io(47899, vault, reader, &mut output)
            .await
            .expect("bridge should exit cleanly at EOF without crashing");

        let out_str = String::from_utf8(output).unwrap();
        let lines: Vec<&str> = out_str.lines().collect();
        // Only the request with id=7 gets a JSON-RPC error; notification receives no output!
        assert_eq!(lines.len(), 1, "unexpected stdout lines: {lines:?}");
        let resp: Value = serde_json::from_str(lines[0]).unwrap();
        assert_eq!(resp["id"], 7);
        assert_eq!(resp["error"]["code"], -32001);
    }
}
