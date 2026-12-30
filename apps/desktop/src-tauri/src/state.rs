//! Composition root: wires `poolb-db`, `poolb-mail`, `poolb-ai`, and `poolb-mcp` into one shared
//! [`AppState`] and forwards coalesced backend events to the UI.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use async_trait::async_trait;
use poolb_ai::{AiEngine, AiEngineDeps};
use poolb_core::{
    AppEvent, EventBus, InMemoryEventBus, InMemorySecretVault, PoolbError, PoolbResult,
    SecretVault, TimestampMs, WindowsCredentialVault,
};
use poolb_db::PoolbDb;
use poolb_mail::MailEngine;
use poolb_mcp::server::{McpConfirmationHandler, McpConfirmationRequest};
use poolb_mcp::{McpServer, McpServerDeps};

use crate::updater::UpdaterState;

/// Native interactive OS confirmation prompt for high-risk MCP/CLI actions (`send_email`,
/// `reply_to_email`) when `confirm_high_risk_actions == true`.
#[derive(Debug, Default)]
struct NativeMcpConfirmationHandler;

#[async_trait]
impl McpConfirmationHandler for NativeMcpConfirmationHandler {
    async fn confirm(&self, req: McpConfirmationRequest) -> PoolbResult<bool> {
        #[cfg(windows)]
        {
            let client = if req.client_name.trim().is_empty() {
                "External app".to_string()
            } else {
                req.client_name.clone()
            };
            let action = match req.tool_name.as_str() {
                "send_email" => "Send a new email",
                "reply_to_email" => "Reply to an email",
                other => other,
            };
            let mut details = format!("{client} wants to: {action}\n");
            if let Some(to) = req.arguments.get("to") {
                let to_str = match to {
                    serde_json::Value::String(s) => s.clone(),
                    serde_json::Value::Array(arr) => arr
                        .iter()
                        .filter_map(serde_json::Value::as_str)
                        .collect::<Vec<_>>()
                        .join(", "),
                    _ => String::new(),
                };
                if !to_str.is_empty() {
                    details.push_str(&format!("\nTo: {to_str}"));
                }
            }
            if let Some(subj) = req
                .arguments
                .get("subject")
                .and_then(serde_json::Value::as_str)
                .filter(|s| !s.trim().is_empty())
            {
                details.push_str(&format!("\nSubject: {subj}"));
            }
            if let Some(body) = req
                .arguments
                .get("body")
                .and_then(serde_json::Value::as_str)
                .filter(|s| !s.trim().is_empty())
            {
                let preview: String = body.chars().take(180).collect();
                details.push_str(&format!("\n\nPreview:\n{preview}"));
                if body.chars().count() > 180 {
                    details.push('…');
                }
            }
            details.push_str("\n\nAllow Poolb Mail to execute this action?");

            let approved = tokio::task::spawn_blocking(move || {
                use ::windows::Win32::UI::WindowsAndMessaging::{
                    IDYES, MB_DEFBUTTON2, MB_ICONWARNING, MB_SETFOREGROUND, MB_TOPMOST, MB_YESNO,
                    MessageBoxW,
                };
                use ::windows::core::PCWSTR;

                let title_w: Vec<u16> = "Poolb Mail — Confirm High-Risk Action"
                    .encode_utf16()
                    .chain(std::iter::once(0))
                    .collect();
                let text_w: Vec<u16> = details
                    .encode_utf16()
                    .chain(std::iter::once(0))
                    .collect();
                // SAFETY: `text_w` and `title_w` are valid null-terminated UTF-16 buffers alive
                // for the entire duration of `MessageBoxW`.
                let res = unsafe {
                    MessageBoxW(
                        None,
                        PCWSTR(text_w.as_ptr()),
                        PCWSTR(title_w.as_ptr()),
                        MB_YESNO | MB_ICONWARNING | MB_DEFBUTTON2 | MB_TOPMOST | MB_SETFOREGROUND,
                    )
                };
                res == IDYES
            })
            .await
            .map_err(|e| PoolbError::Internal(format!("confirmation prompt failed: {e}")))?;
            Ok(approved)
        }
        #[cfg(not(windows))]
        {
            let _ = req;
            Ok(false)
        }
    }
}

/// Canonical desktop application version sourced from `apps/desktop/src-tauri/Cargo.toml`.
pub const APP_VERSION: &str = env!("CARGO_PKG_VERSION");

/// Name of the Tauri event carrying every coalesced [`AppEvent`] to the frontend.
pub const UI_EVENT_NAME: &str = "poolb:event";

/// Per-message state captured before a batch action so it can be reverted via `undo_action`.
#[derive(Debug, Clone)]
pub struct MessageSnapshot {
    pub id: String,
    pub folder_id: String,
    pub is_read: bool,
    pub is_starred: bool,
    pub label_keys: Vec<String>,
}

#[derive(Debug, Clone)]
pub struct UndoSnapshot {
    pub expires_at: TimestampMs,
    pub messages: Vec<MessageSnapshot>,
}

/// Selects which secret vault backs credentials.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VaultMode {
    /// Windows Credential Manager (normal operation).
    Windows,
    /// Ephemeral in-memory vault (smoke tests; no personal credential access).
    InMemory,
}

/// Shared application services used by Tauri commands, protocols, the tray, and the pipe server.
pub struct AppState {
    pub db: Arc<PoolbDb>,
    pub mail: Arc<MailEngine>,
    pub ai: Arc<AiEngine>,
    pub mcp: Arc<McpServer>,
    pub updater: Arc<UpdaterState>,
    pub vault: Arc<dyn SecretVault>,
    pub bus: Arc<InMemoryEventBus>,
    pub data_dir: PathBuf,
    pub started_at: Instant,
    pub undo: Mutex<HashMap<String, UndoSnapshot>>,
    pub active_ai_chat_cancel: Mutex<Option<tokio_util::sync::CancellationToken>>,
    pub active_ai_inline_cancel: Mutex<Option<tokio_util::sync::CancellationToken>>,
}

impl AppState {
    /// Builds every service against `data_dir`. Must run inside a Tokio runtime context.
    pub fn build(data_dir: PathBuf, vault_mode: VaultMode) -> PoolbResult<Arc<Self>> {
        let db = Arc::new(PoolbDb::open(&data_dir)?);
        let vault: Arc<dyn SecretVault> = match vault_mode {
            VaultMode::Windows => Arc::new(WindowsCredentialVault::new()),
            VaultMode::InMemory => Arc::new(InMemorySecretVault::new()),
        };
        let bus = Arc::new(InMemoryEventBus::new());
        let events: Arc<dyn EventBus> = bus.clone();

        let mail = Arc::new(MailEngine::from_unified(
            db.clone(),
            vault.clone(),
            events.clone(),
        ));

        let ai = Arc::new(AiEngine::new(AiEngineDeps {
            mail_store: db.clone(),
            account_store: db.clone(),
            calendar_store: db.clone(),
            memory_store: db.clone(),
            settings_store: db.clone(),
            secrets: vault.clone(),
            event_bus: events.clone(),
            translation_models_dir: Some(data_dir.join("translation-models")),
        })?);

        let confirmation_handler: Option<Arc<dyn McpConfirmationHandler>> = match vault_mode {
            VaultMode::Windows => Some(Arc::new(NativeMcpConfirmationHandler)),
            VaultMode::InMemory => None,
        };

        let mcp = Arc::new(McpServer::new(McpServerDeps {
            mail_store: db.clone(),
            account_store: db.clone(),
            calendar_store: db.clone(),
            contact_store: db.clone(),
            note_bookmark_store: db.clone(),
            memory_store: db.clone(),
            settings_store: db.clone(),
            audit_store: db.clone(),
            secrets: vault.clone(),
            event_bus: events,
            ai_engine: Some(ai.clone()),
            confirmation_handler,
        }));

        Ok(Arc::new(Self {
            db,
            mail,
            ai,
            mcp,
            updater: Arc::new(UpdaterState::new(APP_VERSION)),
            vault,
            bus,
            data_dir,
            started_at: Instant::now(),
            undo: Mutex::new(HashMap::new()),
            active_ai_chat_cancel: Mutex::new(None),
            active_ai_inline_cancel: Mutex::new(None),
        }))
    }

    /// Loads persisted settings into the lock-free mail snapshot and starts background workers.
    pub async fn start_services(&self) -> PoolbResult<()> {
        use poolb_core::SettingsStore;
        let settings = self.db.load_settings().await?;
        self.mail.reload_settings().await?;
        self.mail.start_background_workers();
        if settings.mcp.enabled
            && let Err(e) = self.mcp.start_http().await
        {
            tracing::warn!("MCP loopback server did not start: {e}");
        }
        if settings.cli.installed_on_path {
            crate::cli_path::sync_installed_cli_binary();
        }
        Ok(())
    }

    /// Stops workers and flushes the database.
    pub async fn shutdown(&self) {
        self.mail.shutdown();
        let _ = self.mcp.stop_http().await;
        self.db.shutdown();
    }

    pub fn store_undo(&self, token: String, snapshot: UndoSnapshot) -> PoolbResult<()> {
        let mut map = self
            .undo
            .lock()
            .map_err(|_| PoolbError::Internal("undo registry poisoned".into()))?;
        let now = poolb_core::now_ms();
        map.retain(|_, v| v.expires_at > now);
        map.insert(token, snapshot);
        Ok(())
    }

    pub fn take_undo(&self, token: &str) -> PoolbResult<Option<UndoSnapshot>> {
        let mut map = self
            .undo
            .lock()
            .map_err(|_| PoolbError::Internal("undo registry poisoned".into()))?;
        Ok(map.remove(token))
    }
}

/// Drains the shared bus every 50 ms, coalesces bursts, and hands batches to `sink`.
pub fn spawn_event_forwarder<F>(bus: Arc<InMemoryEventBus>, sink: F)
where
    F: Fn(Vec<AppEvent>) + Send + 'static,
{
    std::thread::Builder::new()
        .name("poolb-event-forwarder".into())
        .spawn(move || {
            loop {
                std::thread::sleep(Duration::from_millis(50));
                let drained = bus.drain();
                if drained.is_empty() {
                    continue;
                }
                sink(AppEvent::coalesce(drained));
            }
        })
        .ok();
}

/// Resolves `%LOCALAPPDATA%\PoolbMail` (falling back to the working directory).
#[must_use]
pub fn default_data_dir() -> PathBuf {
    std::env::var_os("LOCALAPPDATA")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("."))
        .join("PoolbMail")
}
