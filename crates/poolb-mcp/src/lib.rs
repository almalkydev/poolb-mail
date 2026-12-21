//! `poolb-mcp` — Local-only MCP `2025-06-18` server (hardened `127.0.0.1` Streamable HTTP
//! + stdio JSON-RPC server/bridge) and 6 one-click client config installers for **Poolb Mail**.

pub mod http;
pub mod installers;
pub mod server;
pub mod stdio;
pub mod tools;

use std::path::Path;
use std::sync::{Arc, Mutex};

use secrecy::ExposeSecret;
use serde_json::Value;

use poolb_ai::AiEngine;
use poolb_core::crypto::generate_bearer_token;
use poolb_core::ipc::{McpClientInstallStatus, McpServerStatusResponse};
use poolb_core::{
    AccountStore, AuditStore, CalendarStore, ContactStore, EventBus, MailStore,
    McpClientInstallTarget, MemoryStore, NoteBookmarkStore, PoolbError, PoolbResult, SecretHint,
    SecretScope, SecretVault, SettingsStore,
};

use crate::http::{LoopbackBindConfig, McpHttpHandle, start_mcp_http_server};
use crate::installers::{
    InstallPreview, InstallResult, InstallerPathOverrides, inspect_all_clients, install_client,
    preview_install, uninstall_client,
};
use crate::server::{
    DenyHighRiskByDefault, JsonRpcDispatchResult, McpConfirmationHandler, McpDispatcher,
    McpRequestContext,
};
use crate::tools::McpToolExecutor;

/// Hexagonal trait dependencies required to construct [`McpServer`].
pub struct McpServerDeps {
    pub mail_store: Arc<dyn MailStore>,
    pub account_store: Arc<dyn AccountStore>,
    pub calendar_store: Arc<dyn CalendarStore>,
    pub contact_store: Arc<dyn ContactStore>,
    pub note_bookmark_store: Arc<dyn NoteBookmarkStore>,
    pub memory_store: Arc<dyn MemoryStore>,
    pub settings_store: Arc<dyn SettingsStore>,
    pub audit_store: Arc<dyn AuditStore>,
    pub secrets: Arc<dyn SecretVault>,
    pub event_bus: Arc<dyn EventBus>,
    pub ai_engine: Option<Arc<AiEngine>>,
    pub confirmation_handler: Option<Arc<dyn McpConfirmationHandler>>,
}

/// High-level local-only MCP Server facade cleanly constructible by `builder-desktop` and `poolb-cli`.
pub struct McpServer {
    dispatcher: Arc<McpDispatcher>,
    settings_store: Arc<dyn SettingsStore>,
    audit_store: Arc<dyn AuditStore>,
    secrets: Arc<dyn SecretVault>,
    http_handle: Mutex<Option<McpHttpHandle>>,
}

impl McpServer {
    /// Constructs a new [`McpServer`] wired to `poolb-core` trait ports.
    #[must_use]
    pub fn new(deps: McpServerDeps) -> Self {
        let executor = Arc::new(McpToolExecutor {
            mail_store: deps.mail_store,
            account_store: deps.account_store,
            calendar_store: deps.calendar_store,
            contact_store: deps.contact_store,
            note_bookmark_store: deps.note_bookmark_store,
            memory_store: deps.memory_store,
            settings_store: deps.settings_store.clone(),
            event_bus: deps.event_bus.clone(),
            ai_engine: deps.ai_engine,
        });
        let confirmation_handler = deps
            .confirmation_handler
            .unwrap_or_else(|| Arc::new(DenyHighRiskByDefault));

        let dispatcher = Arc::new(McpDispatcher {
            executor,
            settings_store: deps.settings_store.clone(),
            audit_store: deps.audit_store.clone(),
            event_bus: deps.event_bus,
            confirmation_handler,
        });

        Self {
            dispatcher,
            settings_store: deps.settings_store,
            audit_store: deps.audit_store,
            secrets: deps.secrets,
            http_handle: Mutex::new(None),
        }
    }

    /// Ensures a 256-bit CSPRNG MCP bearer token exists in `SecretVault`, returning a safe hint.
    pub async fn ensure_bearer_token(&self) -> PoolbResult<SecretHint> {
        if let Some(existing) = self
            .secrets
            .get_secret(&SecretScope::McpBearerToken, "default")
            .await?
        {
            return Ok(SecretHint::from_secret(existing.expose_secret()));
        }
        self.rotate_bearer_token().await
    }

    /// Generates and persists a fresh 256-bit CSPRNG MCP bearer token (`poolb_<64 hex>`).
    pub async fn rotate_bearer_token(&self) -> PoolbResult<SecretHint> {
        let token = generate_bearer_token("poolb")?;
        let hint = SecretHint::from_secret(token.expose_secret());
        self.secrets
            .set_secret(&SecretScope::McpBearerToken, "default", token)
            .await?;

        let mut settings = self.settings_store.load_settings().await?;
        settings.mcp.token_hint = hint.hint.clone();
        self.settings_store.save_settings(&settings).await?;

        Ok(hint)
    }

    /// Starts the Streamable HTTP server strictly bound to `127.0.0.1:<port>` if `mcp.enabled == true`.
    pub async fn start_http(&self) -> PoolbResult<McpServerStatusResponse> {
        let settings = self.settings_store.load_settings().await?;
        if !settings.mcp.enabled {
            return Err(PoolbError::PermissionDenied(
                "MCP server is disabled by default. Enable it in Settings -> MCP.".to_string(),
            ));
        }
        self.ensure_bearer_token().await?;
        let config = LoopbackBindConfig::loopback(settings.mcp.port);
        self.start_http_with_config(config).await
    }

    /// Starts the Streamable HTTP server with an explicit validated [`LoopbackBindConfig`].
    pub async fn start_http_with_config(
        &self,
        config: LoopbackBindConfig,
    ) -> PoolbResult<McpServerStatusResponse> {
        self.ensure_bearer_token().await?;
        let handle =
            start_mcp_http_server(config, self.dispatcher.clone(), self.secrets.clone()).await?;
        {
            let mut guard = self
                .http_handle
                .lock()
                .map_err(|_| PoolbError::Internal("MCP handle lock poisoned".to_string()))?;
            *guard = Some(handle);
        }
        self.status().await
    }

    /// Gracefully stops the running loopback HTTP server (if any).
    pub async fn stop_http(&self) -> PoolbResult<()> {
        let handle = {
            let mut guard = self
                .http_handle
                .lock()
                .map_err(|_| PoolbError::Internal("MCP handle lock poisoned".to_string()))?;
            guard.take()
        };
        if let Some(h) = handle {
            h.shutdown().await;
        }
        Ok(())
    }

    /// Returns live MCP HTTP server status, endpoint URL, masked token hint, and recent activity.
    pub async fn status(&self) -> PoolbResult<McpServerStatusResponse> {
        let settings = self.settings_store.load_settings().await?;
        let (running, endpoint_url, port) = {
            let guard = self
                .http_handle
                .lock()
                .map_err(|_| PoolbError::Internal("MCP handle lock poisoned".to_string()))?;
            match &*guard {
                Some(h) => (true, h.endpoint_url.clone(), h.local_addr.port()),
                None => (
                    false,
                    format!("http://127.0.0.1:{}/mcp", settings.mcp.port),
                    settings.mcp.port,
                ),
            }
        };

        let token_hint = self
            .secrets
            .secret_hint(&SecretScope::McpBearerToken, "default")
            .await?;
        let recent = self.audit_store.list_audit_entries(None, 1).await?;
        let last = recent.into_iter().next();

        Ok(McpServerStatusResponse {
            running,
            endpoint_url,
            port,
            token_hint,
            last_client_name: last.as_ref().map(|e| e.client_name.clone()),
            last_activity_at: last.map(|e| e.timestamp),
        })
    }

    /// Dispatches a JSON-RPC 2.0 payload directly in-process.
    pub async fn handle_jsonrpc(
        &self,
        payload: Value,
        ctx: &McpRequestContext,
    ) -> JsonRpcDispatchResult {
        self.dispatcher.dispatch(payload, ctx).await
    }

    /// Runs the in-process stdio JSON-RPC 2.0 server over `stdin` / `stdout`.
    pub async fn run_stdio(&self) -> PoolbResult<()> {
        stdio::run_stdio(self.dispatcher.clone()).await
    }

    /// Exposes the underlying [`McpDispatcher`] for custom transports or tests.
    #[must_use]
    pub fn dispatcher(&self) -> &Arc<McpDispatcher> {
        &self.dispatcher
    }

    // -----------------------------------------------------------------------
    // 6 One-Click Client Installers
    // -----------------------------------------------------------------------

    #[must_use]
    pub fn inspect_clients(
        &self,
        exe_path: &Path,
        overrides: Option<&InstallerPathOverrides>,
    ) -> Vec<McpClientInstallStatus> {
        inspect_all_clients(exe_path, overrides)
    }

    pub fn preview_client_install(
        &self,
        target: McpClientInstallTarget,
        exe_path: &Path,
        overrides: Option<&InstallerPathOverrides>,
    ) -> PoolbResult<InstallPreview> {
        preview_install(target, exe_path, overrides)
    }

    pub fn install_client(
        &self,
        target: McpClientInstallTarget,
        exe_path: &Path,
        overrides: Option<&InstallerPathOverrides>,
    ) -> PoolbResult<InstallResult> {
        install_client(target, exe_path, overrides)
    }

    pub fn uninstall_client(
        &self,
        target: McpClientInstallTarget,
        overrides: Option<&InstallerPathOverrides>,
    ) -> PoolbResult<InstallResult> {
        uninstall_client(target, overrides)
    }
}
