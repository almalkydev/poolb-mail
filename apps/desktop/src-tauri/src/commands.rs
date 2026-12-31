//! Every `#[tauri::command]` invoked by `apps/desktop/src/lib/transport.ts`.
//!
//! Command names and argument keys mirror the frontend contract verbatim (Tauri maps the
//! camelCase JS keys onto the snake_case Rust parameters).

use std::path::PathBuf;
use std::sync::Arc;

use poolb_core::ipc::*;
use poolb_core::*;
use secrecy::{ExposeSecret, SecretString};
use serde_json::{Value, json};
use tauri::{AppHandle, State};
use tokio_util::sync::CancellationToken;

use crate::autostart::{self, LaunchAtLoginStatus};
use crate::error::{CmdError, CmdResult};
use crate::state::{APP_VERSION, AppState, MessageSnapshot, UndoSnapshot};
use crate::updater::{
    self, StagedUpdate, UpdateCheckResult, UpdateDownloadInstallResult, UpdateStatusResponse,
};
use crate::{sync, windows};

type S<'a> = State<'a, Arc<AppState>>;

fn about_info() -> AboutInfo {
    AboutInfo {
        version: APP_VERSION.to_string(),
        repository_url: format!("https://github.com/{}", updater::GITHUB_REPO),
        ..AboutInfo::default()
    }
}

// ---------------------------------------------------------------------------
// Bootstrap & Settings
// ---------------------------------------------------------------------------

#[tauri::command]
pub async fn app_bootstrap(state: S<'_>) -> CmdResult<AppBootstrapResponse> {
    // Run all 6 initial SQLite read queries concurrently across the 4-reader WAL pool.
    let (mut settings, accounts, workspaces, labels, folders, search_folders) = tokio::try_join!(
        state.db.load_settings(),
        state.db.list_accounts(),
        state.db.list_workspaces(),
        state.db.list_labels(),
        state.db.list_folders(None),
        state.db.list_search_folders(),
    )?;
    settings.cli.installed_on_path = crate::cli_path::is_installed_on_path();
    Ok(AppBootstrapResponse {
        settings,
        accounts,
        workspaces,
        labels,
        folders,
        search_folders,
        about: about_info(),
    })
}

#[tauri::command]
pub async fn get_settings(state: S<'_>) -> CmdResult<AppSettings> {
    let mut settings = state.db.load_settings().await?;
    settings.cli.installed_on_path = crate::cli_path::is_installed_on_path();
    Ok(settings)
}

#[tauri::command]
pub async fn save_settings(
    app: AppHandle,
    state: S<'_>,
    settings: AppSettings,
) -> CmdResult<AppSettings> {
    let previous = state.db.load_settings().await?;
    state.db.save_settings(&settings).await?;
    let mut saved = state.mail.reload_settings().await?;

    if previous.general.launch_at_login != saved.general.launch_at_login {
        let keep_minimized = autostart::get_launch_at_login()
            .map(|s| s.start_minimized)
            .unwrap_or(false);
        if let Err(e) =
            autostart::set_launch_at_login(saved.general.launch_at_login, keep_minimized)
        {
            tracing::warn!("syncing launch-at-login registry entry failed: {e}");
        }
    }

    if previous.mcp.enabled != saved.mcp.enabled || previous.mcp.port != saved.mcp.port {
        let _ = state.mcp.stop_http().await;
        if saved.mcp.enabled
            && let Err(e) = state.mcp.start_http().await
        {
            tracing::warn!("MCP loopback server did not start: {e}");
            saved.mcp.enabled = false;
            let _ = state.db.save_settings(&saved).await;
            let _ = state.mail.reload_settings().await;
            state.bus.emit(AppEvent::SettingsChanged {
                settings: Box::new(saved.clone()),
            });
            return Err(PoolbError::Network(format!(
                "Could not start MCP server on 127.0.0.1:{}: {e}",
                saved.mcp.port
            ))
            .into());
        }
        // Refresh token hint after start_http ensures the 256-bit bearer token exists.
        if let Ok(fresh) = state.db.load_settings().await {
            saved = fresh;
        }
    }
    saved.cli.installed_on_path = crate::cli_path::is_installed_on_path();
    windows::apply_appearance(&app, &saved);
    state.bus.emit(AppEvent::SettingsChanged {
        settings: Box::new(saved.clone()),
    });
    Ok(saved)
}

// ---------------------------------------------------------------------------
// Accounts & Workspaces
// ---------------------------------------------------------------------------

#[tauri::command]
pub async fn list_provider_presets(state: S<'_>) -> CmdResult<Vec<ProviderPreset>> {
    Ok(state.mail.provider_presets())
}

#[tauri::command]
pub async fn detect_provider_config(
    state: S<'_>,
    email: String,
) -> CmdResult<poolb_mail::DetectedProviderConfig> {
    Ok(state.mail.detect_provider(&email).await)
}

#[tauri::command]
pub async fn add_account(state: S<'_>, request: AddAccountRequest) -> CmdResult<MailAccount> {
    let account = state.mail.add_account(&request).await?;
    state.bus.emit(AppEvent::FoldersChanged {
        account_id: account.id.clone(),
    });
    // Immediately kick off progressive mail sync & start real-time IMAP IDLE push on first login.
    let sync_state = Arc::clone(&state);
    let sync_account_id = account.id.clone();
    tauri::async_runtime::spawn(async move {
        crate::sync::sync_accounts(Arc::clone(&sync_state), Some(sync_account_id)).await;
        crate::sync::reconcile_idle_watchers(sync_state).await;
    });
    Ok(account)
}

#[tauri::command]
pub async fn update_account(state: S<'_>, account: MailAccount) -> CmdResult<MailAccount> {
    state.db.upsert_account(&account).await?;
    let idle_state = Arc::clone(&state);
    tauri::async_runtime::spawn(async move {
        crate::sync::reconcile_idle_watchers(idle_state).await;
    });
    Ok(state
        .db
        .get_account(&account.id)
        .await?
        .unwrap_or(account))
}

#[tauri::command]
pub async fn remove_account(state: S<'_>, account_id: String) -> CmdResult<()> {
    state.db.delete_account(&account_id).await?;
    let _ = state
        .vault
        .delete_secret(&SecretScope::MailPassword, &account_id)
        .await;
    let _ = state
        .vault
        .delete_secret(&SecretScope::OAuthTokens, &account_id)
        .await;
    state.bus.emit(AppEvent::FoldersChanged {
        account_id: account_id.clone(),
    });
    let idle_state = Arc::clone(&state);
    tauri::async_runtime::spawn(async move {
        crate::sync::reconcile_idle_watchers(idle_state).await;
    });
    Ok(())
}

#[tauri::command]
pub async fn test_account_connection(
    state: S<'_>,
    request: AddAccountRequest,
) -> CmdResult<TestAccountConnectionResponse> {
    if !request.email.contains('@') {
        return Ok(TestAccountConnectionResponse {
            imap_ok: false,
            smtp_ok: false,
            graph_fallback: false,
            error: Some("Please enter a valid email address.".into()),
        });
    }
    let detected = state.mail.detect_provider(&request.email).await;
    let is_resend = request.provider == MailProvider::Resend;
    let resolved_imap_port = request.imap_port.unwrap_or(detected.imap_port);
    let default_imap_tls = match resolved_imap_port {
        143 => TlsMode::StartTls,
        993 => TlsMode::ImplicitTls,
        _ => detected.imap_tls,
    };
    let resolved_smtp_port = request.smtp_port.unwrap_or(if is_resend {
        poolb_mail::RESEND_SMTP_PORT
    } else {
        detected.smtp_port
    });
    let default_smtp_tls = match resolved_smtp_port {
        587 | 2587 => TlsMode::StartTls,
        465 => TlsMode::ImplicitTls,
        _ => detected.smtp_tls,
    };
    let account = MailAccount {
        id: new_id(),
        provider: request.provider,
        auth_mode: if is_resend {
            AuthMode::ApiKey
        } else {
            request.auth_mode
        },
        email: request.email.trim().to_string(),
        display_name: request.display_name.clone().unwrap_or_default(),
        account_name: request
            .account_name
            .clone()
            .unwrap_or_else(|| request.email.clone()),
        username: if is_resend {
            poolb_mail::RESEND_SMTP_USERNAME.to_string()
        } else {
            request
                .username
                .clone()
                .unwrap_or_else(|| request.email.trim().to_string())
        },
        imap_host: if is_resend {
            String::new()
        } else {
            request.imap_host.clone().unwrap_or(detected.imap_host)
        },
        imap_port: resolved_imap_port,
        imap_tls: request.imap_tls.unwrap_or(default_imap_tls),
        smtp_host: request
            .smtp_host
            .clone()
            .filter(|s| !s.trim().is_empty())
            .unwrap_or_else(|| {
                if is_resend {
                    poolb_mail::RESEND_SMTP_HOST.to_string()
                } else {
                    detected.smtp_host
                }
            }),
        smtp_port: resolved_smtp_port,
        smtp_tls: request.smtp_tls.unwrap_or(default_smtp_tls),
        use_graph: false,
        oauth_client_id_override: request.oauth_client_id_override.clone(),
        oauth_tenant_id_override: request.oauth_tenant_id_override.clone(),
        color_index: 0,
        avatar_url: None,
        enabled: true,
        sort_order: 0,
        workspace_ids: Vec::new(),
        signature_id: None,
        reply_signature_id: None,
        default_alias_id: None,
        aliases: Vec::new(),
        default_calendar_id: None,
        notification_mode: Default::default(),
        unread_count: 0,
        sync_state: AccountSyncState::default(),
        created_at: now_ms(),
    };
    let password = request
        .password
        .as_ref()
        .filter(|p| !p.is_empty())
        .map(|p| {
            SecretString::from(poolb_mail::ProviderRegistry::normalize_password(
                request.provider,
                p,
            ))
        });
    Ok(state.mail.test_account_connection(&account, password).await)
}

#[tauri::command]
pub async fn start_oauth(
    state: S<'_>,
    request: OAuthStartRequest,
) -> CmdResult<OAuthStartResponse> {
    let server = state.mail.start_oauth_loopback(&request).await?;
    let auth_url = server.auth_url.clone();
    let state_id = new_id();

    let app_state = Arc::clone(&state);
    let req = request.clone();
    tauri::async_runtime::spawn(async move {
        match server.complete_and_exchange().await {
            Ok(tokens) => {
                let (jwt_email, jwt_name) = tokens
                    .id_token
                    .as_deref()
                    .map(extract_identity_from_id_token)
                    .unwrap_or((None, None));
                let email = req
                    .login_hint
                    .clone()
                    .filter(|e| e.contains('@'))
                    .or(jwt_email);
                let Some(email) = email else {
                    tracing::warn!("OAuth completed without email claim or login hint; account not created");
                    return;
                };
                let add = AddAccountRequest {
                    provider: req.provider,
                    auth_mode: AuthMode::OAuth2Pkce,
                    email,
                    display_name: jwt_name,
                    account_name: None,
                    username: None,
                    password: None,
                    imap_host: None,
                    imap_port: None,
                    imap_tls: None,
                    smtp_host: None,
                    smtp_port: None,
                    smtp_tls: None,
                    oauth_client_id_override: req.client_id_override.clone(),
                    oauth_tenant_id_override: req.tenant_id_override.clone(),
                };
                match app_state.mail.add_account(&add).await {
                    Ok(account) => {
                        if let Err(e) = app_state.mail.oauth.store_tokens(&account.id, &tokens).await
                        {
                            tracing::warn!("storing OAuth tokens failed: {e}");
                        }
                        let acc_id = account.id.clone();
                        app_state.bus.emit(AppEvent::FoldersChanged {
                            account_id: acc_id.clone(),
                        });
                        // Immediately kick off initial sync so inbox populates right after browser sign-in.
                        sync::sync_accounts(Arc::clone(&app_state), Some(acc_id)).await;
                    }
                    Err(e) => tracing::warn!("account creation after OAuth failed: {e}"),
                }
            }
            Err(e) => tracing::warn!("OAuth flow ended without tokens: {e}"),
        }
    });

    open_in_browser(&auth_url);
    Ok(OAuthStartResponse { auth_url, state_id })
}

/// Extracts `(email, name)` from an OIDC `id_token` JWT payload (received directly over TLS from
/// the provider's token endpoint). Best-effort only; never trusted for authorization decisions.
fn extract_identity_from_id_token(id_token: &str) -> (Option<String>, Option<String>) {
    use base64::Engine as _;
    let Some(payload_b64) = id_token.split('.').nth(1) else {
        return (None, None);
    };
    let Ok(bytes) = base64::engine::general_purpose::URL_SAFE_NO_PAD.decode(payload_b64) else {
        return (None, None);
    };
    let Ok(v) = serde_json::from_slice::<Value>(&bytes) else {
        return (None, None);
    };
    let email = ["email", "preferred_username", "upn"]
        .iter()
        .find_map(|k| v.get(*k).and_then(|s| s.as_str()))
        .map(str::trim)
        .filter(|s| s.contains('@'))
        .map(str::to_string);
    let name = v
        .get("name")
        .and_then(|s| s.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string);
    (email, name)
}

/// Validates an external URL prior to handing it to the OS shell/browser.
fn validate_external_launch_url(raw: &str) -> PoolbResult<url::Url> {
    let trimmed = raw.trim();
    if trimmed.is_empty()
        || trimmed.len() > 8192
        || trimmed
            .chars()
            .any(|c| c.is_control() || c == '"' || c == '\0')
    {
        return Err(PoolbError::InvalidInput("Invalid URL characters".into()));
    }
    let parsed = url::Url::parse(trimmed)
        .map_err(|_| PoolbError::InvalidInput("Invalid URL".into()))?;
    match parsed.scheme() {
        "https" | "http" => {
            if parsed.host().is_none() {
                return Err(PoolbError::InvalidInput("URL missing host".into()));
            }
            if !parsed.username().is_empty() || parsed.password().is_some() {
                return Err(PoolbError::InvalidInput(
                    "URLs with embedded credentials cannot be opened externally".into(),
                ));
            }
        }
        "mailto" => {
            // Reject sneaky whitespace/options or empty target in mailto URIs.
            if parsed.path().trim().is_empty() {
                return Err(PoolbError::InvalidInput("Empty mailto recipient".into()));
            }
        }
        other => {
            return Err(PoolbError::InvalidInput(format!(
                "Refusing to open unsupported URL scheme: {other}"
            )));
        }
    }
    Ok(parsed)
}

/// Opens `url` in the default system browser. Strictly allowlists `https://`, `http://`, and `mailto:`.
fn open_in_browser(url: &str) {
    let Ok(parsed) = validate_external_launch_url(url) else {
        return;
    };
    #[cfg(windows)]
    {
        use std::ffi::OsStr;
        use std::os::windows::ffi::OsStrExt;
        use ::windows::Win32::Foundation::HWND;
        use ::windows::Win32::UI::Shell::ShellExecuteW;
        use ::windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;
        use ::windows::core::PCWSTR;

        let verb: Vec<u16> = OsStr::new("open")
            .encode_wide()
            .chain(std::iter::once(0))
            .collect();
        let target: Vec<u16> = OsStr::new(parsed.as_str())
            .encode_wide()
            .chain(std::iter::once(0))
            .collect();
        // SAFETY: Both `verb` and `target` are NUL-terminated UTF-16 strings valid for the call,
        // and `parsed` is a validated `http(s)` or `mailto:` URI (no `rundll32` argument quirks).
        unsafe {
            let _ = ShellExecuteW(
                Some(HWND::default()),
                PCWSTR(verb.as_ptr()),
                PCWSTR(target.as_ptr()),
                PCWSTR::null(),
                PCWSTR::null(),
                SW_SHOWNORMAL,
            );
        }
    }
    #[cfg(target_os = "macos")]
    {
        let _ = std::process::Command::new("open")
            .arg(parsed.as_str())
            .spawn();
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        let _ = std::process::Command::new("xdg-open")
            .arg(parsed.as_str())
            .spawn();
    }
}

#[tauri::command]
pub async fn open_external_url(url: String) -> CmdResult<()> {
    let parsed = validate_external_launch_url(&url)?;
    open_in_browser(parsed.as_str());
    Ok(())
}

#[tauri::command]
pub async fn sync_account(state: S<'_>, account_id: Option<String>) -> CmdResult<()> {
    sync::sync_accounts(Arc::clone(&state), account_id).await;
    sync::reconcile_idle_watchers(Arc::clone(&state)).await;
    Ok(())
}

#[tauri::command]
pub async fn fetch_older_messages(
    state: S<'_>,
    account_id: Option<String>,
    folder_id: Option<String>,
    mailbox_role: Option<MailboxRole>,
    count: Option<u32>,
) -> CmdResult<Value> {
    let (fetched, has_more) = sync::fetch_older_folder_messages(
        Arc::clone(&state),
        account_id,
        folder_id,
        mailbox_role,
        count.unwrap_or(50) as usize,
    )
    .await?;
    Ok(json!({ "fetched": fetched, "hasMore": has_more }))
}

#[tauri::command]
pub async fn save_workspace(state: S<'_>, workspace: Workspace) -> CmdResult<Workspace> {
    state.db.upsert_workspace(&workspace).await?;
    Ok(workspace)
}

#[tauri::command]
pub async fn delete_workspace(state: S<'_>, workspace_id: String) -> CmdResult<()> {
    Ok(state.db.delete_workspace(&workspace_id).await?)
}

// ---------------------------------------------------------------------------
// Folders, Labels, Search Folders
// ---------------------------------------------------------------------------

#[tauri::command]
pub async fn list_folders(state: S<'_>, account_id: Option<String>) -> CmdResult<Vec<Folder>> {
    Ok(state.db.list_folders(account_id.as_ref()).await?)
}

#[tauri::command]
pub async fn create_folder(
    state: S<'_>,
    account_id: String,
    name: String,
    parent_path: Option<String>,
) -> CmdResult<Folder> {
    let existing = state.db.list_folders(Some(&account_id)).await?;
    let delimiter = existing
        .iter()
        .find_map(|f| f.delimiter.clone())
        .unwrap_or_else(|| "/".to_string());
    let path = match parent_path.as_deref().filter(|p| !p.is_empty()) {
        Some(parent) => format!("{parent}{delimiter}{name}"),
        None => name.clone(),
    };
    let folder = Folder {
        id: new_id(),
        account_id: account_id.clone(),
        path,
        name,
        delimiter: Some(delimiter),
        role: MailboxRole::Other,
        is_selectable: true,
        show_in_sidebar: true,
        uid_validity: 0,
        uid_next: 1,
        highest_modseq: None,
        delta_link: None,
        unread_count: 0,
        total_count: 0,
        sort_order: i32::try_from(existing.len()).unwrap_or(0) + 10,
    };
    state.db.upsert_folder(&folder).await?;
    state.bus.emit(AppEvent::FoldersChanged { account_id });
    Ok(folder)
}

#[tauri::command]
pub async fn update_folder(state: S<'_>, folder: Folder) -> CmdResult<Folder> {
    state.db.upsert_folder(&folder).await?;
    state.bus.emit(AppEvent::FoldersChanged {
        account_id: folder.account_id.clone(),
    });
    Ok(folder)
}

#[tauri::command]
pub async fn delete_folder(state: S<'_>, folder_id: String) -> CmdResult<()> {
    let account_id = state
        .db
        .list_folders(None)
        .await?
        .into_iter()
        .find(|f| f.id == folder_id)
        .map(|f| f.account_id);
    state.db.delete_folder(&folder_id).await?;
    if let Some(account_id) = account_id {
        state.bus.emit(AppEvent::FoldersChanged { account_id });
    }
    Ok(())
}

#[tauri::command]
pub async fn list_labels(state: S<'_>) -> CmdResult<Vec<MailLabel>> {
    Ok(state.db.list_labels().await?)
}

#[tauri::command]
pub async fn save_label(state: S<'_>, label: MailLabel) -> CmdResult<MailLabel> {
    state.db.upsert_label(&label).await?;
    Ok(label)
}

#[tauri::command]
pub async fn delete_label(state: S<'_>, label_key: String) -> CmdResult<()> {
    Ok(state.db.delete_label(&label_key).await?)
}

#[tauri::command]
pub async fn save_search_folder(
    state: S<'_>,
    search_folder: SearchFolder,
) -> CmdResult<SearchFolder> {
    state.db.upsert_search_folder(&search_folder).await?;
    Ok(search_folder)
}

#[tauri::command]
pub async fn delete_search_folder(state: S<'_>, id: String) -> CmdResult<()> {
    Ok(state.db.delete_search_folder(&id).await?)
}

// ---------------------------------------------------------------------------
// Threads, Messages, Search, Batch Actions
// ---------------------------------------------------------------------------

#[tauri::command]
pub async fn list_threads(state: S<'_>, query: ThreadListQuery) -> CmdResult<PageResponse<Thread>> {
    Ok(state.db.list_threads(&query).await?)
}

fn is_safe_raster_image_mime(mime: &str) -> bool {
    let base = mime.split(';').next().unwrap_or("").trim().to_ascii_lowercase();
    matches!(
        base.as_str(),
        "image/png" | "image/jpeg" | "image/jpg" | "image/gif" | "image/webp" | "image/bmp" | "image/x-icon"
    )
}

fn percent_encode_cid_segment(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    for b in raw.bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'~' | b'@') {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

/// Replaces `poolb-cid://` / `http://poolb-cid.localhost/` / `cid:` references in a message's
/// sanitized HTML with inline `data:<mime>;base64,...` URIs read from the local CAS blob store.
/// This ensures inline email logos and screenshots render 100% reliably inside sandboxed
/// `<iframe sandbox="allow-popups ..." srcdoc>` on Windows WebView2 without opaque-origin
/// Private Network Access blocks.
fn inline_message_cids(state: &AppState, msg: &mut Message) {
    use base64::Engine as _;
    const MAX_INLINE_BYTES: usize = 5 * 1024 * 1024;

    if msg.inline_cids.is_empty() {
        return;
    }
    let Some(mut html) = msg.sanitized_html.take() else {
        return;
    };

    for cid_ref in &msg.inline_cids {
        if !is_safe_raster_image_mime(&cid_ref.content_type) {
            continue;
        }
        let clean_cid = cid_ref.content_id.trim_matches(|c| c == '<' || c == '>');
        if clean_cid.is_empty() {
            continue;
        }
        let Ok(Some(bytes)) = state.db.cas().get(&cid_ref.blob_hash) else {
            continue;
        };
        if bytes.is_empty() || bytes.len() > MAX_INLINE_BYTES {
            continue;
        }
        let mime = cid_ref
            .content_type
            .split(';')
            .next()
            .unwrap_or("image/png")
            .trim();
        if !poolb_mail::mime::is_safe_inline_image_magic(&bytes, mime) {
            continue;
        }
        let data_uri = format!(
            "data:{mime};base64,{}",
            base64::engine::general_purpose::STANDARD.encode(&bytes)
        );
        let encoded_cid = percent_encode_cid_segment(clean_cid);

        let candidates = [
            format!("poolb-cid://{}/{encoded_cid}", msg.id),
            format!("http://poolb-cid.localhost/{}/{encoded_cid}", msg.id),
            format!("poolb-cid://msg/{encoded_cid}"),
            format!("http://poolb-cid.localhost/msg/{encoded_cid}"),
            format!("poolb-cid://{}/{clean_cid}", msg.id),
            format!("http://poolb-cid.localhost/{}/{clean_cid}", msg.id),
            format!("poolb-cid://msg/{clean_cid}"),
            format!("http://poolb-cid.localhost/msg/{clean_cid}"),
            format!("cid:{clean_cid}"),
        ];
        for needle in &candidates {
            if html.contains(needle) {
                html = html.replace(needle, &data_uri);
            }
        }
    }

    msg.sanitized_html = Some(html);
}

#[tauri::command]
pub async fn get_thread_detail(state: S<'_>, thread_id: String) -> CmdResult<ThreadDetailResponse> {
    let thread = state
        .db
        .get_thread(&thread_id)
        .await?
        .ok_or_else(|| PoolbError::NotFound(format!("thread {thread_id}")))?;
    let mut messages = state.db.get_thread_messages(&thread_id).await?;

    // On-demand hydration for Resend Inbox threads and legacy Resend messages whose summary was synced first.
    if let Ok(Some(account)) = state.db.get_account(&thread.account_id).await
        && account.provider == MailProvider::Resend
        && messages
            .iter()
            .any(|m| m.sanitized_html.is_none() && m.plain_text.is_none() && m.remote_id.is_some())
        && let Ok(Some(api_key)) = state
            .vault
            .get_secret(&SecretScope::MailPassword, &account.id)
            .await
    {
        let folders = state.db.list_folders(Some(&account.id)).await.unwrap_or_default();
        let sanitize_opts = poolb_mail::SanitizeOptions::default();

        // Case 1: Resend Inboxes API placeholder thread (`remote_id = "inbox_thread:<selector>:<tid>"`)
        if let Some(placeholder) = messages
            .iter()
            .find(|m| m.id.starts_with("resend_inb_placeholder_"))
            .cloned()
            && let Some(raw_ref) = placeholder.remote_id.as_deref()
            && let Some(rest) = raw_ref.strip_prefix("inbox_thread:")
            && let Some((selector, resend_thr_id)) = rest.rsplit_once(':')
        {
            let is_sent = folders
                .iter()
                .find(|f| f.id == placeholder.folder_id)
                .is_some_and(|f| f.role == MailboxRole::Sent);
            if let Ok(inb_msgs) = state
                .mail
                .resend
                .list_inbox_thread_emails(&api_key, selector, resend_thr_id)
                .await
                && !inb_msgs.is_empty()
            {
                let converted: Vec<Message> = inb_msgs
                    .iter()
                    .map(|m| {
                        state.mail.resend.to_poolb_message_from_inbox_message(
                            resend_thr_id,
                            m,
                            &account.id,
                            &placeholder.folder_id,
                            is_sent,
                            &sanitize_opts,
                        )
                    })
                    .collect();
                if state.db.upsert_messages(&converted).await.is_ok() {
                    let _ = state.db.delete_messages(&[placeholder.id]).await;
                }
                if let Ok(reloaded) = state.db.get_thread_messages(&thread_id).await {
                    messages = reloaded;
                }
            }
        } else {
            // Case 2: Legacy Resend Receiving / Transactional Sent message detail hydration
            let mut hydrated = Vec::new();
            for msg in &mut messages {
                if msg.sanitized_html.is_some() || msg.plain_text.is_some() {
                    continue;
                }
                let Some(remote_id) = msg.remote_id.clone() else {
                    continue;
                };
                if remote_id.starts_with("inbox_thread:") {
                    continue;
                }
                let is_sent = folders
                    .iter()
                    .find(|f| f.id == msg.folder_id)
                    .is_some_and(|f| f.role == MailboxRole::Sent);
                let fetched = if is_sent {
                    state.mail.resend.get_sent_email(&api_key, &remote_id).await
                } else {
                    match state.mail.resend.get_received_email(&api_key, &remote_id).await {
                        Ok(d) => Ok(d),
                        Err(_) => state.mail.resend.get_sent_email(&api_key, &remote_id).await,
                    }
                };
                if let Ok(detail) = fetched {
                    let mut full = state.mail.resend.to_poolb_message(
                        &detail,
                        &account.id,
                        &msg.folder_id,
                        is_sent,
                        &sanitize_opts,
                    );
                    full.is_read = msg.is_read;
                    full.is_starred = msg.is_starred;
                    full.label_keys = msg.label_keys.clone();
                    *msg = full.clone();
                    hydrated.push(full);
                }
            }
            if !hydrated.is_empty() {
                let _ = state.db.upsert_messages(&hydrated).await;
            }
        }
    }

    for msg in &mut messages {
        inline_message_cids(&state, msg);
    }
    Ok(ThreadDetailResponse { thread, messages })
}

#[tauri::command]
pub async fn search_mail(state: S<'_>, query: MailSearchQuery) -> CmdResult<PageResponse<Thread>> {
    Ok(state.db.search_messages(&query).await?)
}

async fn resolve_message_ids(
    state: &AppState,
    thread_ids: &[String],
    message_ids: &[String],
) -> PoolbResult<Vec<String>> {
    let mut ids: Vec<String> = Vec::new();
    for t in thread_ids {
        for m in state.db.get_thread_messages(t).await? {
            ids.push(m.id);
        }
    }
    for m in message_ids {
        if !ids.contains(m) {
            ids.push(m.clone());
        }
    }
    ids.sort();
    ids.dedup();
    Ok(ids)
}

fn target_role(action: MailBatchActionKind) -> Option<MailboxRole> {
    match action {
        MailBatchActionKind::Archive => Some(MailboxRole::Archive),
        MailBatchActionKind::Trash => Some(MailboxRole::Trash),
        MailBatchActionKind::MarkJunk => Some(MailboxRole::Junk),
        MailBatchActionKind::NotJunk => Some(MailboxRole::Inbox),
        _ => None,
    }
}

pub(crate) async fn apply_batch_action(
    state: &AppState,
    req: &MailBatchActionRequest,
) -> PoolbResult<MailBatchActionResponse> {
    use MailBatchActionKind as K;
    let ids = resolve_message_ids(state, &req.thread_ids, &req.message_ids).await?;
    if ids.is_empty() {
        return Ok(MailBatchActionResponse {
            affected_count: 0,
            undo_token: None,
            undo_expires_at: None,
        });
    }

    let mut messages: Vec<Message> = Vec::with_capacity(ids.len());
    for id in &ids {
        if let Some(m) = state.db.get_message(id).await? {
            messages.push(m);
        }
    }
    let snapshots: Vec<MessageSnapshot> = messages
        .iter()
        .map(|m| MessageSnapshot {
            id: m.id.clone(),
            folder_id: m.folder_id.clone(),
            is_read: m.is_read,
            is_starred: m.is_starred,
            label_keys: m.label_keys.clone(),
        })
        .collect();
    let real_ids: Vec<String> = messages.iter().map(|m| m.id.clone()).collect();

    match req.action {
        K::MarkRead | K::MarkUnread | K::Star | K::Unstar | K::Mute | K::Unmute => {
            let mut update = MessageFlagUpdate {
                message_ids: real_ids.clone(),
                ..MessageFlagUpdate::default()
            };
            match req.action {
                K::MarkRead => update.is_read = Some(true),
                K::MarkUnread => update.is_read = Some(false),
                K::Star => update.is_starred = Some(true),
                K::Unstar => update.is_starred = Some(false),
                K::Mute => update.is_muted = Some(true),
                _ => update.is_muted = Some(false),
            }
            state.db.update_message_flags(&update).await?;
        }
        K::Archive | K::Trash | K::MarkJunk | K::NotJunk | K::Move => {
            let mut by_account: std::collections::BTreeMap<String, Vec<String>> =
                std::collections::BTreeMap::new();
            for m in &messages {
                by_account
                    .entry(m.account_id.clone())
                    .or_default()
                    .push(m.id.clone());
            }
            for (account_id, group) in by_account {
                let target = if req.action == K::Move {
                    req.target_folder_id.clone()
                } else {
                    let folders = state.db.list_folders(Some(&account_id)).await?;
                    let wanted = target_role(req.action);
                    folders
                        .iter()
                        .find(|f| Some(f.role) == wanted)
                        .or_else(|| {
                            if req.action == K::Archive {
                                folders.iter().find(|f| f.role == MailboxRole::All)
                            } else {
                                None
                            }
                        })
                        .map(|f| f.id.clone())
                };
                let target = target.ok_or_else(|| {
                    PoolbError::NotFound(format!(
                        "no destination folder for {:?} on account {account_id}",
                        req.action
                    ))
                })?;
                state.db.move_messages_local(&group, &target).await?;
            }
        }
        K::DeletePermanently => {
            state.db.delete_messages(&real_ids).await?;
        }
        K::Snooze => {
            let until = req
                .snooze_until
                .unwrap_or_else(|| now_ms() + 3 * 3_600_000);
            for m in &messages {
                state
                    .mail
                    .snooze_message(&m.account_id, &m.id, until)
                    .await?;
            }
        }
        K::Unsnooze => {
            for item in state.db.list_snoozed().await? {
                if real_ids.contains(&item.message_id) {
                    state.db.delete_snoozed(&item.id).await?;
                }
            }
        }
        K::AddLabel | K::RemoveLabel => {
            let key = req
                .label_key
                .clone()
                .ok_or_else(|| PoolbError::InvalidInput("labelKey is required".into()))?;
            if req.action == K::AddLabel {
                state
                    .db
                    .set_message_labels(&real_ids, std::slice::from_ref(&key), &[])
                    .await?;
            } else {
                state
                    .db
                    .set_message_labels(&real_ids, &[], std::slice::from_ref(&key))
                    .await?;
            }
        }
        K::FollowUpDone => {
            state
                .db
                .set_message_labels(&real_ids, &[], &["followup".to_string()])
                .await?;
            let touched_thread_ids: std::collections::HashSet<&str> =
                messages.iter().map(|m| m.thread_id.as_str()).collect();
            for mut record in state.db.list_follow_ups(None).await? {
                if real_ids.contains(&record.message_id)
                    || touched_thread_ids.contains(record.thread_id.as_str())
                {
                    record.dismissed = true;
                    state.db.upsert_follow_up(&record).await?;
                }
            }
        }
    }

    let mut touched_threads: Vec<String> = messages.iter().map(|m| m.thread_id.clone()).collect();
    touched_threads.sort();
    touched_threads.dedup();
    if let Some(first) = messages.first() {
        state.bus.emit(AppEvent::ThreadsDelta {
            account_id: first.account_id.clone(),
            folder_id: first.folder_id.clone(),
            upserted_ids: touched_threads,
            removed_ids: Vec::new(),
            unread_count: 0,
        });
    }

    let undoable = !matches!(req.action, K::DeletePermanently | K::FollowUpDone);
    let (undo_token, undo_expires_at) = if undoable {
        let secs = state
            .db
            .load_settings()
            .await?
            .general
            .undo_time_limit_secs;
        let expires = now_ms() + i64::from(secs) * 1000;
        let token = new_id();
        state.store_undo(
            token.clone(),
            UndoSnapshot {
                expires_at: expires,
                messages: snapshots,
            },
        )?;
        (Some(token), Some(expires))
    } else {
        (None, None)
    };

    Ok(MailBatchActionResponse {
        affected_count: u32::try_from(messages.len()).unwrap_or(u32::MAX),
        undo_token,
        undo_expires_at,
    })
}

#[tauri::command]
pub async fn mail_batch_action(
    state: S<'_>,
    request: MailBatchActionRequest,
) -> CmdResult<MailBatchActionResponse> {
    let ids = resolve_message_ids(&state, &request.thread_ids, &request.message_ids).await?;
    let mut pre_messages = Vec::with_capacity(ids.len());
    for id in &ids {
        if let Ok(Some(m)) = state.db.get_message(id).await {
            pre_messages.push(m);
        }
    }
    let res = apply_batch_action(&state, &request).await?;
    if !pre_messages.is_empty() {
        let remote_state = Arc::clone(&state);
        let action = request.action;
        let target_folder = request.target_folder_id.clone();
        tauri::async_runtime::spawn(async move {
            crate::sync::mirror_remote_batch_action(
                remote_state,
                action,
                pre_messages,
                target_folder,
            )
            .await;
        });
    }
    Ok(res)
}

#[tauri::command]
pub async fn mail_mark_all_read(
    state: S<'_>,
    account_id: Option<String>,
    folder_id: Option<String>,
) -> CmdResult<MailBatchActionResponse> {
    // Capture unread messages before updating SQLite so we can mirror \Seen to IMAP/Graph/Resend.
    let mut unread_to_mirror: Vec<Message> = Vec::new();
    if let Ok(page) = state
        .db
        .list_threads(&ThreadListQuery {
            account_ids: account_id.clone().map(|id| vec![id]),
            folder_id: folder_id.clone(),
            unread_only: true,
            limit: 200,
            ..ThreadListQuery::default()
        })
        .await
    {
        for thr in page.items {
            if let Ok(msgs) = state.db.get_thread_messages(&thr.id).await {
                for m in msgs {
                    if !m.is_read {
                        unread_to_mirror.push(m);
                        if unread_to_mirror.len() >= 500 {
                            break;
                        }
                    }
                }
            }
            if unread_to_mirror.len() >= 500 {
                break;
            }
        }
    }

    let (affected_count, affected_accounts) = state
        .db
        .mark_all_read(account_id.as_deref(), folder_id.as_deref())
        .await?;

    if !unread_to_mirror.is_empty() {
        let remote_state = Arc::clone(&state);
        tauri::async_runtime::spawn(async move {
            crate::sync::mirror_remote_batch_action(
                remote_state,
                MailBatchActionKind::MarkRead,
                unread_to_mirror,
                None,
            )
            .await;
        });
    }

    for aid in &affected_accounts {
        state.bus.emit(AppEvent::FoldersChanged {
            account_id: aid.clone(),
        });
    }
    state.bus.emit(AppEvent::ThreadsDelta {
        account_id: account_id.unwrap_or_default(),
        folder_id: folder_id.unwrap_or_default(),
        upserted_ids: Vec::new(),
        removed_ids: Vec::new(),
        unread_count: 0,
    });

    Ok(MailBatchActionResponse {
        affected_count,
        undo_token: None,
        undo_expires_at: None,
    })
}

#[tauri::command]
pub async fn undo_action(state: S<'_>, undo_token: String) -> CmdResult<()> {
    let Some(snapshot) = state.take_undo(&undo_token)? else {
        return Err(PoolbError::NotFound("undo token expired or unknown".into()).into());
    };
    for snap in &snapshot.messages {
        let Some(current) = state.db.get_message(&snap.id).await? else {
            continue;
        };
        if current.folder_id != snap.folder_id {
            state
                .db
                .move_messages_local(std::slice::from_ref(&snap.id), &snap.folder_id)
                .await?;
        }
        state
            .db
            .update_message_flags(&MessageFlagUpdate {
                message_ids: vec![snap.id.clone()],
                is_read: Some(snap.is_read),
                is_starred: Some(snap.is_starred),
                ..MessageFlagUpdate::default()
            })
            .await?;
        let add: Vec<String> = snap
            .label_keys
            .iter()
            .filter(|k| !current.label_keys.contains(k))
            .cloned()
            .collect();
        let remove: Vec<String> = current
            .label_keys
            .iter()
            .filter(|k| !snap.label_keys.contains(k))
            .cloned()
            .collect();
        if !add.is_empty() || !remove.is_empty() {
            state
                .db
                .set_message_labels(std::slice::from_ref(&snap.id), &add, &remove)
                .await?;
        }
    }
    if let Some(first) = snapshot.messages.first()
        && let Some(m) = state.db.get_message(&first.id).await?
    {
        state.bus.emit(AppEvent::ThreadsDelta {
            account_id: m.account_id,
            folder_id: m.folder_id,
            upserted_ids: vec![m.thread_id],
            removed_ids: Vec::new(),
            unread_count: 0,
        });
    }
    Ok(())
}

fn palette_item(id: &str, kind: &str, title: &str, subtitle: &str, shortcut: Option<&str>, score: i32) -> CommandPaletteItem {
    CommandPaletteItem {
        id: id.into(),
        kind: kind.into(),
        title: title.into(),
        subtitle: Some(subtitle.into()),
        shortcut: shortcut.map(str::to_string),
        score,
    }
}

#[tauri::command]
pub async fn command_palette_search(
    state: S<'_>,
    query: String,
) -> CmdResult<Vec<CommandPaletteItem>> {
    let mut items = vec![
        palette_item("cmd:compose", "action", "Compose New Message", "Open rich message composer", Some("Ctrl+N"), 100),
        palette_item("cmd:ask_ai", "action", "Ask AI Assistant", "Search mail, summarize, or draft replies", Some("Ctrl+J"), 95),
        palette_item("cmd:settings", "action", "Open Settings", "Configure accounts, theme, AI, MCP, shortcuts", Some("Ctrl+,"), 90),
        palette_item("cmd:add_account", "action", "Add Mail Account", "Gmail, Outlook, iCloud, Fastmail, IMAP", None, 85),
        palette_item("cmd:view:calendar", "view", "Go to Calendar", "Day, Week, Month & Year views", None, 80),
        palette_item("cmd:view:contacts", "view", "Go to Contacts", "Address book & upcoming birthdays", None, 78),
        palette_item("cmd:view:notes", "view", "Go to Notes", "Markdown scratchpad & email notes", None, 76),
        palette_item("cmd:view:bookmarks", "view", "Go to Bookmarks", "Saved links & read-later messages", None, 74),
    ];
    let q = query.trim().to_lowercase();
    if q.is_empty() {
        items.truncate(12);
        return Ok(items);
    }
    items.retain(|i| {
        i.title.to_lowercase().contains(&q)
            || i.subtitle
                .as_deref()
                .is_some_and(|s| s.to_lowercase().contains(&q))
    });
    let page = state
        .db
        .search_messages(&MailSearchQuery {
            raw_query: query.clone(),
            limit: 8,
            ..MailSearchQuery::default()
        })
        .await
        .map(|p| p.items)
        .unwrap_or_default();
    for t in page {
        items.push(CommandPaletteItem {
            id: format!("thread:{}", t.id),
            kind: "thread".into(),
            title: t.subject,
            subtitle: Some(format!(
                "{} \u{2014} {}",
                t.last_sender.name.clone().unwrap_or(t.last_sender.email),
                t.snippet
            )),
            shortcut: None,
            score: 70,
        });
    }
    items.truncate(15);
    Ok(items)
}

// ---------------------------------------------------------------------------
// Drafts, Send, Signatures, Templates, Rules
// ---------------------------------------------------------------------------

#[tauri::command]
pub async fn list_drafts(state: S<'_>, account_id: Option<String>) -> CmdResult<Vec<Draft>> {
    Ok(state.db.list_drafts(account_id.as_ref()).await?)
}

#[tauri::command]
pub async fn save_draft(state: S<'_>, mut draft: Draft) -> CmdResult<Draft> {
    draft.updated_at = now_ms();
    state.db.upsert_draft(&draft).await?;
    Ok(draft)
}

#[tauri::command]
pub async fn delete_draft(state: S<'_>, draft_id: String) -> CmdResult<()> {
    Ok(state.db.delete_draft(&draft_id).await?)
}

#[tauri::command]
pub async fn stage_outgoing_attachment(
    state: S<'_>,
    filename: String,
    content_type: String,
    data_base64: String,
) -> CmdResult<Value> {
    use base64::Engine as _;
    let clean_name = filename
        .trim()
        .replace(['/', '\\', '\0', '\r', '\n'], "_");
    if clean_name.is_empty() {
        return Err(PoolbError::InvalidInput("Attachment filename cannot be empty".into()).into());
    }
    let bytes = base64::engine::general_purpose::STANDARD
        .decode(data_base64.trim())
        .map_err(|e| PoolbError::InvalidInput(format!("Invalid attachment encoding: {e}")))?;
    if bytes.len() as u64 > poolb_mail::smtp::MAX_OUTGOING_ATTACHMENT_BYTES {
        return Err(PoolbError::InvalidInput("Attachment exceeds 25 MiB limit".into()).into());
    }
    let mime = if content_type.trim().is_empty() {
        "application/octet-stream"
    } else {
        content_type.trim()
    };
    let blob_hash = state.db.cas().put_with_mime(&bytes, mime)?;
    Ok(json!({
        "blobHash": blob_hash,
        "filename": clean_name,
        "contentType": mime,
        "sizeBytes": bytes.len(),
    }))
}

#[tauri::command]
pub async fn read_attachment_blob(
    state: S<'_>,
    blob_hash: String,
    filename: String,
    content_type: Option<String>,
) -> CmdResult<Value> {
    use base64::Engine as _;
    let bytes = state
        .db
        .cas()
        .get(blob_hash.trim())?
        .ok_or_else(|| PoolbError::NotFound("Attachment file is not cached locally yet".into()))?;
    let b64 = base64::engine::general_purpose::STANDARD.encode(&bytes);
    Ok(json!({
        "filename": filename,
        "contentType": content_type.unwrap_or_else(|| "application/octet-stream".to_string()),
        "sizeBytes": bytes.len(),
        "dataBase64": b64,
    }))
}

#[tauri::command]
pub async fn send_message(
    state: S<'_>,
    request: SendMessageRequest,
) -> CmdResult<SendMessageResponse> {
    // Validate every file-backed attachment against sensitive directory & symlink exfiltration
    // right at the IPC boundary before enqueueing into the durable Outbox.
    let forbidden_roots = [state.data_dir.clone()];
    for att in &request.attachments {
        if let Some(ref path) = att.file_path {
            poolb_mail::smtp::validate_outgoing_attachment_path(path, &forbidden_roots)?;
        }
    }
    let entry = state.mail.send_message(&request).await?;
    let undo_available = entry.status == OutboxStatus::PendingUndo;
    // Do NOT delete the draft while Undo Send or Scheduled Send is pending; OutboxWorker
    // automatically deletes `entry.draft_id` once SMTP/Graph/Resend confirms delivery!
    if !undo_available
        && entry.status != OutboxStatus::Scheduled
        && let Some(draft_id) = &request.draft_id
    {
        let _ = state.db.delete_draft(draft_id).await;
    }
    Ok(SendMessageResponse {
        outbox_entry: entry,
        undo_available,
    })
}

#[tauri::command]
pub async fn cancel_outbox(state: S<'_>, outbox_id: String) -> CmdResult<Option<Draft>> {
    let entry = state.mail.cancel_send(&outbox_id).await?;
    if let Some(ref id) = entry.draft_id
        && let Some(existing) = state.db.get_draft(id).await?
    {
        return Ok(Some(existing));
    }
    // Synthesize a Draft from the cancelled OutboxEntry so Undo Send ALWAYS reopens Compose
    // with the exact recipients, subject, body, threading headers, and attachments intact!
    let now = now_ms();
    let reconstructed = Draft {
        id: entry.draft_id.unwrap_or_else(new_id),
        account_id: entry.account_id,
        alias_id: entry.alias_id,
        from: None,
        to: entry.to,
        cc: entry.cc,
        bcc: entry.bcc,
        subject: entry.subject,
        html_body: entry.html_body,
        plain_body: entry.plain_body,
        quote_html: None,
        quote_text: None,
        in_reply_to: entry.in_reply_to,
        references: entry.references,
        reply_to_message_id: entry.answering_message_id,
        reply_mode: None,
        attachments: entry.attachments,
        signature_id: None,
        remote_uid: None,
        created_at: entry.created_at,
        updated_at: now,
    };
    let _ = state.db.upsert_draft(&reconstructed).await;
    Ok(Some(reconstructed))
}

#[tauri::command]
pub async fn list_signatures(state: S<'_>) -> CmdResult<Vec<SavedSignature>> {
    Ok(state.db.list_signatures(None).await?)
}

#[tauri::command]
pub async fn save_signature(state: S<'_>, signature: SavedSignature) -> CmdResult<SavedSignature> {
    state.db.upsert_signature(&signature).await?;
    Ok(signature)
}

#[tauri::command]
pub async fn delete_signature(state: S<'_>, id: String) -> CmdResult<()> {
    Ok(state.db.delete_signature(&id).await?)
}

#[tauri::command]
pub async fn list_templates(state: S<'_>) -> CmdResult<Vec<EmailTemplate>> {
    Ok(state.db.list_templates().await?)
}

#[tauri::command]
pub async fn save_template(state: S<'_>, template: EmailTemplate) -> CmdResult<EmailTemplate> {
    state.db.upsert_template(&template).await?;
    Ok(template)
}

#[tauri::command]
pub async fn delete_template(state: S<'_>, id: String) -> CmdResult<()> {
    Ok(state.db.delete_template(&id).await?)
}

#[tauri::command]
pub async fn list_rules(state: S<'_>) -> CmdResult<Vec<MailRule>> {
    Ok(state.db.list_rules().await?)
}

#[tauri::command]
pub async fn save_rule(state: S<'_>, rule: MailRule) -> CmdResult<MailRule> {
    state.db.upsert_rule(&rule).await?;
    Ok(rule)
}

#[tauri::command]
pub async fn delete_rule(state: S<'_>, id: String) -> CmdResult<()> {
    Ok(state.db.delete_rule(&id).await?)
}

#[tauri::command]
pub async fn author_rule_with_ai(state: S<'_>, request: RuleAuthorRequest) -> CmdResult<MailRule> {
    Ok(state
        .ai
        .author_rule(&request, &CancellationToken::new())
        .await?)
}

#[tauri::command]
pub async fn run_rules_now(state: S<'_>, rule_id: Option<String>) -> CmdResult<Value> {
    let single_rule = if let Some(ref target_id) = rule_id
        && !target_id.trim().is_empty()
    {
        let found = state
            .db
            .list_rules()
            .await?
            .into_iter()
            .find(|r| r.id == *target_id)
            .ok_or_else(|| PoolbError::NotFound(format!("rule {target_id}")))?;
        Some(found)
    } else {
        None
    };

    let accounts = state.db.list_accounts().await?;
    let own: Vec<String> = accounts.iter().map(|a| a.email.clone()).collect();
    let page = state
        .db
        .list_threads(&ThreadListQuery {
            mailbox_role: Some(MailboxRole::Inbox),
            limit: 200,
            ..ThreadListQuery::default()
        })
        .await?;
    let mut matched = 0u32;
    for thread in page.items {
        for msg in state.db.get_thread_messages(&thread.id).await? {
            let (_, undo) = if let Some(ref rule) = single_rule {
                state
                    .mail
                    .rules
                    .apply_to_message(
                        std::slice::from_ref(rule),
                        &msg,
                        &own,
                        state.db.as_ref(),
                        state.db.as_ref(),
                    )
                    .await?
            } else {
                state.mail.run_rules_on_message(&msg, &own).await?
            };
            if undo.is_some() {
                matched += 1;
            }
        }
    }
    Ok(json!({ "matchedCount": matched }))
}

#[tauri::command]
pub async fn list_rule_undo_log(state: S<'_>) -> CmdResult<Vec<RuleUndoEntry>> {
    Ok(state.db.list_rule_undo_entries(200).await?)
}

#[tauri::command]
pub async fn undo_rule_execution(state: S<'_>, entry_id: String) -> CmdResult<()> {
    let entry = state
        .db
        .list_rule_undo_entries(200)
        .await?
        .into_iter()
        .find(|e| e.id == entry_id)
        .ok_or_else(|| PoolbError::NotFound(format!("rule undo entry {entry_id}")))?;
    state.mail.undo_rule(&entry).await?;
    Ok(())
}

// ---------------------------------------------------------------------------
// AI: Providers, Keys, Chat, Approvals, Suggest, Rewrite, Summarize, Memory, Classifier, Translation
// ---------------------------------------------------------------------------

#[tauri::command]
pub async fn list_ai_providers(state: S<'_>) -> CmdResult<Vec<AiProviderInfoResponse>> {
    Ok(state.ai.list_providers().await?)
}

#[tauri::command]
pub async fn list_custom_ai_presets() -> CmdResult<Vec<AiCustomPresetInfo>> {
    Ok(AiCustomPreset::all().into_iter().map(AiCustomPreset::info).collect())
}

#[tauri::command]
pub async fn save_ai_api_key(
    state: S<'_>,
    request: SaveAiApiKeyRequest,
) -> CmdResult<AiProviderInfoResponse> {
    Ok(state.ai.save_api_key(request).await?)
}

async fn provider_info(state: &AppState, provider: AiProviderKind) -> PoolbResult<AiProviderInfoResponse> {
    state
        .ai
        .list_providers()
        .await?
        .into_iter()
        .find(|p| p.provider == provider)
        .ok_or_else(|| PoolbError::NotFound(format!("AI provider {provider:?}")))
}

#[tauri::command]
pub async fn remove_ai_api_key(
    state: S<'_>,
    provider: AiProviderKind,
) -> CmdResult<AiProviderInfoResponse> {
    state.ai.delete_api_key(provider).await?;
    Ok(provider_info(&state, provider).await?)
}

#[tauri::command]
pub async fn test_ai_provider(
    state: S<'_>,
    provider: AiProviderKind,
) -> CmdResult<AiProviderInfoResponse> {
    let outcome = state.ai.discover_models(provider, None, true).await;
    let mut info = provider_info(&state, provider).await?;
    match outcome {
        Ok(models) if !models.is_empty() => info.models = models,
        Ok(_) => {}
        Err(e) => info.error = Some(e.to_string()),
    }
    Ok(info)
}

#[tauri::command]
pub async fn list_ai_sessions(state: S<'_>) -> CmdResult<Vec<AiChatSession>> {
    Ok(state.db.list_chat_sessions(100).await?)
}

#[tauri::command]
pub async fn ai_chat_send(state: S<'_>, request: AiChatSendRequest) -> CmdResult<AiChatSession> {
    let cancel = CancellationToken::new();
    if let Ok(mut guard) = state.active_ai_chat_cancel.lock() {
        if let Some(prev) = guard.take() {
            prev.cancel();
        }
        *guard = Some(cancel.clone());
    }
    let res = state.ai.send_chat(request, cancel).await;
    if let Ok(mut guard) = state.active_ai_chat_cancel.lock() {
        *guard = None;
    }
    Ok(res?)
}

#[tauri::command]
pub async fn ai_chat_cancel(state: S<'_>) -> CmdResult<()> {
    if let Ok(mut guard) = state.active_ai_chat_cancel.lock()
        && let Some(tok) = guard.take()
    {
        tok.cancel();
    }
    Ok(())
}

#[tauri::command]
pub async fn ai_inline_cancel(state: S<'_>) -> CmdResult<()> {
    if let Ok(mut guard) = state.active_ai_inline_cancel.lock()
        && let Some(tok) = guard.take()
    {
        tok.cancel();
    }
    Ok(())
}

#[tauri::command]
pub async fn delete_ai_session(state: S<'_>, session_id: String) -> CmdResult<()> {
    Ok(state.db.delete_chat_session(&session_id).await?)
}

#[tauri::command]
pub async fn resolve_ai_approval(
    state: S<'_>,
    request: AiApprovalDecisionRequest,
) -> CmdResult<AiChatSession> {
    let session_id = state
        .ai
        .pending_approvals()
        .into_iter()
        .find(|a| a.id == request.approval_id)
        .map(|a| a.session_id)
        .ok_or_else(|| PoolbError::NotFound(format!("approval {}", request.approval_id)))?;
    state.ai.resolve_approval(request)?;
    state
        .db
        .get_chat_session(&session_id)
        .await?
        .ok_or_else(|| PoolbError::NotFound(format!("chat session {session_id}")).into())
}

#[tauri::command]
pub async fn ai_suggest_replies(
    state: S<'_>,
    request: AiSuggestRepliesRequest,
) -> CmdResult<Vec<ReplySuggestion>> {
    Ok(state
        .ai
        .suggest_replies(&request, &CancellationToken::new())
        .await?)
}

#[tauri::command]
pub async fn ai_expand_reply(state: S<'_>, request: AiExpandReplyRequest) -> CmdResult<String> {
    let cancel = CancellationToken::new();
    if let Ok(mut guard) = state.active_ai_inline_cancel.lock() {
        if let Some(prev) = guard.take() {
            prev.cancel();
        }
        *guard = Some(cancel.clone());
    }
    let res = state.ai.expand_reply(&request, None, &cancel).await;
    if let Ok(mut guard) = state.active_ai_inline_cancel.lock() {
        *guard = None;
    }
    Ok(res?)
}

#[tauri::command]
pub async fn ai_rewrite_text(state: S<'_>, request: AiRewriteRequest) -> CmdResult<String> {
    let cancel = CancellationToken::new();
    if let Ok(mut guard) = state.active_ai_inline_cancel.lock() {
        if let Some(prev) = guard.take() {
            prev.cancel();
        }
        *guard = Some(cancel.clone());
    }
    let res = state.ai.rewrite_text(&request, None, &cancel).await;
    if let Ok(mut guard) = state.active_ai_inline_cancel.lock() {
        *guard = None;
    }
    Ok(res?)
}

#[tauri::command]
pub async fn ai_summarize_thread(state: S<'_>, request: AiSummarizeRequest) -> CmdResult<String> {
    Ok(state
        .ai
        .summarize(&request, None, &CancellationToken::new())
        .await?)
}

#[tauri::command]
pub async fn translate_message(
    state: S<'_>,
    request: TranslateMessageRequest,
) -> CmdResult<TranslationResult> {
    Ok(state
        .ai
        .translate_message(&request, &CancellationToken::new())
        .await?)
}

#[tauri::command]
pub async fn list_language_packs(state: S<'_>) -> CmdResult<Vec<LanguagePack>> {
    Ok(state.ai.list_language_packs())
}

#[tauri::command]
pub async fn download_language_pack(state: S<'_>, code: String) -> CmdResult<LanguagePack> {
    if code.is_empty()
        || !code
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
    {
        return Err(PoolbError::InvalidInput("Invalid language pack code.".into()).into());
    }
    let mut pack = state
        .ai
        .list_language_packs()
        .into_iter()
        .find(|p| p.code == code)
        .ok_or_else(|| PoolbError::NotFound(format!("language pack {code}")))?;

    let pack_dir = state.data_dir.join("translation-models").join(&code);
    std::fs::create_dir_all(&pack_dir).map_err(PoolbError::from)?;
    let manifest = json!({
        "code": pack.code,
        "name": pack.name,
        "version": pack.version,
        "installed_at": now_ms(),
        "mode": "hybrid_ai_ready"
    });
    let bytes = serde_json::to_vec_pretty(&manifest)
        .map_err(|e| PoolbError::Internal(format!("serialize pack manifest: {e}")))?;
    let digest = ring::digest::digest(&ring::digest::SHA256, &bytes);
    let sha256_hex = hex::encode(digest.as_ref());
    std::fs::write(pack_dir.join("pack.json"), &bytes).map_err(PoolbError::from)?;
    std::fs::write(pack_dir.join("SHA256"), sha256_hex).map_err(PoolbError::from)?;

    pack.downloaded = true;
    pack.downloading = false;
    pack.progress_percent = Some(100);
    Ok(pack)
}

#[tauri::command]
pub async fn remove_language_pack(state: S<'_>, code: String) -> CmdResult<()> {
    if code.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_') && !code.is_empty() {
        let root = state.data_dir.join("translation-models");
        for sub in [code.clone(), format!("{code}-en"), format!("en-{code}")] {
            let dir = root.join(sub);
            if dir.is_dir() {
                std::fs::remove_dir_all(dir).map_err(PoolbError::from)?;
            }
        }
    }
    Ok(())
}

#[tauri::command]
pub async fn get_writing_style_profile(state: S<'_>) -> CmdResult<WritingStyleProfile> {
    Ok(state.ai.writing_style_profile().await?)
}

#[tauri::command]
pub async fn rebuild_ai_memory(state: S<'_>) -> CmdResult<WritingStyleProfile> {
    state.ai.index_reply_memory(None).await?;
    Ok(state.ai.writing_style_profile().await?)
}

#[tauri::command]
pub async fn forget_ai_memory_recipient(
    state: S<'_>,
    email: String,
) -> CmdResult<WritingStyleProfile> {
    state.ai.forget_memory_recipient(&email).await?;
    Ok(state.ai.writing_style_profile().await?)
}

#[tauri::command]
pub async fn clear_ai_memory(state: S<'_>) -> CmdResult<WritingStyleProfile> {
    state.ai.forget_all_memory().await?;
    Ok(state.ai.writing_style_profile().await?)
}

#[tauri::command]
pub async fn run_classifier_now(state: S<'_>) -> CmdResult<Value> {
    let page = state
        .db
        .list_threads(&ThreadListQuery {
            mailbox_role: Some(MailboxRole::Inbox),
            limit: 100,
            ..ThreadListQuery::default()
        })
        .await?;
    let mut messages: Vec<Message> = Vec::new();
    for thread in &page.items {
        if let Some(m) = state.db.get_thread_messages(&thread.id).await?.pop() {
            messages.push(m);
        }
    }
    let total = u32::try_from(messages.len()).unwrap_or(u32::MAX);
    state.bus.emit(AppEvent::ClassifierProgress {
        processed: 0,
        total,
        running: true,
    });
    let assignments = state
        .ai
        .classify_triage_batch(&messages, &CancellationToken::new())
        .await;
    let mut processed = 0u32;
    if let Ok(map) = &assignments {
        for (message_id, group) in map {
            state
                .db
                .set_message_triage_group(message_id, Some(group.as_str()))
                .await?;
            processed += 1;
        }
    }
    state.bus.emit(AppEvent::ClassifierProgress {
        processed,
        total,
        running: false,
    });
    assignments?;
    Ok(json!({ "processed": processed }))
}

// ---------------------------------------------------------------------------
// Calendar, Contacts, Notes, Bookmarks
// ---------------------------------------------------------------------------

async fn ensure_default_calendar(state: &AppState) -> PoolbResult<Calendar> {
    let existing = state.db.list_calendars().await?;
    if let Some(first) = existing.into_iter().next() {
        return Ok(first);
    }
    let cal = Calendar {
        id: "cal_personal".to_string(),
        account_id: None,
        source: CalendarSource::Local,
        remote_id: None,
        name: "Personal".to_string(),
        color_hex: "#3E62FF".to_string(),
        is_primary: true,
        is_visible: true,
        is_read_only: false,
        time_zone: None,
    };
    state.db.upsert_calendar(&cal).await?;
    Ok(cal)
}

#[tauri::command]
pub async fn list_calendars(state: S<'_>) -> CmdResult<Vec<Calendar>> {
    let cals = state.db.list_calendars().await?;
    if cals.is_empty() {
        let default_cal = ensure_default_calendar(&state).await?;
        return Ok(vec![default_cal]);
    }
    Ok(cals)
}

#[tauri::command]
pub async fn toggle_calendar_visibility(
    state: S<'_>,
    calendar_id: String,
    visible: bool,
) -> CmdResult<Calendar> {
    let mut calendar = state
        .db
        .list_calendars()
        .await?
        .into_iter()
        .find(|c| c.id == calendar_id)
        .ok_or_else(|| PoolbError::NotFound(format!("calendar {calendar_id}")))?;
    calendar.is_visible = visible;
    state.db.upsert_calendar(&calendar).await?;
    Ok(calendar)
}

#[tauri::command]
pub async fn list_calendar_events(
    state: S<'_>,
    query: CalendarEventsQuery,
) -> CmdResult<Vec<CalendarEvent>> {
    Ok(state
        .db
        .list_events(query.start_ms, query.end_ms, query.calendar_ids.as_deref())
        .await?)
}

#[tauri::command]
pub async fn save_calendar_event(
    state: S<'_>,
    mut event: CalendarEvent,
) -> CmdResult<CalendarEvent> {
    // Guarantee the referenced calendar exists so fresh accounts never fail on FK constraints.
    let cals = state.db.list_calendars().await?;
    if !cals.iter().any(|c| c.id == event.calendar_id) {
        let fallback = if let Some(first) = cals.into_iter().next() {
            first
        } else {
            ensure_default_calendar(&state).await?
        };
        event.calendar_id = fallback.id;
        event.source = fallback.source;
        event.account_id = fallback.account_id;
    }
    state.db.upsert_event(&event).await?;
    Ok(state.db.get_event(&event.id).await?.unwrap_or(event))
}

#[tauri::command]
pub async fn delete_calendar_event(state: S<'_>, event_id: String) -> CmdResult<()> {
    Ok(state.db.delete_event(&event_id).await?)
}

#[tauri::command]
pub async fn rsvp_calendar_event(
    state: S<'_>,
    event_id: String,
    status: RsvpStatus,
) -> CmdResult<CalendarEvent> {
    state.db.update_rsvp(&event_id, status).await?;
    state
        .db
        .get_event(&event_id)
        .await?
        .ok_or_else(|| PoolbError::NotFound(format!("event {event_id}")).into())
}

#[tauri::command]
pub async fn list_contacts(
    state: S<'_>,
    group: Option<ContactGroup>,
    search: Option<String>,
) -> CmdResult<Vec<Contact>> {
    Ok(state
        .db
        .list_contacts(group.unwrap_or_default(), search.as_deref(), 2000)
        .await?)
}

#[tauri::command]
pub async fn save_contact(state: S<'_>, mut contact: Contact) -> CmdResult<Contact> {
    contact.updated_at = now_ms();
    state.db.upsert_contact(&contact).await?;
    Ok(contact)
}

#[tauri::command]
pub async fn delete_contact(state: S<'_>, contact_id: String) -> CmdResult<()> {
    Ok(state.db.delete_contact(&contact_id).await?)
}

#[tauri::command]
pub async fn export_contacts_vcard(state: S<'_>) -> CmdResult<String> {
    let all = state
        .db
        .list_contacts(ContactGroup::All, None, 100_000)
        .await?;
    Ok(state.mail.contacts.export_vcards(&all))
}

#[tauri::command]
pub async fn import_contacts_vcard(state: S<'_>, vcard_text: String) -> CmdResult<Vec<Contact>> {
    const MAX_VCARD_IMPORT_BYTES: usize = 16 * 1024 * 1024;
    if vcard_text.len() > MAX_VCARD_IMPORT_BYTES {
        return Err(PoolbError::InvalidInput(
            "vCard import payload exceeds 16 MiB safety limit".into(),
        )
        .into());
    }
    Ok(state.mail.import_vcards(&vcard_text).await?)
}

#[tauri::command]
pub async fn list_notes(state: S<'_>, search: Option<String>) -> CmdResult<Vec<Note>> {
    Ok(state.db.list_notes(search.as_deref()).await?)
}

#[tauri::command]
pub async fn save_note(state: S<'_>, mut note: Note) -> CmdResult<Note> {
    note.updated_at = now_ms();
    state.db.upsert_note(&note).await?;
    Ok(state.db.get_note(&note.id).await?.unwrap_or(note))
}

#[tauri::command]
pub async fn delete_note(state: S<'_>, note_id: String) -> CmdResult<()> {
    Ok(state.db.delete_note(&note_id).await?)
}

#[tauri::command]
pub async fn list_bookmarks(state: S<'_>, search: Option<String>) -> CmdResult<Vec<Bookmark>> {
    Ok(state.db.list_bookmarks(search.as_deref(), None).await?)
}

#[tauri::command]
pub async fn add_bookmark_from_url(
    state: S<'_>,
    url: String,
    folder: Option<String>,
    tags: Option<Vec<String>>,
) -> CmdResult<Bookmark> {
    let parsed = poolb_core::ssrf::validate_outbound_url(&url, false)?;
    let fetch = state.db.load_settings().await?.security.fetch_bookmark_titles;
    let host = parsed.host_str().unwrap_or("link").to_string();
    let (title, excerpt, favicon_url) = if fetch {
        match state.mail.fetch_bookmark_metadata(parsed.as_str()).await {
            Ok(meta) => (meta.title, meta.excerpt, meta.favicon_url),
            Err(PoolbError::SsrfBlocked(msg)) => return Err(PoolbError::SsrfBlocked(msg).into()),
            Err(e) => {
                tracing::debug!("bookmark metadata fetch failed: {e}");
                (host.clone(), String::new(), None)
            }
        }
    } else {
        (host.clone(), String::new(), None)
    };
    let now = now_ms();
    let bookmark = Bookmark {
        id: new_id(),
        title: if title.trim().is_empty() { host } else { title },
        url: Some(url),
        excerpt,
        favicon_url,
        email_ref: None,
        note: String::new(),
        tags: tags.unwrap_or_default(),
        folder,
        created_at: now,
        updated_at: now,
    };
    state.db.upsert_bookmark(&bookmark).await?;
    Ok(bookmark)
}

#[tauri::command]
pub async fn save_bookmark(state: S<'_>, mut bookmark: Bookmark) -> CmdResult<Bookmark> {
    if let Some(ref raw_url) = bookmark.url
        && !raw_url.trim().is_empty()
    {
        let parsed = poolb_core::ssrf::validate_outbound_url(raw_url.trim(), false)?;
        bookmark.url = Some(parsed.to_string());
    }
    if let Some(ref fav) = bookmark.favicon_url
        && !fav.trim().is_empty()
    {
        if poolb_core::ssrf::validate_outbound_url(fav.trim(), false).is_err() {
            bookmark.favicon_url = None;
        }
    }
    bookmark.updated_at = now_ms();
    state.db.upsert_bookmark(&bookmark).await?;
    Ok(bookmark)
}

#[tauri::command]
pub async fn delete_bookmark(state: S<'_>, bookmark_id: String) -> CmdResult<()> {
    Ok(state.db.delete_bookmark(&bookmark_id).await?)
}

// ---------------------------------------------------------------------------
// MCP
// ---------------------------------------------------------------------------

/// Path of the `poolb` CLI that MCP clients should launch with `--mcp`.
pub(crate) fn cli_exe_path() -> PathBuf {
    crate::cli_path::cli_exe_path()
}

#[tauri::command]
pub async fn get_mcp_status(state: S<'_>) -> CmdResult<McpServerStatusResponse> {
    Ok(state.mcp.status().await?)
}

#[tauri::command]
pub async fn get_mcp_token(state: S<'_>) -> CmdResult<String> {
    let hint = state.mcp.ensure_bearer_token().await?;
    let token = state
        .vault
        .get_secret(&SecretScope::McpBearerToken, "default")
        .await?
        .map(|t| t.expose_secret().to_string())
        .ok_or_else(|| PoolbError::SecretVault("MCP bearer token missing from vault".into()))?;
    let mut settings = state.db.load_settings().await?;
    if settings.mcp.token_hint != hint.hint {
        settings.mcp.token_hint = hint.hint;
        state.db.save_settings(&settings).await?;
        state.bus.emit(AppEvent::SettingsChanged {
            settings: Box::new(settings),
        });
    }
    Ok(token)
}

#[tauri::command]
pub async fn rotate_mcp_token(state: S<'_>) -> CmdResult<Value> {
    let hint = state.mcp.rotate_bearer_token().await?;
    let token = state
        .vault
        .get_secret(&SecretScope::McpBearerToken, "default")
        .await?
        .map(|t| t.expose_secret().to_string())
        .ok_or_else(|| PoolbError::SecretVault("rotated MCP token missing from vault".into()))?;
    if let Ok(settings) = state.db.load_settings().await {
        state.bus.emit(AppEvent::SettingsChanged {
            settings: Box::new(settings),
        });
    }
    Ok(json!({ "token": token, "hint": hint.hint.unwrap_or_default() }))
}

#[tauri::command]
pub async fn get_cli_token(state: S<'_>) -> CmdResult<String> {
    if let Some(existing) = state
        .vault
        .get_secret(&SecretScope::CliBearerToken, "default")
        .await?
    {
        let plain = existing.expose_secret().to_string();
        let hint = poolb_core::SecretHint::from_secret(&plain);
        let mut settings = state.db.load_settings().await?;
        if settings.cli.token_hint != hint.hint {
            settings.cli.token_hint = hint.hint;
            state.db.save_settings(&settings).await?;
            state.bus.emit(AppEvent::SettingsChanged {
                settings: Box::new(settings),
            });
        }
        return Ok(plain);
    }
    let rotated = rotate_cli_token(state).await?;
    Ok(rotated
        .get("token")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_string())
}

#[tauri::command]
pub async fn rotate_cli_token(state: S<'_>) -> CmdResult<Value> {
    let token = poolb_core::crypto::generate_bearer_token("poolb_cli")?;
    let plain = token.expose_secret().to_string();
    let hint = poolb_core::SecretHint::from_secret(&plain);
    state
        .vault
        .set_secret(&SecretScope::CliBearerToken, "default", token)
        .await?;
    let mut settings = state.db.load_settings().await?;
    settings.cli.token_hint = hint.hint.clone();
    state.db.save_settings(&settings).await?;
    state.bus.emit(AppEvent::SettingsChanged {
        settings: Box::new(settings),
    });
    Ok(json!({ "token": plain, "hint": hint.hint.unwrap_or_default() }))
}

#[tauri::command]
pub async fn install_cli_on_path(state: S<'_>) -> CmdResult<bool> {
    crate::cli_path::install_on_path()?;
    let mut settings = state.db.load_settings().await?;
    settings.cli.installed_on_path = true;
    state.db.save_settings(&settings).await?;
    state.bus.emit(AppEvent::SettingsChanged {
        settings: Box::new(settings),
    });
    Ok(true)
}

#[tauri::command]
pub async fn list_mcp_client_installers(state: S<'_>) -> CmdResult<Vec<McpClientInstallStatus>> {
    Ok(state.mcp.inspect_clients(&cli_exe_path(), None))
}

fn install_status(state: &AppState, target: McpClientInstallTarget) -> PoolbResult<McpClientInstallStatus> {
    state
        .mcp
        .inspect_clients(&cli_exe_path(), None)
        .into_iter()
        .find(|s| s.target == target)
        .ok_or_else(|| PoolbError::NotFound(format!("MCP client {target:?}")))
}

#[tauri::command]
pub async fn install_mcp_client(
    state: S<'_>,
    target: McpClientInstallTarget,
) -> CmdResult<McpClientInstallStatus> {
    state.mcp.install_client(target, &cli_exe_path(), None)?;
    Ok(install_status(&state, target)?)
}

#[tauri::command]
pub async fn uninstall_mcp_client(
    state: S<'_>,
    target: McpClientInstallTarget,
) -> CmdResult<McpClientInstallStatus> {
    state.mcp.uninstall_client(target, None)?;
    Ok(install_status(&state, target)?)
}

#[tauri::command]
pub async fn list_mcp_audit_log(state: S<'_>, limit: Option<u32>) -> CmdResult<Vec<McpAuditEntry>> {
    Ok(state.db.list_audit_entries(None, limit.unwrap_or(50)).await?)
}

// ---------------------------------------------------------------------------
// Storage, Backup, Restore, Devices, Diagnostics, Notifications
// ---------------------------------------------------------------------------

#[tauri::command]
pub async fn get_storage_stats(state: S<'_>) -> CmdResult<StorageStats> {
    Ok(state.db.storage_stats().await?)
}

#[tauri::command]
pub async fn clear_account_cache(
    state: S<'_>,
    account_id: Option<String>,
) -> CmdResult<StorageStats> {
    state.db.clear_cached_bodies(account_id.as_ref()).await?;
    state.db.cas().invalidate_cache();
    Ok(state.db.storage_stats().await?)
}

#[tauri::command]
pub async fn vacuum_database(state: S<'_>) -> CmdResult<StorageStats> {
    state.db.checkpoint_passive().await?;
    state.db.optimize().await?;
    Ok(state.db.storage_stats().await?)
}

fn ensure_outside_data_dir(data_dir: &std::path::Path, candidate: &str) -> PoolbResult<()> {
    let trimmed = candidate.trim();
    if trimmed.is_empty() {
        return Err(PoolbError::InvalidInput("Backup file path cannot be empty".into()));
    }
    if trimmed.starts_with(r"\\") || trimmed.starts_with("//") {
        return Err(PoolbError::PermissionDenied(
            "UNC and device paths are not permitted for backups".into(),
        ));
    }
    let path = std::path::Path::new(trimmed);
    let canon_data = std::fs::canonicalize(data_dir).unwrap_or_else(|_| data_dir.to_path_buf());
    let resolved = std::fs::canonicalize(path).or_else(|_| {
        path.parent()
            .ok_or_else(|| std::io::Error::new(std::io::ErrorKind::InvalidInput, "no parent"))
            .and_then(std::fs::canonicalize)
            .map(|p| p.join(path.file_name().unwrap_or_default()))
    });
    if let Ok(resolved_path) = resolved
        && resolved_path.starts_with(&canon_data)
    {
        return Err(PoolbError::PermissionDenied(
            "Backup files cannot be stored inside or restored from Poolb Mail's live data directory"
                .into(),
        ));
    }
    Ok(())
}

#[tauri::command]
pub async fn create_backup(
    state: S<'_>,
    request: CreateBackupRequest,
) -> CmdResult<CreateBackupResponse> {
    if request.passphrase.trim().len() < 8 {
        return Err(PoolbError::InvalidInput(
            "Backup passphrase must be at least 8 characters long".into(),
        )
        .into());
    }
    ensure_outside_data_dir(&state.data_dir, &request.destination_path)?;
    let result = state
        .db
        .export_poolb_backup(
            &request.destination_path,
            &request.passphrase,
            request.include_attachments,
            request.generate_recovery_key,
        )
        .await?;
    let created_at = now_ms();
    let mut settings = state.db.load_settings().await?;
    settings.backup.last_backup_at = Some(created_at);
    state.db.save_settings(&settings).await?;
    Ok(CreateBackupResponse {
        file_path: result.file_path.to_string_lossy().into_owned(),
        size_bytes: result.size_bytes,
        recovery_key: result.recovery_key,
        created_at,
    })
}

#[tauri::command]
pub async fn restore_backup(state: S<'_>, request: RestoreBackupRequest) -> CmdResult<Value> {
    ensure_outside_data_dir(&state.data_dir, &request.source_path)?;
    match request.format {
        BackupFormat::Poolb1 => {
            state
                .db
                .restore_poolb_backup(&request.source_path, &request.passphrase_or_recovery_key)
                .await?;
        }
        BackupFormat::LegacyPbkdf2 => {
            state
                .db
                .import_bloop_backup(
                    &request.source_path,
                    Some(request.passphrase_or_recovery_key.as_str()),
                )
                .await?;
        }
    }
    let accounts_list = state.db.list_accounts().await?;
    let accounts = accounts_list.len();
    let messages = state.db.storage_stats().await?.total_messages;
    if let Ok(settings) = state.mail.reload_settings().await {
        state.bus.emit(AppEvent::SettingsChanged {
            settings: Box::new(settings),
        });
    }
    for acc in accounts_list {
        state.bus.emit(AppEvent::FoldersChanged { account_id: acc.id });
    }
    Ok(json!({ "restoredAccounts": accounts, "restoredMessages": messages }))
}

#[tauri::command]
pub async fn start_device_pairing(state: S<'_>) -> CmdResult<Value> {
    let _ = &state;
    let code = poolb_mail::PoolbLanSync::generate_invite_code()?.to_string();
    Ok(json!({
        "code": code,
        "qrPayload": format!("poolb-join:v1:{code}"),
        "expiresAt": now_ms() + 300_000,
    }))
}

#[tauri::command]
pub async fn remove_paired_device(state: S<'_>, device_id: String) -> CmdResult<()> {
    state.db.delete_paired_device(&device_id).await?;
    let mut settings = state.db.load_settings().await?;
    settings.devices.paired_devices.retain(|d| d.id != device_id);
    state.db.save_settings(&settings).await?;
    Ok(())
}

#[tauri::command]
pub async fn get_diagnostics_report(state: S<'_>) -> CmdResult<DiagnosticsReportResponse> {
    let settings = state.db.load_settings().await?;
    let accounts = state.db.list_accounts().await?;
    let stats = state.db.storage_stats().await?;
    let metrics = state.db.metrics();
    let mcp = state.mcp.status().await?;
    let about = about_info();
    let redacted_text = [
        "Poolb Mail Diagnostics Report (PII redacted)".to_string(),
        "=============================================".to_string(),
        format!("App Version: {} ({})", about.version, about.target_os),
        format!("Schema Version: {}", metrics.schema_version),
        format!("Accounts Connected: {} (addresses and credentials redacted)", accounts.len()),
        format!("Local Messages: {}", stats.total_messages),
        format!("Database Size: {} bytes, Blobs: {} bytes", stats.database_bytes, stats.blobs_bytes),
        format!(
            "MCP Loopback Server: {}",
            if mcp.running { mcp.endpoint_url } else { "stopped".to_string() }
        ),
        format!("CLI Access Enabled: {}", settings.cli.enabled),
        format!("Uptime: {} s", state.started_at.elapsed().as_secs()),
    ]
    .join("\n");
    Ok(DiagnosticsReportResponse {
        generated_at: chrono::Utc::now().to_rfc3339(),
        redacted_text,
        app_version: about.version,
    })
}

#[tauri::command]
pub async fn send_test_notification(state: S<'_>) -> CmdResult<()> {
    let account_id = state
        .db
        .list_accounts()
        .await?
        .into_iter()
        .next()
        .map(|a| a.id)
        .unwrap_or_default();
    state.bus.emit(AppEvent::NotificationTriggered {
        id: new_id(),
        account_id,
        message_id: String::new(),
        title: "Poolb Mail Test Notification".into(),
        body: "Interactive notifications and the tracker shield are active.".into(),
        sender_email: "notifications@poolb.email".into(),
        actions: vec![NotchAction::Archive, NotchAction::MarkRead, NotchAction::Delete],
    });
    Ok(())
}

// ---------------------------------------------------------------------------
// Window, Notch HUD & Tray controls
// ---------------------------------------------------------------------------

#[tauri::command]
pub async fn open_settings_window(app: AppHandle) -> CmdResult<()> {
    windows::open_settings(&app).map_err(CmdError::from)
}

#[tauri::command]
pub async fn toggle_notch_hud(app: AppHandle) -> CmdResult<bool> {
    windows::toggle_notch(&app).map_err(CmdError::from)
}

#[tauri::command]
pub async fn hide_notch_hud(app: AppHandle) -> CmdResult<()> {
    windows::hide_notch(&app).map_err(CmdError::from)
}

#[tauri::command]
pub async fn resize_notch_hud(app: AppHandle, width: f64, height: f64) -> CmdResult<()> {
    windows::resize_notch(&app, width, height).map_err(CmdError::from)
}

#[tauri::command]
pub async fn preview_notch_hud(
    app: AppHandle,
    state: S<'_>,
    title: Option<String>,
    subtitle: Option<String>,
    otp_code: Option<String>,
) -> CmdResult<()> {
    let settings = state.db.load_settings().await?;
    let actions: Vec<NotchAction> = settings
        .notch_actions
        .action_slots
        .into_iter()
        .filter(|a| *a != NotchAction::None)
        .collect();
    windows::show_notch(&app).map_err(CmdError::from)?;
    state.bus.emit(AppEvent::NotchEvent {
        id: new_id(),
        title: title.unwrap_or_else(|| "Alex Rivera".into()),
        subtitle: subtitle.unwrap_or_else(|| "Q3 Release Checklist — ready for sign-off?".into()),
        otp_code,
        message_id: None,
        actions,
    });
    Ok(())
}

#[tauri::command]
pub async fn notch_open_main(
    app: AppHandle,
    thread_id: Option<String>,
    ai_prompt: Option<String>,
) -> CmdResult<()> {
    use tauri::Emitter;
    windows::show_main(&app);
    if thread_id.is_some() || ai_prompt.is_some() {
        let _ = app.emit(
            "poolb://notch-handoff",
            serde_json::json!({
                "threadId": thread_id,
                "aiPrompt": ai_prompt,
            }),
        );
    }
    Ok(())
}

#[tauri::command]
pub async fn show_tray_popup(app: AppHandle) -> CmdResult<()> {
    windows::show_tray_popup(&app).map_err(CmdError::from)
}

#[tauri::command]
pub async fn set_window_vibrancy(
    app: AppHandle,
    material: VibrancyMaterial,
) -> CmdResult<()> {
    windows::apply_vibrancy_material(&app, material);
    Ok(())
}

#[tauri::command]
pub async fn quit_app(app: AppHandle) -> CmdResult<()> {
    app.exit(0);
    Ok(())
}

// ---------------------------------------------------------------------------
// GitHub Releases Auto-Updater & Windows Launch-at-Login
// ---------------------------------------------------------------------------

#[tauri::command]
pub async fn updater_check(
    state: S<'_>,
    channel: Option<UpdateChannel>,
    include_prerelease: Option<bool>,
) -> CmdResult<UpdateCheckResult> {
    let mut settings = state.db.load_settings().await?;
    let active_channel = channel.unwrap_or(settings.updates.channel);
    let prerelease = include_prerelease.unwrap_or(active_channel == UpdateChannel::Beta);
    let result = updater::check_for_updates(&state.updater, active_channel, prerelease).await;

    settings.updates.last_checked_at = Some(now_ms());
    if let Err(e) = state.db.save_settings(&settings).await {
        tracing::debug!("persisting last_checked_at failed: {e}");
    }
    Ok(result)
}

#[tauri::command]
pub async fn updater_download_install(
    app: AppHandle,
    state: S<'_>,
    download_url: String,
    asset_name: String,
    expected_sha256: Option<String>,
    silent: Option<bool>,
) -> CmdResult<UpdateDownloadInstallResult> {
    updater::download_and_install(
        &app,
        Arc::clone(&*state),
        &download_url,
        &asset_name,
        expected_sha256.as_deref(),
        silent.unwrap_or(false),
    )
    .await
    .map_err(CmdError::from)
}

#[tauri::command]
pub async fn updater_prepare_update(
    app: AppHandle,
    state: S<'_>,
    download_url: String,
    asset_name: String,
    expected_sha256: Option<String>,
    version: Option<String>,
) -> CmdResult<StagedUpdate> {
    updater::download_and_prepare(
        &app,
        &state.updater,
        &download_url,
        &asset_name,
        expected_sha256.as_deref(),
        version.as_deref(),
    )
    .await
    .map_err(CmdError::from)
}

#[tauri::command]
pub async fn updater_apply_and_restart(
    app: AppHandle,
    state: S<'_>,
) -> CmdResult<UpdateDownloadInstallResult> {
    updater::apply_staged_and_restart(&app, Arc::clone(&*state))
        .await
        .map_err(CmdError::from)
}

#[tauri::command]
pub async fn updater_get_status(state: S<'_>) -> CmdResult<UpdateStatusResponse> {
    let settings = state.db.load_settings().await?;
    Ok(state.updater.status(
        settings.updates.check_automatically,
        settings.updates.channel,
    ))
}

#[tauri::command]
pub async fn system_set_launch_at_login(
    state: S<'_>,
    enabled: bool,
    start_minimized: Option<bool>,
) -> CmdResult<LaunchAtLoginStatus> {
    let minimized = match start_minimized {
        Some(v) => v,
        None => autostart::get_launch_at_login()
            .map(|s| s.start_minimized)
            .unwrap_or(false),
    };
    let status = autostart::set_launch_at_login(enabled, minimized).map_err(CmdError::from)?;
    let mut settings = state.db.load_settings().await?;
    if settings.general.launch_at_login != status.enabled {
        settings.general.launch_at_login = status.enabled;
        state.db.save_settings(&settings).await?;
        let saved = state.mail.reload_settings().await?;
        state.bus.emit(AppEvent::SettingsChanged {
            settings: Box::new(saved),
        });
    }
    Ok(status)
}

#[tauri::command]
pub async fn system_get_launch_at_login() -> CmdResult<LaunchAtLoginStatus> {
    autostart::get_launch_at_login().map_err(CmdError::from)
}
