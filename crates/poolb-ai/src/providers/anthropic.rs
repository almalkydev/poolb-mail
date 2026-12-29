//! Native Anthropic `/v1/messages` SSE streaming adapter with `tool_use` / `tool_result`
//! and prompt caching headers (`anthropic-beta: prompt-caching-2024-07-31`).

use std::collections::BTreeMap;
use std::time::Duration;

use futures_util::StreamExt;
use reqwest::Client;
use secrecy::{ExposeSecret, SecretString};
use serde_json::{Value, json};
use tokio::sync::mpsc;
use tokio_util::sync::CancellationToken;

use poolb_core::{PoolbError, PoolbResult};

use super::openai::{classify_reqwest_error, extract_error_message, read_bounded_error_text};
use super::{
    LlmMessage, LlmRequest, LlmResponse, LlmRole, LlmStreamDelta, LlmToolCall, ProviderError,
    ToolChoice,
};

const ANTHROPIC_VERSION: &str = "2023-06-01";
const ANTHROPIC_PROMPT_CACHE_BETA: &str = "prompt-caching-2024-07-31";
const MAX_SSE_LINE_BYTES: usize = 2 * 1024 * 1024;

#[derive(Debug, Default)]
struct PendingToolBlock {
    id: String,
    name: String,
    partial_json: String,
}

/// Streams a chat completion from Anthropic's native `/v1/messages` API.
#[allow(clippy::too_many_arguments)]
pub async fn stream_anthropic(
    client: &Client,
    base_url: &str,
    api_key: &SecretString,
    model: &str,
    request: &LlmRequest,
    first_token_timeout: Duration,
    quiet_timeout: Duration,
    delta_tx: Option<&mpsc::UnboundedSender<LlmStreamDelta>>,
    cancel: &CancellationToken,
) -> Result<LlmResponse, ProviderError> {
    let url = format!("{}/messages", base_url.trim_end_matches('/'));
    let body = build_anthropic_body(model, request);

    let send_fut = client
        .post(&url)
        .header("Content-Type", "application/json")
        .header("Accept", "text/event-stream")
        .header("x-api-key", api_key.expose_secret().trim())
        .header("anthropic-version", ANTHROPIC_VERSION)
        .header("anthropic-beta", ANTHROPIC_PROMPT_CACHE_BETA)
        .json(&body)
        .send();

    let response = tokio::select! {
        _ = cancel.cancelled() => return Err(ProviderError::Cancelled),
        res = tokio::time::timeout(first_token_timeout, send_fut) => {
            match res {
                Ok(Ok(resp)) => resp,
                Ok(Err(err)) => return Err(classify_reqwest_error(err, base_url)),
                Err(_) => return Err(ProviderError::Timeout("timed out waiting for Anthropic headers".to_string())),
            }
        }
    };

    let status = response.status().as_u16();
    if !(200..300).contains(&status) {
        let err_body = read_bounded_error_text(response).await;
        return Err(ProviderError::Http {
            status,
            message: extract_error_message(&err_body),
        });
    }

    let mut stream = response.bytes_stream();
    let mut line_buf = String::new();
    let mut full_text = String::new();
    let mut tool_blocks: BTreeMap<usize, PendingToolBlock> = BTreeMap::new();
    let mut input_tokens = 0u32;
    let mut output_tokens = 0u32;
    let mut got_first_event = false;

    loop {
        let timeout_dur = if got_first_event {
            quiet_timeout
        } else {
            first_token_timeout
        };

        let next_chunk = tokio::select! {
            _ = cancel.cancelled() => return Err(ProviderError::Cancelled),
            chunk = tokio::time::timeout(timeout_dur, stream.next()) => {
                match chunk {
                    Ok(Some(Ok(bytes))) => bytes,
                    Ok(Some(Err(err))) => return Err(classify_reqwest_error(err, base_url)),
                    Ok(None) => break,
                    Err(_) => {
                        return Err(ProviderError::Timeout(if got_first_event {
                            "Anthropic SSE stream stalled".to_string()
                        } else {
                            "timed out waiting for first Anthropic token".to_string()
                        }));
                    }
                }
            }
        };

        let text_chunk = String::from_utf8_lossy(&next_chunk);
        if line_buf.len().saturating_add(text_chunk.len()) > MAX_SSE_LINE_BYTES {
            return Err(ProviderError::Internal(
                "Anthropic SSE event exceeded 2 MiB safety limit".to_string(),
            ));
        }
        line_buf.push_str(&text_chunk);

        while let Some(newline_pos) = line_buf.find('\n') {
            let line = line_buf[..newline_pos].trim_end_matches('\r').to_string();
            line_buf.drain(..=newline_pos);

            let trimmed = line.trim();
            if trimmed.is_empty() || trimmed.starts_with(':') || trimmed.starts_with("event:") {
                continue;
            }
            let Some(data) = trimmed.strip_prefix("data:") else {
                continue;
            };
            let data = data.trim();
            let Ok(payload) = serde_json::from_str::<Value>(data) else {
                continue;
            };
            got_first_event = true;

            match payload.get("type").and_then(Value::as_str).unwrap_or("") {
                "message_start" => {
                    if let Some(usage) = payload.get("message").and_then(|m| m.get("usage")) {
                        let base_in = usage
                            .get("input_tokens")
                            .and_then(Value::as_u64)
                            .unwrap_or(0);
                        let cache_create = usage
                            .get("cache_creation_input_tokens")
                            .and_then(Value::as_u64)
                            .unwrap_or(0);
                        let cache_read = usage
                            .get("cache_read_input_tokens")
                            .and_then(Value::as_u64)
                            .unwrap_or(0);
                        let out = usage
                            .get("output_tokens")
                            .and_then(Value::as_u64)
                            .unwrap_or(0);
                        input_tokens = (base_in + cache_create + cache_read)
                            .min(u64::from(u32::MAX)) as u32;
                        output_tokens = out.min(u64::from(u32::MAX)) as u32;
                        if let Some(tx) = delta_tx {
                            let _ = tx.send(LlmStreamDelta::Usage {
                                input_tokens,
                                output_tokens,
                            });
                        }
                    }
                }
                "content_block_start" => {
                    let idx = payload
                        .get("index")
                        .and_then(Value::as_u64)
                        .unwrap_or(0) as usize;
                    if let Some(cb) = payload.get("content_block")
                        && cb.get("type").and_then(Value::as_str) == Some("tool_use")
                    {
                        let id = cb
                            .get("id")
                            .and_then(Value::as_str)
                            .unwrap_or("")
                            .to_string();
                        let name = cb
                            .get("name")
                            .and_then(Value::as_str)
                            .unwrap_or("")
                            .to_string();
                        let initial = cb
                            .get("input")
                            .filter(|v| v.as_object().is_some_and(|m| !m.is_empty()))
                            .map(|v| v.to_string())
                            .unwrap_or_default();
                        tool_blocks.insert(
                            idx,
                            PendingToolBlock {
                                id,
                                name,
                                partial_json: initial,
                            },
                        );
                    }
                }
                "content_block_delta" => {
                    let idx = payload
                        .get("index")
                        .and_then(Value::as_u64)
                        .unwrap_or(0) as usize;
                    if let Some(delta) = payload.get("delta") {
                        match delta.get("type").and_then(Value::as_str).unwrap_or("") {
                            "text_delta" => {
                                if let Some(text) = delta.get("text").and_then(Value::as_str)
                                    && !text.is_empty()
                                {
                                    full_text.push_str(text);
                                    if let Some(tx) = delta_tx {
                                        let _ = tx.send(LlmStreamDelta::Text(text.to_string()));
                                    }
                                }
                            }
                            "input_json_delta" => {
                                if let Some(pj) =
                                    delta.get("partial_json").and_then(Value::as_str)
                                    && let Some(block) = tool_blocks.get_mut(&idx)
                                {
                                    block.partial_json.push_str(pj);
                                }
                            }
                            _ => {}
                        }
                    }
                }
                "message_delta" => {
                    if let Some(out) = payload
                        .get("usage")
                        .and_then(|u| u.get("output_tokens"))
                        .and_then(Value::as_u64)
                    {
                        output_tokens = out.min(u64::from(u32::MAX)) as u32;
                        if let Some(tx) = delta_tx {
                            let _ = tx.send(LlmStreamDelta::Usage {
                                input_tokens,
                                output_tokens,
                            });
                        }
                    }
                }
                "error" => {
                    let msg = payload
                        .get("error")
                        .and_then(|e| e.get("message"))
                        .and_then(Value::as_str)
                        .unwrap_or("Anthropic stream error")
                        .to_string();
                    return Err(ProviderError::Http {
                        status: 500,
                        message: msg,
                    });
                }
                _ => {}
            }
        }
    }

    let tool_calls: Vec<LlmToolCall> = tool_blocks
        .into_values()
        .filter(|b| !b.name.is_empty())
        .enumerate()
        .map(|(i, b)| {
            let call = LlmToolCall {
                id: if b.id.is_empty() {
                    format!("toolu_{i}")
                } else {
                    b.id
                },
                name: b.name,
                arguments_json: if b.partial_json.trim().is_empty() {
                    "{}".to_string()
                } else {
                    b.partial_json
                },
                extra_content: None,
            };
            if let Some(tx) = delta_tx {
                let _ = tx.send(LlmStreamDelta::ToolCall(call.clone()));
            }
            call
        })
        .collect();

    if let Some(tx) = delta_tx {
        let _ = tx.send(LlmStreamDelta::Done);
    }

    Ok(LlmResponse {
        text: full_text,
        tool_calls,
        input_tokens,
        output_tokens,
        model_used: model.to_string(),
    })
}

fn build_anthropic_body(model: &str, request: &LlmRequest) -> Value {
    let base_max = request.max_tokens.unwrap_or(4096);
    // Claude 4+ models need room >= 16,000 for extended thinking unless claude-3-*.
    let room = if model.starts_with("claude-3-") {
        base_max
    } else {
        base_max.max(16_000)
    };

    let messages = encode_anthropic_messages(&request.messages);

    let mut body = json!({
        "model": model,
        "max_tokens": room,
        "stream": true,
        "messages": messages,
    });

    if let Some(sys) = &request.system
        && !sys.trim().is_empty()
    {
        body["system"] = json!([
            {
                "type": "text",
                "text": sys,
                "cache_control": { "type": "ephemeral" }
            }
        ]);
    }

    if let Some(temp) = request.temperature {
        body["temperature"] = json!(temp);
    }

    if !request.tools.is_empty() {
        let last_idx = request.tools.len() - 1;
        let tools: Vec<Value> = request
            .tools
            .iter()
            .enumerate()
            .map(|(idx, t)| {
                let mut tool_val = json!({
                    "name": t.name,
                    "description": t.description,
                    "input_schema": t.parameters,
                });
                if idx == last_idx {
                    tool_val["cache_control"] = json!({ "type": "ephemeral" });
                }
                tool_val
            })
            .collect();
        body["tools"] = Value::Array(tools);
        if request.tool_choice == ToolChoice::None {
            body["tool_choice"] = json!({ "type": "none" });
        }
    }

    body
}

fn encode_anthropic_messages(messages: &[LlmMessage]) -> Vec<Value> {
    let mut out: Vec<Value> = Vec::new();
    let mut i = 0;

    while i < messages.len() {
        let msg = &messages[i];
        match msg.role {
            LlmRole::System => {
                // System prompt is carried at top-level `system`.
                i += 1;
            }
            LlmRole::User => {
                if msg.images.is_empty() {
                    out.push(json!({
                        "role": "user",
                        "content": msg.content,
                    }));
                } else {
                    let mut blocks = Vec::with_capacity(msg.images.len() + 1);
                    for img in &msg.images {
                        blocks.push(json!({
                            "type": "image",
                            "source": {
                                "type": "base64",
                                "media_type": img.media_type,
                                "data": img.base64_data,
                            }
                        }));
                    }
                    blocks.push(json!({
                        "type": "text",
                        "text": msg.content,
                    }));
                    out.push(json!({
                        "role": "user",
                        "content": blocks,
                    }));
                }
                i += 1;
            }
            LlmRole::Assistant => {
                if msg.tool_calls.is_empty() {
                    out.push(json!({
                        "role": "assistant",
                        "content": msg.content,
                    }));
                } else {
                    let mut blocks = Vec::new();
                    if !msg.content.is_empty() {
                        blocks.push(json!({
                            "type": "text",
                            "text": msg.content,
                        }));
                    }
                    for tc in &msg.tool_calls {
                        let parsed_input: Value =
                            serde_json::from_str(&tc.arguments_json).unwrap_or_else(|_| json!({}));
                        blocks.push(json!({
                            "type": "tool_use",
                            "id": tc.id,
                            "name": tc.name,
                            "input": parsed_input,
                        }));
                    }
                    out.push(json!({
                        "role": "assistant",
                        "content": blocks,
                    }));
                }
                i += 1;
            }
            LlmRole::Tool => {
                // Anthropic requires consecutive tool_result blocks to be grouped in one user message.
                let mut results = Vec::new();
                while i < messages.len() && messages[i].role == LlmRole::Tool {
                    let tm = &messages[i];
                    results.push(json!({
                        "type": "tool_result",
                        "tool_use_id": tm.tool_call_id.as_deref().unwrap_or(""),
                        "content": tm.content,
                    }));
                    i += 1;
                }
                out.push(json!({
                    "role": "user",
                    "content": results,
                }));
            }
        }
    }

    out
}

/// Lists available Anthropic models via `GET /v1/models?limit=100`.
pub async fn fetch_anthropic_models(
    client: &Client,
    base_url: &str,
    api_key: &SecretString,
) -> PoolbResult<Vec<(String, Option<String>)>> {
    let url = format!("{}/models?limit=100", base_url.trim_end_matches('/'));
    let resp = client
        .get(&url)
        .timeout(Duration::from_secs(20))
        .header("x-api-key", api_key.expose_secret().trim())
        .header("anthropic-version", ANTHROPIC_VERSION)
        .send()
        .await
        .map_err(|e| PoolbError::Network(e.to_string()))?;

    let status = resp.status().as_u16();
    if !(200..300).contains(&status) {
        let text = resp.text().await.unwrap_or_default();
        if status == 401 || status == 403 {
            return Err(PoolbError::Unauthorized(extract_error_message(&text)));
        }
        return Err(PoolbError::AiProvider(format!(
            "Anthropic /models HTTP {status}: {}",
            extract_error_message(&text)
        )));
    }

    let val: Value = resp
        .json()
        .await
        .map_err(|e| PoolbError::AiProvider(format!("invalid Anthropic /models JSON: {e}")))?;
    let mut out = Vec::new();
    if let Some(arr) = val.get("data").and_then(Value::as_array) {
        for item in arr {
            if let Some(id) = item.get("id").and_then(Value::as_str) {
                let display = item
                    .get("display_name")
                    .and_then(Value::as_str)
                    .map(ToString::to_string);
                out.push((id.to_string(), display));
            }
        }
    }
    Ok(out)
}
