//! Core MCP `2025-06-18` JSON-RPC 2.0 Protocol Dispatcher, Capability Matrix Enforcement,
//! High-Risk Action Confirmation Hook, and `AuditStore` Logger.

use std::sync::Arc;
use std::time::Instant;

use async_trait::async_trait;
use serde_json::{Value, json};

use poolb_core::{
    AppEvent, AuditStore, EventBus, McpAuditDecision, McpAuditEntry, McpAuditSource,
    McpCapabilityMatrix, PoolbError, PoolbResult, SettingsStore, new_id, now_ms,
};

use crate::tools::{McpToolExecutor, all_tool_definitions, find_tool_definition};

/// Supported MCP protocol versions in descending preference order.
pub const SUPPORTED_PROTOCOL_VERSIONS: [&str; 3] = ["2025-06-18", "2025-03-26", "2024-11-05"];
/// Preferred MCP protocol version advertised during `initialize`.
pub const PREFERRED_PROTOCOL_VERSION: &str = "2025-06-18";

/// Request passed to [`McpConfirmationHandler`] before executing high-risk MCP actions
/// (`send_email`, `reply_to_email`, etc.) when `confirm_high_risk_actions == true`.
#[derive(Debug, Clone)]
pub struct McpConfirmationRequest {
    pub client_name: String,
    pub tool_name: String,
    pub summary: String,
    pub arguments: Value,
}

/// Interactive confirmation hook implemented by `builder-desktop` (e.g. native modal/toast).
///
/// Default implementation (`DenyHighRiskByDefault`) ALWAYS denies high-risk actions unless
/// an interactive UI confirmation handler is wired in and approves.
#[async_trait]
pub trait McpConfirmationHandler: Send + Sync {
    async fn confirm(&self, req: McpConfirmationRequest) -> PoolbResult<bool>;
}

/// Safe default handler that denies high-risk external-send/permanent-delete actions when no
/// interactive UI confirmation handler is attached.
#[derive(Debug, Default)]
pub struct DenyHighRiskByDefault;

#[async_trait]
impl McpConfirmationHandler for DenyHighRiskByDefault {
    async fn confirm(&self, _req: McpConfirmationRequest) -> PoolbResult<bool> {
        Ok(false)
    }
}

/// Caller metadata for a single MCP / CLI JSON-RPC request.
#[derive(Debug, Clone)]
pub struct McpRequestContext {
    pub source: McpAuditSource,
    pub client_name: String,
}

impl Default for McpRequestContext {
    fn default() -> Self {
        Self {
            source: McpAuditSource::McpStdio,
            client_name: "unknown-client".to_string(),
        }
    }
}

/// Outcome of dispatching a single or batched JSON-RPC payload.
#[derive(Debug, Clone)]
pub enum JsonRpcDispatchResult {
    /// Standard JSON-RPC response payload (single object or batch array) -> HTTP 200.
    Response(Value),
    /// Pure JSON-RPC notification (no `id`) -> HTTP 202 Accepted, no stdout line.
    AcceptedNotification,
}

/// Core MCP `2025-06-18` dispatcher enforcing permissions, high-risk confirmations, and audit logs.
pub struct McpDispatcher {
    pub executor: Arc<McpToolExecutor>,
    pub settings_store: Arc<dyn SettingsStore>,
    pub audit_store: Arc<dyn AuditStore>,
    pub event_bus: Arc<dyn EventBus>,
    pub confirmation_handler: Arc<dyn McpConfirmationHandler>,
}

impl McpDispatcher {
    /// Dispatches a JSON-RPC 2.0 single object OR batch array.
    pub async fn dispatch(
        &self,
        payload: Value,
        ctx: &McpRequestContext,
    ) -> JsonRpcDispatchResult {
        match payload {
            Value::Array(items) => {
                if items.is_empty() {
                    return JsonRpcDispatchResult::Response(jsonrpc_error(
                        Value::Null,
                        -32600,
                        "Invalid Request: empty batch",
                    ));
                }
                let mut responses = Vec::new();
                for item in items {
                    if let JsonRpcDispatchResult::Response(resp) =
                        self.dispatch_single(item, ctx).await
                    {
                        responses.push(resp);
                    }
                }
                if responses.is_empty() {
                    JsonRpcDispatchResult::AcceptedNotification
                } else {
                    JsonRpcDispatchResult::Response(Value::Array(responses))
                }
            }
            single => self.dispatch_single(single, ctx).await,
        }
    }

    async fn dispatch_single(
        &self,
        req: Value,
        ctx: &McpRequestContext,
    ) -> JsonRpcDispatchResult {
        let Some(obj) = req.as_object() else {
            return JsonRpcDispatchResult::Response(jsonrpc_error(
                Value::Null,
                -32600,
                "Invalid Request: expected JSON object",
            ));
        };

        let id = obj.get("id").cloned();
        let Some(method) = obj.get("method").and_then(Value::as_str) else {
            return JsonRpcDispatchResult::Response(jsonrpc_error(
                id.unwrap_or(Value::Null),
                -32600,
                "Invalid Request: missing `method`",
            ));
        };
        let params = obj.get("params").cloned().unwrap_or(Value::Null);

        // Notifications have no `id` (or explicit null id for `notifications/*`)
        if id.is_none() || method.starts_with("notifications/") {
            return JsonRpcDispatchResult::AcceptedNotification;
        }
        let req_id = id.unwrap_or(Value::Null);

        let resp = match method {
            "initialize" => self.handle_initialize(req_id, &params),
            "ping" => jsonrpc_ok(req_id, json!({})),
            "tools/list" => self.handle_tools_list(req_id, ctx).await,
            "tools/call" => self.handle_tools_call(req_id, &params, ctx).await,
            other => jsonrpc_error(req_id, -32601, &format!("Method not found: {other}")),
        };
        JsonRpcDispatchResult::Response(resp)
    }

    fn handle_initialize(&self, id: Value, params: &Value) -> Value {
        let requested = params
            .get("protocolVersion")
            .and_then(Value::as_str)
            .unwrap_or(PREFERRED_PROTOCOL_VERSION);

        let negotiated = if SUPPORTED_PROTOCOL_VERSIONS.contains(&requested) {
            requested
        } else {
            PREFERRED_PROTOCOL_VERSION
        };

        jsonrpc_ok(
            id,
            json!({
                "protocolVersion": negotiated,
                "capabilities": {
                    "tools": {
                        "listChanged": false
                    }
                },
                "serverInfo": {
                    "name": "poolb-mail",
                    "version": env!("CARGO_PKG_VERSION")
                }
            }),
        )
    }

    async fn handle_tools_list(&self, id: Value, ctx: &McpRequestContext) -> Value {
        let settings = match self.settings_store.load_settings().await {
            Ok(s) => s,
            Err(e) => return jsonrpc_error(id, -32603, &e.to_string()),
        };

        let (enabled, matrix) = effective_policy(&settings, ctx.source);
        if !enabled {
            return jsonrpc_ok(id, json!({ "tools": [] }));
        }

        let tools: Vec<Value> = all_tool_definitions()
            .into_iter()
            .filter(|t| t.capability.is_allowed(matrix))
            .map(|t| {
                json!({
                    "name": t.name,
                    "description": t.description,
                    "inputSchema": t.input_schema,
                    "annotations": t.annotations,
                })
            })
            .collect();

        jsonrpc_ok(id, json!({ "tools": tools }))
    }

    async fn handle_tools_call(
        &self,
        id: Value,
        params: &Value,
        ctx: &McpRequestContext,
    ) -> Value {
        let started = Instant::now();
        let tool_name = params
            .get("name")
            .and_then(Value::as_str)
            .unwrap_or("")
            .trim()
            .to_string();
        let args = params
            .get("arguments")
            .cloned()
            .unwrap_or_else(|| json!({}));
        let args_summary = summarize_args(&args);

        let settings = match self.settings_store.load_settings().await {
            Ok(s) => s,
            Err(e) => {
                self.record_audit(
                    ctx,
                    &tool_name,
                    &args_summary,
                    McpAuditDecision::Error,
                    started.elapsed().as_millis() as u64,
                )
                .await;
                return jsonrpc_error(id, -32603, &e.to_string());
            }
        };

        let (enabled, matrix) = effective_policy(&settings, ctx.source);
        let hidden_accounts = match ctx.source {
            McpAuditSource::Cli => &settings.cli.hidden_account_ids,
            McpAuditSource::McpHttp | McpAuditSource::McpStdio => &settings.mcp.hidden_account_ids,
        };

        // 1. Master enablement check (default OFF!)
        if !enabled {
            self.record_audit(
                ctx,
                &tool_name,
                &args_summary,
                McpAuditDecision::DeniedDisabled,
                started.elapsed().as_millis() as u64,
            )
            .await;
            let msg = match ctx.source {
                McpAuditSource::Cli => {
                    "CLI IPC is disabled in Poolb Mail Settings -> Command Line."
                }
                McpAuditSource::McpHttp | McpAuditSource::McpStdio => {
                    "MCP server is disabled in Poolb Mail Settings -> MCP."
                }
            };
            return tool_error_result(id, msg);
        }

        // 2. Lookup tool definition
        let Some(tool_def) = find_tool_definition(&tool_name) else {
            self.record_audit(
                ctx,
                &tool_name,
                &args_summary,
                McpAuditDecision::Error,
                started.elapsed().as_millis() as u64,
            )
            .await;
            return jsonrpc_error(id, -32602, &format!("Unknown tool: {tool_name}"));
        };

        // 3. Granular McpCapabilityMatrix check (send_mail defaults to false!)
        if !tool_def.capability.is_allowed(matrix) {
            self.record_audit(
                ctx,
                &tool_name,
                &args_summary,
                McpAuditDecision::DeniedCapability,
                started.elapsed().as_millis() as u64,
            )
            .await;
            return tool_error_result(
                id,
                &format!(
                    "Permission denied: tool '{tool_name}' is not enabled in Poolb Mail Settings -> MCP."
                ),
            );
        }

        // 4. High-risk confirmation gate (send_email / reply_to_email)
        let mut was_user_approved = false;
        if tool_def.capability.requires_high_risk_confirmation() && matrix.confirm_high_risk_actions
        {
            let conf_req = McpConfirmationRequest {
                client_name: ctx.client_name.clone(),
                tool_name: tool_name.clone(),
                summary: args_summary.clone(),
                arguments: args.clone(),
            };
            match self.confirmation_handler.confirm(conf_req).await {
                Ok(true) => {
                    was_user_approved = true;
                }
                Ok(false) => {
                    self.record_audit(
                        ctx,
                        &tool_name,
                        &args_summary,
                        McpAuditDecision::UserRejected,
                        started.elapsed().as_millis() as u64,
                    )
                    .await;
                    return tool_error_result(
                        id,
                        &format!("Action '{tool_name}' was rejected by the user."),
                    );
                }
                Err(e) => {
                    self.record_audit(
                        ctx,
                        &tool_name,
                        &args_summary,
                        McpAuditDecision::Error,
                        started.elapsed().as_millis() as u64,
                    )
                    .await;
                    return tool_error_result(id, &format!("Confirmation failed: {e}"));
                }
            }
        }

        // 5. Execute tool with hidden-account & OTP/Trash guardrails
        match self
            .executor
            .execute(&tool_name, &args, hidden_accounts)
            .await
        {
            Ok(result_val) => {
                let decision = if was_user_approved {
                    McpAuditDecision::UserApproved
                } else {
                    McpAuditDecision::Allowed
                };
                self.record_audit(
                    ctx,
                    &tool_name,
                    &args_summary,
                    decision,
                    started.elapsed().as_millis() as u64,
                )
                .await;
                let text = serde_json::to_string(&result_val).unwrap_or_else(|_| "{}".to_string());
                jsonrpc_ok(
                    id,
                    json!({
                        "content": [{ "type": "text", "text": text }],
                        "structuredContent": result_val,
                        "isError": false,
                    }),
                )
            }
            Err(err) => {
                let decision = classify_error_decision(&err);
                self.record_audit(
                    ctx,
                    &tool_name,
                    &args_summary,
                    decision,
                    started.elapsed().as_millis() as u64,
                )
                .await;
                tool_error_result(id, &err.to_string())
            }
        }
    }

    /// Persists an audit entry to `AuditStore` and emits `AppEvent::McpAuditLogged`.
    pub async fn record_audit(
        &self,
        ctx: &McpRequestContext,
        tool_name: &str,
        args_summary: &str,
        decision: McpAuditDecision,
        duration_ms: u64,
    ) {
        let entry = McpAuditEntry {
            id: new_id(),
            timestamp: now_ms(),
            source: ctx.source,
            client_name: ctx.client_name.clone(),
            tool_name: tool_name.to_string(),
            args_summary: args_summary.to_string(),
            decision,
            duration_ms,
        };
        let _ = self.audit_store.append_audit_entry(&entry).await;
        self.event_bus.emit(AppEvent::McpAuditLogged { entry });
    }
}

fn effective_policy(
    settings: &poolb_core::AppSettings,
    source: McpAuditSource,
) -> (bool, &McpCapabilityMatrix) {
    match source {
        McpAuditSource::Cli => (settings.cli.enabled, &settings.cli.capabilities),
        McpAuditSource::McpHttp | McpAuditSource::McpStdio => {
            (settings.mcp.enabled, &settings.mcp.capabilities)
        }
    }
}

fn classify_error_decision(err: &PoolbError) -> McpAuditDecision {
    match err {
        PoolbError::PermissionDenied(msg) => {
            let lower = msg.to_ascii_lowercase();
            if lower.contains("trash") || lower.contains("shield") || lower.contains("verification") {
                McpAuditDecision::DeniedTrashOrOtp
            } else if lower.contains("hidden account") || lower.contains("scope") {
                McpAuditDecision::DeniedAccountScope
            } else {
                McpAuditDecision::DeniedCapability
            }
        }
        _ => McpAuditDecision::Error,
    }
}

fn summarize_args(args: &Value) -> String {
    let raw = serde_json::to_string(args).unwrap_or_default();
    let redacted = poolb_core::redact::DiagnosticsRedactor::redact(&raw);
    poolb_ai::shield::truncate_chars(&redacted, 200).to_string()
}

pub(crate) fn jsonrpc_ok(id: Value, result: Value) -> Value {
    json!({
        "jsonrpc": "2.0",
        "id": id,
        "result": result,
    })
}

pub(crate) fn jsonrpc_error(id: Value, code: i64, message: &str) -> Value {
    json!({
        "jsonrpc": "2.0",
        "id": id,
        "error": {
            "code": code,
            "message": message,
        }
    })
}

fn tool_error_result(id: Value, message: &str) -> Value {
    jsonrpc_ok(
        id,
        json!({
            "content": [{ "type": "text", "text": message }],
            "isError": true,
        }),
    )
}
