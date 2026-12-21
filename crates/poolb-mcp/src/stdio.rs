//! Stdio JSON-RPC 2.0 MCP Server & Thin HTTP Bridge for `--mcp` CLI invocations.

use std::sync::Arc;
use std::time::Duration;

use secrecy::ExposeSecret;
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

/// Thin stdio-to-HTTP bridge for `poolb-mail --mcp`: forwards newline-delimited JSON-RPC
/// frames from `stdin` to `http://127.0.0.1:<port>/mcp` using the Bearer token in `SecretVault`.
pub async fn run_stdio_bridge(
    port: u16,
    secrets: Arc<dyn SecretVault>,
) -> PoolbResult<()> {
    let stdin = BufReader::new(tokio::io::stdin());
    let stdout = tokio::io::stdout();
    run_stdio_bridge_io(port, secrets, stdin, stdout).await
}

/// Generic stdio-to-HTTP bridge loop over arbitrary async streams (enables integration tests).
pub async fn run_stdio_bridge_io<R, W>(
    port: u16,
    secrets: Arc<dyn SecretVault>,
    reader: R,
    mut writer: W,
) -> PoolbResult<()>
where
    R: AsyncBufRead + Unpin,
    W: AsyncWrite + Unpin,
{
    poolb_ai::providers::ensure_rustls_ring_provider();

    let token = secrets
        .get_secret(&SecretScope::McpBearerToken, "default")
        .await?
        .ok_or_else(|| {
            PoolbError::Unauthorized(
                "MCP bearer token not found in SecretVault. Enable MCP in Poolb Mail Settings first."
                    .to_string(),
            )
        })?;

    let client = reqwest::Client::builder()
        .timeout(Duration::from_secs(120))
        .build()
        .map_err(|e| PoolbError::Internal(format!("failed to build bridge HTTP client: {e}")))?;

    let endpoint = format!("http://127.0.0.1:{port}/mcp");
    let mut lines = reader.lines();

    while let Some(line) = lines.next_line().await? {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }

        let resp = client
            .post(&endpoint)
            .header("Content-Type", "application/json")
            .header("X-Poolb-Client", "poolb-mcp-stdio-bridge")
            .bearer_auth(token.expose_secret())
            .body(trimmed.to_string())
            .send()
            .await;

        match resp {
            Ok(http_resp) => {
                if http_resp.status() == reqwest::StatusCode::ACCEPTED {
                    continue;
                }
                let text = http_resp.text().await.unwrap_or_default();
                if !text.trim().is_empty() {
                    let single_line = text.replace(['\r', '\n'], " ");
                    writer.write_all(single_line.as_bytes()).await?;
                    writer.write_all(b"\n").await?;
                    writer.flush().await?;
                }
            }
            Err(err) => {
                let id = serde_json::from_str::<Value>(trimmed)
                    .ok()
                    .and_then(|v| v.get("id").cloned())
                    .unwrap_or(Value::Null);
                let rpc_err = jsonrpc_error(
                    id,
                    -32001,
                    &format!("Poolb Mail MCP server at {endpoint} is unreachable: {err}"),
                );
                write_json_line(&mut writer, &rpc_err).await?;
            }
        }
    }

    Ok(())
}

async fn write_json_line<W: AsyncWrite + Unpin>(writer: &mut W, value: &Value) -> PoolbResult<()> {
    let mut s = serde_json::to_string(value)?;
    s.push('\n');
    writer.write_all(s.as_bytes()).await?;
    writer.flush().await?;
    Ok(())
}
