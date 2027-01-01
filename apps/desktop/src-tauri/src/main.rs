//! Poolb Mail desktop shell: Tauri v2 composition root.

#![cfg_attr(windows, windows_subsystem = "windows")]

mod autostart;
mod cli_path;
mod commands;
mod error;
mod pipe_ipc;
mod protocols;
mod smoke;
mod state;
mod sync;
mod tray;
mod updater;
mod windows;

use std::path::PathBuf;
use std::sync::Arc;

use poolb_core::SettingsStore;
use tauri::{Emitter, Manager, RunEvent, WindowEvent};

use crate::state::{AppState, UI_EVENT_NAME, VaultMode, default_data_dir, spawn_event_forwarder};

#[derive(Debug, Default)]
struct CliArgs {
    smoke_test: bool,
    mcp: bool,
    mcp_port: Option<u16>,
    background: bool,
    fixture_db: Option<PathBuf>,
    report_json: Option<PathBuf>,
    apply_update: bool,
    apply_pid: Option<u32>,
    apply_target_dir: Option<PathBuf>,
    apply_stage_dir: Option<PathBuf>,
    apply_version: Option<String>,
}

fn parse_args() -> CliArgs {
    let raw_args: Vec<std::ffi::OsString> = std::env::args_os().skip(1).collect();
    let mut out = CliArgs {
        mcp_port: None,
        background: autostart::has_background_flag(&raw_args),
        ..CliArgs::default()
    };
    let mut args = raw_args.into_iter();
    while let Some(arg) = args.next() {
        match arg.to_string_lossy().as_ref() {
            "--smoke-test" => out.smoke_test = true,
            "--mcp" => out.mcp = true,
            "--port" => {
                if let Some(p) = args.next().and_then(|v| v.to_string_lossy().parse::<u16>().ok()) {
                    out.mcp_port = Some(p);
                }
            }
            "--background" | "--minimized" => out.background = true,
            "--fixture-db" => out.fixture_db = args.next().map(PathBuf::from),
            "--report-json" => out.report_json = args.next().map(PathBuf::from),
            "--apply-update" => out.apply_update = true,
            "--pid" => {
                out.apply_pid = args
                    .next()
                    .and_then(|v| v.to_string_lossy().parse::<u32>().ok());
            }
            "--target-dir" => out.apply_target_dir = args.next().map(PathBuf::from),
            "--stage-dir" => out.apply_stage_dir = args.next().map(PathBuf::from),
            "--version" => out.apply_version = args.next().map(|v| v.to_string_lossy().into_owned()),
            _ => {}
        }
    }
    out
}

async fn resolve_desktop_mcp_port(explicit: Option<u16>) -> u16 {
    if let Some(p) = explicit {
        return p;
    }
    if let Some(port) = pipe_ipc::query_mcp_port().await {
        return port;
    }
    let data_dir = std::env::var_os("POOLB_DATA_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(default_data_dir);
    if data_dir.join("poolb.db").is_file()
        && let Ok(db) = poolb_db::PoolbDb::open(&data_dir)
    {
        let port = db
            .load_settings()
            .await
            .ok()
            .map(|s| s.mcp.port)
            .filter(|&p| p >= 1024);
        db.shutdown();
        if let Some(p) = port {
            return p;
        }
    }
    poolb_mcp::http::DEFAULT_MCP_PORT
}

/// The release build uses the GUI subsystem; reattach to the parent console for CLI output.
#[cfg(windows)]
fn attach_parent_console() {
    use ::windows::Win32::System::Console::{ATTACH_PARENT_PROCESS, AttachConsole};
    // SAFETY: plain Win32 call with no pointer arguments; failure (no parent console) is fine.
    unsafe {
        let _ = AttachConsole(ATTACH_PARENT_PROCESS);
    }
}

#[cfg(not(windows))]
fn attach_parent_console() {}

fn main() {
    let args = parse_args();
    if args.apply_update {
        // Ultra-fast native atomic swap mode: runs before Tokio/Tauri/WebView2 init (~25ms total!).
        let Some(target_dir) = args.apply_target_dir else {
            std::process::exit(2);
        };
        let Some(stage_dir) = args.apply_stage_dir else {
            std::process::exit(2);
        };
        let res = updater::run_apply_update_helper(
            args.apply_pid.unwrap_or(0),
            &target_dir,
            &stage_dir,
            args.apply_version.as_deref().unwrap_or(crate::state::APP_VERSION),
        );
        std::process::exit(i32::from(res.is_err()));
    }

    #[allow(deprecated)]
    let _ = rustls::crypto::ring::default_provider().install_default();
    if args.mcp {
        let vault: Arc<dyn poolb_core::SecretVault> =
            Arc::new(poolb_core::WindowsCredentialVault::new());
        let explicit_port = args.mcp_port;
        let res = tauri::async_runtime::block_on(poolb_mcp::stdio::run_stdio_bridge_dynamic(
            move || resolve_desktop_mcp_port(explicit_port),
            vault,
        ));
        if let Err(e) = res {
            eprintln!("poolb-desktop --mcp error: {e}");
            std::process::exit(1);
        }
        return;
    }
    if args.smoke_test {
        attach_parent_console();
        let Some(dir) = args.fixture_db else {
            eprintln!("--smoke-test requires --fixture-db <dir> (a throwaway directory)");
            std::process::exit(2);
        };
        std::process::exit(smoke::run(dir, args.report_json));
    }

    let _ = tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| tracing_subscriber::EnvFilter::new("warn,poolb=info")),
        )
        .try_init();

    if !args.background && pipe_ipc::focus_running_instance() {
        return;
    }
    run_app(args.background);
}

fn run_app(start_in_background: bool) {
    let data_dir = std::env::var_os("POOLB_DATA_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(default_data_dir);
    let state = match tauri::async_runtime::block_on(async {
        AppState::build(data_dir, VaultMode::Windows)
    }) {
        Ok(s) => s,
        Err(e) => {
            tracing::error!("failed to start Poolb Mail: {e}");
            std::process::exit(1);
        }
    };

    let builder = tauri::Builder::default().manage(Arc::clone(&state));
    let builder = protocols::register(builder, Arc::clone(&state));

    let app = builder
        .invoke_handler(tauri::generate_handler![
            commands::app_bootstrap,
            commands::get_settings,
            commands::save_settings,
            commands::list_provider_presets,
            commands::detect_provider_config,
            commands::add_account,
            commands::update_account,
            commands::remove_account,
            commands::test_account_connection,
            commands::start_oauth,
            commands::sync_account,
            commands::fetch_older_messages,
            commands::save_workspace,
            commands::delete_workspace,
            commands::list_folders,
            commands::create_folder,
            commands::update_folder,
            commands::delete_folder,
            commands::list_labels,
            commands::save_label,
            commands::delete_label,
            commands::save_search_folder,
            commands::delete_search_folder,
            commands::list_threads,
            commands::get_thread_detail,
            commands::search_mail,
            commands::mail_batch_action,
            commands::mail_mark_all_read,
            commands::undo_action,
            commands::command_palette_search,
            commands::list_drafts,
            commands::save_draft,
            commands::delete_draft,
            commands::stage_outgoing_attachment,
            commands::read_attachment_blob,
            commands::send_message,
            commands::cancel_outbox,
            commands::list_signatures,
            commands::save_signature,
            commands::delete_signature,
            commands::list_templates,
            commands::save_template,
            commands::delete_template,
            commands::list_rules,
            commands::save_rule,
            commands::delete_rule,
            commands::author_rule_with_ai,
            commands::run_rules_now,
            commands::list_rule_undo_log,
            commands::undo_rule_execution,
            commands::list_ai_providers,
            commands::list_custom_ai_presets,
            commands::save_ai_api_key,
            commands::remove_ai_api_key,
            commands::test_ai_provider,
            commands::list_ai_sessions,
            commands::ai_chat_send,
            commands::ai_chat_cancel,
            commands::ai_inline_cancel,
            commands::delete_ai_session,
            commands::resolve_ai_approval,
            commands::ai_suggest_replies,
            commands::ai_expand_reply,
            commands::ai_rewrite_text,
            commands::ai_summarize_thread,
            commands::translate_message,
            commands::list_language_packs,
            commands::download_language_pack,
            commands::remove_language_pack,
            commands::get_writing_style_profile,
            commands::rebuild_ai_memory,
            commands::forget_ai_memory_recipient,
            commands::clear_ai_memory,
            commands::run_classifier_now,
            commands::list_calendars,
            commands::toggle_calendar_visibility,
            commands::list_calendar_events,
            commands::save_calendar_event,
            commands::delete_calendar_event,
            commands::rsvp_calendar_event,
            commands::list_contacts,
            commands::save_contact,
            commands::delete_contact,
            commands::export_contacts_vcard,
            commands::import_contacts_vcard,
            commands::list_notes,
            commands::save_note,
            commands::delete_note,
            commands::list_bookmarks,
            commands::add_bookmark_from_url,
            commands::save_bookmark,
            commands::delete_bookmark,
            commands::get_mcp_status,
            commands::get_mcp_token,
            commands::rotate_mcp_token,
            commands::get_cli_token,
            commands::rotate_cli_token,
            commands::install_cli_on_path,
            commands::list_mcp_client_installers,
            commands::install_mcp_client,
            commands::uninstall_mcp_client,
            commands::list_mcp_audit_log,
            commands::get_storage_stats,
            commands::clear_account_cache,
            commands::vacuum_database,
            commands::create_backup,
            commands::restore_backup,
            commands::start_device_pairing,
            commands::remove_paired_device,
            commands::get_diagnostics_report,
            commands::send_test_notification,
            commands::open_settings_window,
            commands::toggle_notch_hud,
            commands::hide_notch_hud,
            commands::resize_notch_hud,
            commands::preview_notch_hud,
            commands::notch_open_main,
            commands::show_tray_popup,
            commands::set_window_vibrancy,
            commands::quit_app,
            commands::updater_check,
            commands::updater_prepare_update,
            commands::updater_apply_and_restart,
            commands::updater_download_install,
            commands::updater_get_status,
            commands::system_set_launch_at_login,
            commands::system_get_launch_at_login,
            commands::open_external_url,
        ])
        .setup(move |app| {
            let handle = app.handle().clone();
            // Explicitly stamp the crisp Poolb P/B Monogram onto the native HWND (bypasses stale Windows taskbar icon cache).
            windows::apply_app_icon(&handle);
            if start_in_background {
                windows::hide_main(&handle);
            } else if state.updater.recently_updated().is_some() {
                windows::show_main(&handle);
            }

            let emit_handle = handle.clone();
            let post_send_state = Arc::clone(&state);
            spawn_event_forwarder(Arc::clone(&state.bus), move |events| {
                for event in events {
                    if let poolb_core::AppEvent::OpenEmailRequested { ref thread_id, .. } = event {
                        windows::show_main(&emit_handle);
                        let _ = emit_handle.emit(
                            "poolb://notch-handoff",
                            serde_json::json!({ "threadId": thread_id }),
                        );
                    }
                    if let poolb_core::AppEvent::OutboxUpdated { ref entry } = event
                        && entry.status == poolb_core::OutboxStatus::Sent
                    {
                        let st = Arc::clone(&post_send_state);
                        let aid = entry.account_id.clone();
                        tauri::async_runtime::spawn(async move {
                            tokio::time::sleep(std::time::Duration::from_millis(1200)).await;
                            sync::sync_accounts(st, Some(aid)).await;
                        });
                    }
                    let _ = emit_handle.emit(UI_EVENT_NAME, event);
                }
            });

            let boot_state = Arc::clone(&state);
            let boot_handle = handle.clone();
            tauri::async_runtime::spawn(async move {
                if let Err(e) = boot_state.start_services().await {
                    tracing::error!("service start failed: {e}");
                }
                if let Ok(settings) = boot_state.db.load_settings().await
                    && settings.appearance.use_vibrancy
                {
                    windows::apply_appearance(&boot_handle, &settings);
                }
                // Let the WebView2 UI finish its initial paint and splash reveal smoothly before
                // saturating network/SQLite/IPC with background IMAP/Graph sync.
                tokio::time::sleep(std::time::Duration::from_millis(1800)).await;
                sync::sync_accounts(Arc::clone(&boot_state), None).await;
                // Start persistent real-time RFC 2177 IMAP IDLE watchers for Gmail & all IMAP accounts.
                sync::reconcile_idle_watchers(Arc::clone(&boot_state)).await;
                let mut ticker = tokio::time::interval(std::time::Duration::from_secs(45));
                ticker.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
                ticker.tick().await; // consume initial tick
                loop {
                    ticker.tick().await;
                    sync::reconcile_idle_watchers(Arc::clone(&boot_state)).await;
                    sync::sync_accounts(Arc::clone(&boot_state), None).await;
                }
            });

            pipe_ipc::spawn(Arc::clone(&state), Some(handle.clone()));
            if let Err(e) = tray::build(&handle) {
                tracing::warn!("system tray unavailable: {e}");
            }
            std::thread::Builder::new()
                .name("poolb-update-cleanup".into())
                .spawn(|| {
                    std::thread::sleep(std::time::Duration::from_millis(700));
                    updater::cleanup_post_update_artifacts();
                })
                .ok();
            Ok(())
        })
        .on_window_event(|window, event| {
            if window.label() != windows::MAIN {
                return;
            }
            if let WindowEvent::CloseRequested { api, .. } = event
                && let Some(state) = window.app_handle().try_state::<Arc<AppState>>()
            {
                let to_tray = tauri::async_runtime::block_on(state.db.load_settings())
                    .map(|s| s.menu_bar.show_in_tray && s.menu_bar.minimize_to_tray_on_close)
                    .unwrap_or(false);
                if to_tray {
                    api.prevent_close();
                    let _ = window.hide();
                }
            }
        })
        .build(tauri::generate_context!());

    let app = match app {
        Ok(app) => app,
        Err(e) => {
            tracing::error!("failed to build Tauri application: {e}");
            std::process::exit(1);
        }
    };

    app.run(|handle, event| match event {
        RunEvent::ExitRequested { api, .. } => {
            // Never let Tauri exit prematurely while the silent updater handoff thread is
            // spawning the NSIS installer; the handoff thread exits cleanly right after spawn.
            if let Some(state) = handle.try_state::<Arc<AppState>>()
                && state.updater.is_applying()
            {
                api.prevent_exit();
            }
        }
        RunEvent::Exit => {
            sync::shutdown_idle_watchers();
            if let Some(state) = handle.try_state::<Arc<AppState>>()
                && !state.updater.is_applying()
            {
                tauri::async_runtime::block_on(state.shutdown());
            }
        }
        _ => {}
    });
}
