//! OpenAI-compatible SSE streaming adapter supporting OpenAI, Gemini (with `extra_content`
//! thought signatures), xAI, and all 7 Custom presets (OpenRouter, Groq, Together AI, DeepSeek,
//! Mistral, Ollama, LM Studio).

use std::collections::{BTreeMap, HashMap};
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

/// Maximum buffered SSE line bytes before rejecting a malformed/malicious upstream stream.
const MAX_SSE_LINE_BYTES: usize = 2 * 1024 * 1024;
/// Maximum HTTP error body bytes buffered from an AI provider.
const MAX_ERROR_BODY_BYTES: usize = 64 * 1024;

pub(crate) async fn read_bounded_error_text(mut resp: reqwest::Response) -> String {
    let mut out = Vec::new();
    while let Ok(Some(chunk)) = resp.chunk().await {
        let remain = MAX_ERROR_BODY_BYTES.saturating_sub(out.len());
        if remain == 0 {
            break;
        }
        out.extend_from_slice(&chunk[..chunk.len().min(remain)]);
    }
    String::from_utf8_lossy(&out).into_owned()
}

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
        let err_body = read_bounded_error_text(response).await;
        return Err(ProviderError::Http {
            status,
            message: extract_error_message(&err_body),
        });
    }

    let mut stream = response.bytes_stream();
    let mut line_buf = String::new();
    let mut full_text = String::new();
    let mut pending_tools: Vec<PendingToolCall> = Vec::new();
    let mut index_to_slot: BTreeMap<usize, usize> = BTreeMap::new();
    let mut id_to_slot: HashMap<String, usize> = HashMap::new();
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
        if line_buf.len().saturating_add(text_chunk.len()) > MAX_SSE_LINE_BYTES {
            return Err(ProviderError::Internal(
                "AI provider SSE event exceeded 2 MiB safety limit".to_string(),
            ));
        }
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
                    merge_stream_tool_calls(
                        tool_calls,
                        &mut pending_tools,
                        &mut index_to_slot,
                        &mut id_to_slot,
                    );
                }
            }
        }
    }

    let tool_calls: Vec<LlmToolCall> = pending_tools
        .into_iter()
        .filter(|t| !t.name.is_empty())
        .enumerate()
        .map(|(i, t)| {
            let trimmed_args = t.arguments.trim();
            let valid_args = if trimmed_args.is_empty() {
                "{}".to_string()
            } else if serde_json::from_str::<Value>(trimmed_args).is_ok() {
                trimmed_args.to_string()
            } else {
                "{}".to_string()
            };
            let call = LlmToolCall {
                id: if t.id.is_empty() {
                    format!("call_{i}")
                } else {
                    t.id
                },
                name: t.name,
                arguments_json: valid_args,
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
        messages.push(encode_message(provider, msg));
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
        let is_gemini = provider == AiProviderKind::Gemini;
        let tools: Vec<Value> = request
            .tools
            .iter()
            .map(|t| {
                let mut func = json!({
                    "name": t.name,
                    "description": t.description,
                });
                if is_gemini {
                    if let Some(sanitized) = sanitize_gemini_parameters(&t.parameters) {
                        func["parameters"] = sanitized;
                    }
                } else {
                    func["parameters"] = t.parameters.clone();
                }
                json!({
                    "type": "function",
                    "function": func,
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

fn merge_stream_tool_calls(
    tool_calls: &[Value],
    pending_tools: &mut Vec<PendingToolCall>,
    index_to_slot: &mut BTreeMap<usize, usize>,
    id_to_slot: &mut HashMap<String, usize>,
) {
    for tc in tool_calls {
        let explicit_idx = tc.get("index").and_then(Value::as_u64).map(|n| n as usize);
        let id = tc
            .get("id")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty());
        let incoming_name = tc
            .get("function")
            .and_then(|f| f.get("name"))
            .and_then(Value::as_str)
            .filter(|s| !s.is_empty());

        let slot = if let Some(call_id) = id {
            if let Some(&existing) = id_to_slot.get(call_id) {
                existing
            } else {
                // New distinct call ID (even if Gemini omitted `index` or reused `index: 0`!)
                let next_slot = pending_tools.len();
                pending_tools.push(PendingToolCall::default());
                id_to_slot.insert(call_id.to_string(), next_slot);
                if let Some(idx) = explicit_idx {
                    index_to_slot.insert(idx, next_slot);
                }
                next_slot
            }
        } else if let Some(idx) = explicit_idx {
            if let Some(&existing) = index_to_slot.get(&idx) {
                // Guard against Gemini emitting a second complete tool call with `index: 0` and no `id`.
                let looks_like_new_call = incoming_name.is_some()
                    && !pending_tools[existing].name.is_empty()
                    && (pending_tools[existing].arguments.trim().is_empty()
                        || serde_json::from_str::<Value>(pending_tools[existing].arguments.trim())
                            .is_ok());
                if looks_like_new_call {
                    let next_slot = pending_tools.len();
                    pending_tools.push(PendingToolCall::default());
                    index_to_slot.insert(idx, next_slot);
                    next_slot
                } else {
                    existing
                }
            } else {
                let next_slot = pending_tools.len();
                pending_tools.push(PendingToolCall::default());
                index_to_slot.insert(idx, next_slot);
                next_slot
            }
        } else {
            // Neither `id` nor `index`: if a new function name starts or previous call is complete,
            // allocate a fresh slot instead of corrupting slot 0.
            let reuse_last = !pending_tools.is_empty()
                && incoming_name.is_none()
                && tool_calls.len() == 1;
            if reuse_last {
                pending_tools.len() - 1
            } else {
                let next_slot = pending_tools.len();
                pending_tools.push(PendingToolCall::default());
                next_slot
            }
        };

        let entry = &mut pending_tools[slot];
        if let Some(call_id) = id {
            entry.id = call_id.to_string();
        }
        if let Some(extra) = tc.get("extra_content")
            && !extra.is_null()
        {
            entry.extra_content = Some(extra.clone());
        }
        if let Some(func) = tc.get("function") {
            if let Some(name) = func.get("name").and_then(Value::as_str)
                && !name.is_empty()
                && (entry.name.is_empty() || !entry.name.ends_with(name))
            {
                entry.name.push_str(name);
            }
            if let Some(args) = func.get("arguments").and_then(Value::as_str) {
                entry.arguments.push_str(args);
            }
        }
    }
}

/// Sanitizes OpenAI-style JSON Schema parameters for Gemini's OpenAI-compatible endpoint:
/// - Strips unsupported keywords (`minimum`, `maximum`, `additionalProperties`, `$schema`).
/// - Omits `parameters` entirely for zero-argument functions (`properties: {}`), which Gemini
///   otherwise rejects with `HTTP 400 INVALID_ARGUMENT`.
fn sanitize_gemini_parameters(raw: &Value) -> Option<Value> {
    let mut cleaned = strip_unsupported_schema_keys(raw);
    if let Some(map) = cleaned.as_object_mut() {
        let is_empty_object = map
            .get("type")
            .and_then(Value::as_str)
            .is_some_and(|t| t == "object")
            && map
                .get("properties")
                .and_then(Value::as_object)
                .is_some_and(|p| p.is_empty());
        if is_empty_object {
            return None;
        }
    }
    Some(cleaned)
}

fn strip_unsupported_schema_keys(val: &Value) -> Value {
    match val {
        Value::Object(map) => {
            let mut out = serde_json::Map::new();
            for (k, v) in map {
                if matches!(
                    k.as_str(),
                    "minimum" | "maximum" | "additionalProperties" | "$schema"
                ) {
                    continue;
                }
                out.insert(k.clone(), strip_unsupported_schema_keys(v));
            }
            Value::Object(out)
        }
        Value::Array(arr) => Value::Array(arr.iter().map(strip_unsupported_schema_keys).collect()),
        other => other.clone(),
    }
}

fn encode_message(provider: AiProviderKind, msg: &LlmMessage) -> Value {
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
            });
            if msg.content.is_empty() && !msg.tool_calls.is_empty() {
                if provider != AiProviderKind::Gemini {
                    val["content"] = Value::Null;
                }
            } else {
                val["content"] = Value::String(msg.content.clone());
            }
            if !msg.tool_calls.is_empty() {
                let tcs: Vec<Value> = msg
                    .tool_calls
                    .iter()
                    .map(|tc| {
                        let safe_args = if serde_json::from_str::<Value>(tc.arguments_json.trim()).is_ok() {
                            tc.arguments_json.clone()
                        } else {
                            "{}".to_string()
                        };
                        let mut item = json!({
                            "id": tc.id,
                            "type": "function",
                            "function": {
                                "name": tc.name,
                                "arguments": safe_args,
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
            "content": if msg.content.trim().is_empty() { "{}" } else { msg.content.as_str() },
        }),
    }
}

pub(crate) fn extract_error_message(body: &str) -> String {
    if let Ok(val) = serde_json::from_str::<Value>(body) {
        // Gemini streaming errors often wrap the error object inside a top-level JSON array:
        // `[{ "error": { "code": 400, "message": "...", "status": "INVALID_ARGUMENT" } }]`
        let root = val
            .as_array()
            .and_then(|arr| arr.first())
            .unwrap_or(&val);
        if let Some(msg) = root
            .get("error")
            .and_then(|e| e.get("message"))
            .and_then(Value::as_str)
        {
            return msg.to_string();
        }
        if let Some(msg) = root.get("error").and_then(Value::as_str) {
            return msg.to_string();
        }
        if let Some(msg) = root.get("message").and_then(Value::as_str) {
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

#[cfg(test)]
mod gemini_compat_tests {
    use super::*;

    #[test]
    fn parallel_tool_calls_without_index_do_not_corrupt_each_other() {
        let mut pending = Vec::new();
        let mut index_to_slot = BTreeMap::new();
        let mut id_to_slot = HashMap::new();

        // Exact Gemini SSE payload shape for "Catch me up on today" (parallel list_emails + list_events without `index`)
        let delta_calls = vec![
            json!({
                "id": "call_email_1",
                "type": "function",
                "function": { "name": "list_emails", "arguments": "{\"mailbox\":\"inbox\",\"limit\":20}" }
            }),
            json!({
                "id": "call_cal_2",
                "type": "function",
                "function": { "name": "list_events", "arguments": "{\"limit\":20}" }
            }),
        ];

        merge_stream_tool_calls(&delta_calls, &mut pending, &mut index_to_slot, &mut id_to_slot);

        assert_eq!(pending.len(), 2);
        assert_eq!(pending[0].name, "list_emails");
        assert_eq!(pending[0].arguments, "{\"mailbox\":\"inbox\",\"limit\":20}");
        assert_eq!(pending[1].name, "list_events");
        assert_eq!(pending[1].arguments, "{\"limit\":20}");
    }

    #[test]
    fn sanitize_gemini_parameters_omits_empty_object_and_strips_bounds() {
        assert_eq!(
            sanitize_gemini_parameters(&json!({ "type": "object", "properties": {} })),
            None
        );

        let cleaned = sanitize_gemini_parameters(&json!({
            "type": "object",
            "properties": {
                "limit": { "type": "integer", "minimum": 1, "maximum": 50 }
            },
            "additionalProperties": false
        }))
        .expect("non-empty schema retained");

        assert!(cleaned["properties"]["limit"].get("minimum").is_none());
        assert!(cleaned["properties"]["limit"].get("maximum").is_none());
        assert!(cleaned.get("additionalProperties").is_none());
    }

    #[test]
    fn extract_error_message_unwraps_gemini_array_envelope() {
        let body = r#"[{ "error": { "code": 400, "message": "Request contains an invalid argument.", "status": "INVALID_ARGUMENT" } }]"#;
        assert_eq!(
            extract_error_message(body),
            "Request contains an invalid argument."
        );
    }
}
