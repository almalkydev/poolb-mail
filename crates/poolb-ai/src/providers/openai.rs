//! OpenAI-compatible SSE streaming adapter supporting OpenAI, Gemini (with `extra_content`
//! thought signatures), xAI, and all 7 Custom presets (OpenRouter, Groq, Together AI, DeepSeek,
//! Mistral, Ollama, LM Studio).

use std::collections::BTreeMap;
use std::time::Duration;

use futures_util::StreamExt;
use reqwest::Client;
use secrecy::{ExposeSecret, SecretString};
use serde_json::{Value, json};
use tokio::sync::mpsc;
use tokio_util::sync::CancellationToken;

use poolb_core::{AiProviderKind, PoolbError, PoolbResult};

use super::{
    LlmMessage, LlmRequest, LlmResponse, LlmRole, LlmStreamDelta, LlmToolCall, ProviderError,
    ToolChoice, is_local_url,
};

#[derive(Debug, Default)]
struct PendingToolCall {
    id: String,
    name: String,
    arguments: String,
    extra_content: Option<Value>,
}

/// Streams a chat completion from any OpenAI-compatible `/chat/completions` endpoint.
#[allow(clippy::too_many_arguments)]
pub async fn stream_openai_compat(
    client: &Client,
    provider: AiProviderKind,
    base_url: &str,
    api_key: Option<&SecretString>,
    model: &str,
    request: &LlmRequest,
    disable_reasoning_effort: bool,
    include_tools: bool,
    first_token_timeout: Duration,
    quiet_timeout: Duration,
    delta_tx: Option<&mpsc::UnboundedSender<LlmStreamDelta>>,
    cancel: &CancellationToken,
) -> Result<LlmResponse, ProviderError> {
    let url = format!("{}/chat/completions", base_url.trim_end_matches('/'));
    let body = build_request_body(
        provider,
        model,
        request,
        disable_reasoning_effort,
        include_tools,
    );

    let mut req_builder = client
        .post(&url)
        .header("Content-Type", "application/json")
        .header("Accept", "text/event-stream")
        .header("X-Title", "Poolb Mail");

    if let Some(key) = api_key {
        let raw = key.expose_secret().trim();
        if !raw.is_empty() {
            req_builder = req_builder.bearer_auth(raw);
        }
    }

    let send_fut = req_builder.json(&body).send();
    let response = tokio::select! {
        _ = cancel.cancelled() => return Err(ProviderError::Cancelled),
        res = tokio::time::timeout(first_token_timeout, send_fut) => {
            match res {
                Ok(Ok(resp)) => resp,
                Ok(Err(err)) => return Err(classify_reqwest_error(err, base_url)),
                Err(_) => return Err(ProviderError::Timeout("timed out waiting for response headers".to_string())),
            }
        }
    };

    let status = response.status().as_u16();
    if !(200..300).contains(&status) {
        let err_body = response.text().await.unwrap_or_default();
        return Err(ProviderError::Http {
            status,
            message: extract_error_message(&err_body),
        });
    }

    let mut stream = response.bytes_stream();
    let mut line_buf = String::new();
    let mut full_text = String::new();
    let mut pending_tools: BTreeMap<usize, PendingToolCall> = BTreeMap::new();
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
                            "stream stalled between chunks".to_string()
                        } else {
                            "timed out waiting for first token".to_string()
                        }));
                    }
                }
            }
        };

        let text_chunk = String::from_utf8_lossy(&next_chunk);
        line_buf.push_str(&text_chunk);

        while let Some(newline_pos) = line_buf.find('\n') {
            let line = line_buf[..newline_pos].trim_end_matches('\r').to_string();
            line_buf.drain(..=newline_pos);

            let trimmed = line.trim();
            if trimmed.is_empty() || trimmed.starts_with(':') {
                continue;
            }
            let Some(data) = trimmed.strip_prefix("data:") else {
                continue;
            };
            let data = data.trim();
            if data == "[DONE]" {
                got_first_event = true;
                break;
            }

            let Ok(payload) = serde_json::from_str::<Value>(data) else {
                continue;
            };
            got_first_event = true;

            if let Some(usage) = payload.get("usage") {
                if let Some(pt) = usage.get("prompt_tokens").and_then(Value::as_u64) {
                    input_tokens = pt.min(u64::from(u32::MAX)) as u32;
                }
                if let Some(ct) = usage.get("completion_tokens").and_then(Value::as_u64) {
                    output_tokens = ct.min(u64::from(u32::MAX)) as u32;
                }
                if let Some(tx) = delta_tx {
                    let _ = tx.send(LlmStreamDelta::Usage {
                        input_tokens,
                        output_tokens,
                    });
                }
            }

            if let Some(choice) = payload
                .get("choices")
                .and_then(Value::as_array)
                .and_then(|arr| arr.first())
                && let Some(delta) = choice.get("delta")
            {
                if let Some(content) = delta.get("content").and_then(Value::as_str)
                    && !content.is_empty()
                {
                    full_text.push_str(content);
                    if let Some(tx) = delta_tx {
                        let _ = tx.send(LlmStreamDelta::Text(content.to_string()));
                    }
                }

                if let Some(tool_calls) = delta.get("tool_calls").and_then(Value::as_array) {
                    for tc in tool_calls {
                        let idx = tc
                            .get("index")
                            .and_then(Value::as_u64)
                            .unwrap_or(0) as usize;
                        let entry = pending_tools.entry(idx).or_default();
                        if let Some(id) = tc.get("id").and_then(Value::as_str)
                            && !id.is_empty()
                        {
                            entry.id = id.to_string();
                        }
                        if let Some(extra) = tc.get("extra_content")
                            && !extra.is_null()
                        {
                            entry.extra_content = Some(extra.clone());
                        }
                        if let Some(func) = tc.get("function") {
                            if let Some(name) = func.get("name").and_then(Value::as_str)
                                && !name.is_empty()
                            {
                                entry.name.push_str(name);
                            }
                            if let Some(args) = func.get("arguments").and_then(Value::as_str) {
                                entry.arguments.push_str(args);
                            }
                        }
                    }
                }
            }
        }
    }

    let tool_calls: Vec<LlmToolCall> = pending_tools
        .into_values()
        .filter(|t| !t.name.is_empty())
        .enumerate()
        .map(|(i, t)| {
            let call = LlmToolCall {
                id: if t.id.is_empty() {
                    format!("call_{i}")
                } else {
                    t.id
                },
                name: t.name,
                arguments_json: if t.arguments.trim().is_empty() {
                    "{}".to_string()
                } else {
                    t.arguments
                },
                extra_content: t.extra_content,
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

fn build_request_body(
    provider: AiProviderKind,
    model: &str,
    request: &LlmRequest,
    disable_reasoning_effort: bool,
    include_tools: bool,
) -> Value {
    let mut messages = Vec::new();
    if let Some(sys) = &request.system
        && !sys.trim().is_empty()
    {
        messages.push(json!({
            "role": "system",
            "content": sys,
        }));
    }

    for msg in &request.messages {
        messages.push(encode_message(msg));
    }

    let mut obj = json!({
        "model": model,
        "stream": true,
        "messages": messages,
    });

    if let Some(max_tokens) = request.max_tokens {
        obj["max_tokens"] = json!(max_tokens);
    }
    if let Some(temp) = request.temperature {
        obj["temperature"] = json!(temp);
    }
    if provider != AiProviderKind::Custom {
        obj["stream_options"] = json!({ "include_usage": true });
    }
    if disable_reasoning_effort {
        obj["reasoning_effort"] = json!("none");
    }

    if include_tools && !request.tools.is_empty() {
        let tools: Vec<Value> = request
            .tools
            .iter()
            .map(|t| {
                json!({
                    "type": "function",
                    "function": {
                        "name": t.name,
                        "description": t.description,
                        "parameters": t.parameters,
                    }
                })
            })
            .collect();
        obj["tools"] = Value::Array(tools);
        if request.tool_choice == ToolChoice::None {
            obj["tool_choice"] = json!("none");
        }
    }

    obj
}

fn encode_message(msg: &LlmMessage) -> Value {
    match msg.role {
        LlmRole::System => json!({
            "role": "system",
            "content": msg.content,
        }),
        LlmRole::User => {
            if msg.images.is_empty() {
                json!({
                    "role": "user",
                    "content": msg.content,
                })
            } else {
                let mut parts = Vec::with_capacity(msg.images.len() + 1);
                parts.push(json!({
                    "type": "text",
                    "text": msg.content,
                }));
                for img in &msg.images {
                    parts.push(json!({
                        "type": "image_url",
                        "image_url": {
                            "url": format!("data:{};base64,{}", img.media_type, img.base64_data),
                        }
                    }));
                }
                json!({
                    "role": "user",
                    "content": parts,
                })
            }
        }
        LlmRole::Assistant => {
            let mut val = json!({
                "role": "assistant",
                "content": if msg.content.is_empty() && !msg.tool_calls.is_empty() {
                    Value::Null
                } else {
                    Value::String(msg.content.clone())
                },
            });
            if !msg.tool_calls.is_empty() {
                let tcs: Vec<Value> = msg
                    .tool_calls
                    .iter()
                    .map(|tc| {
                        let mut item = json!({
                            "id": tc.id,
                            "type": "function",
                            "function": {
                                "name": tc.name,
                                "arguments": tc.arguments_json,
                            }
                        });
                        // Replay Gemini thought signature verbatim when present.
                        if let Some(extra) = &tc.extra_content {
                            item["extra_content"] = extra.clone();
                        }
                        item
                    })
                    .collect();
                val["tool_calls"] = Value::Array(tcs);
            }
            val
        }
        LlmRole::Tool => json!({
            "role": "tool",
            "tool_call_id": msg.tool_call_id.as_deref().unwrap_or(""),
            "content": msg.content,
        }),
    }
}

pub(crate) fn extract_error_message(body: &str) -> String {
    if let Ok(val) = serde_json::from_str::<Value>(body) {
        if let Some(msg) = val
            .get("error")
            .and_then(|e| e.get("message"))
            .and_then(Value::as_str)
        {
            return msg.to_string();
        }
        if let Some(msg) = val.get("error").and_then(Value::as_str) {
            return msg.to_string();
        }
        if let Some(msg) = val.get("message").and_then(Value::as_str) {
            return msg.to_string();
        }
    }
    let trimmed = body.trim();
    if trimmed.is_empty() {
        "upstream AI service returned an error".to_string()
    } else {
        trimmed.chars().take(400).collect()
    }
}

pub(crate) fn classify_reqwest_error(err: reqwest::Error, base_url: &str) -> ProviderError {
    if err.is_timeout() {
        return ProviderError::Timeout(err.to_string());
    }
    if err.is_connect() && is_local_url(base_url) {
        return ProviderError::NotRunning(format!(
            "Local AI server at {base_url} isn't running. Open it and try again."
        ));
    }
    ProviderError::Network(err.to_string())
}

/// Fetches OpenAI-compatible `/models` (and Ollama `/api/tags` fallback for local servers).
pub async fn fetch_openai_models(
    client: &Client,
    base_url: &str,
    api_key: Option<&SecretString>,
) -> PoolbResult<Vec<(String, Option<String>)>> {
    let trimmed = base_url.trim_end_matches('/');
    let url = format!("{trimmed}/models");

    let mut req = client
        .get(&url)
        .timeout(Duration::from_secs(20))
        .header("X-Title", "Poolb Mail");
    if let Some(key) = api_key {
        let raw = key.expose_secret().trim();
        if !raw.is_empty() {
            req = req.bearer_auth(raw);
        }
    }

    match req.send().await {
        Ok(resp) if resp.status().is_success() => {
            let val: Value = resp
                .json()
                .await
                .map_err(|e| PoolbError::AiProvider(format!("invalid /models response: {e}")))?;
            let mut out = Vec::new();
            if let Some(arr) = val.get("data").and_then(Value::as_array) {
                for item in arr {
                    if let Some(id) = item.get("id").and_then(Value::as_str) {
                        let display = item
                            .get("display_name")
                            .or_else(|| item.get("name"))
                            .and_then(Value::as_str)
                            .map(ToString::to_string);
                        out.push((id.to_string(), display));
                    }
                }
            }
            if !out.is_empty() || !is_local_url(trimmed) {
                return Ok(out);
            }
        }
        Ok(resp) => {
            let status = resp.status().as_u16();
            let text = resp.text().await.unwrap_or_default();
            if status == 401 || status == 403 {
                return Err(PoolbError::Unauthorized(extract_error_message(&text)));
            }
            if !is_local_url(trimmed) {
                return Err(PoolbError::AiProvider(format!(
                    "HTTP {status}: {}",
                    extract_error_message(&text)
                )));
            }
        }
        Err(err) => {
            if is_local_url(trimmed) && err.is_connect() {
                return Err(PoolbError::Network(format!(
                    "Local AI server at {trimmed} isn't running. Open it and try again."
                )));
            }
            if !is_local_url(trimmed) {
                return Err(PoolbError::Network(err.to_string()));
            }
        }
    }

    // Ollama `/api/tags` fallback when local `/v1/models` is absent or empty.
    let ollama_root = trimmed.strip_suffix("/v1").unwrap_or(trimmed);
    let tags_url = format!("{ollama_root}/api/tags");
    let resp = client
        .get(&tags_url)
        .timeout(Duration::from_secs(10))
        .send()
        .await
        .map_err(|e| PoolbError::Network(format!("Ollama tags lookup failed: {e}")))?;
    if !resp.status().is_success() {
        return Err(PoolbError::AiProvider(format!(
            "Ollama /api/tags returned HTTP {}",
            resp.status().as_u16()
        )));
    }
    let val: Value = resp
        .json()
        .await
        .map_err(|e| PoolbError::AiProvider(format!("invalid /api/tags JSON: {e}")))?;
    let mut out = Vec::new();
    if let Some(arr) = val.get("models").and_then(Value::as_array) {
        for item in arr {
            if let Some(name) = item.get("name").and_then(Value::as_str) {
                out.push((name.to_string(), Some(name.to_string())));
            }
        }
    }
    Ok(out)
}
