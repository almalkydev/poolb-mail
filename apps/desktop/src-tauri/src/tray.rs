//! System tray icon and menu (Open Poolb Mail, Compose, Sync Now, Toggle Notch HUD, Quit).

use std::sync::Arc;

use tauri::menu::{Menu, MenuItem, PredefinedMenuItem};
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use tauri::{AppHandle, Emitter, Manager};

use crate::state::AppState;
use crate::windows;

/// Frontend-facing event for tray/menu initiated UI commands (`{ "command": "compose" }`).
pub const UI_COMMAND_EVENT: &str = "poolb:ui-command";

pub fn build(app: &AppHandle) -> tauri::Result<()> {
    let open = MenuItem::with_id(app, "open", "Open Poolb Mail", true, None::<&str>)?;
    let compose = MenuItem::with_id(app, "compose", "Compose", true, None::<&str>)?;
    let sync = MenuItem::with_id(app, "sync", "Sync Now", true, None::<&str>)?;
    let notch = MenuItem::with_id(app, "notch", "Toggle Notch HUD", true, None::<&str>)?;
    let quit = MenuItem::with_id(app, "quit", "Quit", true, None::<&str>)?;
    let sep_a = PredefinedMenuItem::separator(app)?;
    let sep_b = PredefinedMenuItem::separator(app)?;
    let menu = Menu::with_items(app, &[&open, &compose, &sep_a, &sync, &notch, &sep_b, &quit])?;

    let mut builder = TrayIconBuilder::with_id("poolb-tray")
        .tooltip("Poolb Mail")
        .menu(&menu)
        .show_menu_on_left_click(false)
        .on_menu_event(|app, event| match event.id.as_ref() {
            "open" => windows::show_main(app),
            "compose" => {
                windows::show_main(app);
                let _ = app.emit(UI_COMMAND_EVENT, serde_json::json!({ "command": "compose" }));
            }
            "sync" => {
                if let Some(state) = app.try_state::<Arc<AppState>>() {
                    let state = Arc::clone(&state);
                    tauri::async_runtime::spawn(async move {
                        crate::sync::sync_accounts(state, None).await;
                    });
                }
            }
            "notch" => {
                let _ = windows::toggle_notch(app);
            }
            "quit" => app.exit(0),
            _ => {}
        })
        .on_tray_icon_event(|tray, event| {
            if let TrayIconEvent::Click {
                button: MouseButton::Left,
                button_state: MouseButtonState::Up,
                ..
            } = event
            {
                let _ = windows::show_tray_popup(tray.app_handle());
            }
        });
    if let Some(icon) = windows::app_window_icon().or_else(|| app.default_window_icon().cloned()) {
        builder = builder.icon(icon);
    }
    builder.build(app)?;
    Ok(())
}
