//! Native window management: Mica/Acrylic vibrancy, Settings window, Notch HUD, tray popup.

use std::path::PathBuf;

use poolb_core::{AppSettings, VibrancyMaterial};
use tauri::{AppHandle, LogicalPosition, LogicalSize, Manager, WebviewUrl, WebviewWindowBuilder};

pub const MAIN: &str = "main";
pub const SETTINGS: &str = "settings";
pub const NOTCH: &str = "notch-hud";
pub const TRAY_POPUP: &str = "tray-popup";

const APP_ICON_PNG: &[u8] = include_bytes!("../icons/icon.png");

/// Loads the embedded high-res Poolb P/B Monogram PNG for runtime window/tray icons.
pub fn app_window_icon() -> Option<tauri::image::Image<'static>> {
    tauri::image::Image::from_bytes(APP_ICON_PNG)
        .ok()
        .map(|img| img.to_owned())
}

/// Applies the Poolb P/B Monogram directly to the main native window HWND (`WM_SETICON`).
pub fn apply_app_icon(app: &AppHandle) {
    if let (Some(w), Some(icon)) = (app.get_webview_window(MAIN), app_window_icon()) {
        let _ = w.set_icon(icon);
    }
}

fn err(e: impl std::fmt::Display) -> String {
    e.to_string()
}

/// Applies the persisted appearance (vibrancy on/off + material) to the main window.
pub fn apply_appearance(app: &AppHandle, settings: &AppSettings) {
    let material = if settings.appearance.use_vibrancy {
        settings.appearance.vibrancy_material
    } else {
        VibrancyMaterial::None
    };
    apply_vibrancy_material(app, material);
}

/// Switches the main window backdrop. Failures (older Windows builds) are logged, never fatal.
pub fn apply_vibrancy_material(app: &AppHandle, material: VibrancyMaterial) {
    #[cfg(windows)]
    {
        let Some(window) = app.get_webview_window(MAIN) else {
            return;
        };
        if material == VibrancyMaterial::None {
            let _ = window_vibrancy::clear_mica(&window);
            let _ = window_vibrancy::clear_tabbed(&window);
            let _ = window_vibrancy::clear_acrylic(&window);
            return;
        }
        let _ = window_vibrancy::clear_mica(&window);
        let _ = window_vibrancy::clear_tabbed(&window);
        let _ = window_vibrancy::clear_acrylic(&window);
        let result = match material {
            VibrancyMaterial::None => Ok(()),
            VibrancyMaterial::Mica => window_vibrancy::apply_mica(&window, None),
            VibrancyMaterial::MicaAlt => window_vibrancy::apply_tabbed(&window, None),
            VibrancyMaterial::Acrylic => {
                window_vibrancy::apply_acrylic(&window, Some((18, 18, 18, 140)))
            }
        };
        if let Err(e) = result {
            tracing::warn!("vibrancy {material:?} unavailable: {e}");
        }
    }
    #[cfg(not(windows))]
    {
        let _ = (app, material);
    }
}

fn app_url(query: &str) -> WebviewUrl {
    WebviewUrl::App(PathBuf::from(format!("index.html?window={query}")))
}

/// Shows (creating on first use) the Settings window at `?window=settings`.
pub fn open_settings(app: &AppHandle) -> Result<(), String> {
    if let Some(w) = app.get_webview_window(SETTINGS) {
        w.show().map_err(err)?;
        w.set_focus().map_err(err)?;
        return Ok(());
    }
    let w = WebviewWindowBuilder::new(app, SETTINGS, app_url("settings"))
        .title("Poolb Mail Settings")
        .inner_size(1040.0, 740.0)
        .min_inner_size(720.0, 520.0)
        .center()
        .build()
        .map_err(err)?;
    if let Some(icon) = app_window_icon() {
        let _ = w.set_icon(icon);
    }
    Ok(())
}

/// Toggles the borderless, transparent, always-on-top Notch HUD. Returns `true` when visible.
pub fn toggle_notch(app: &AppHandle) -> Result<bool, String> {
    if let Some(w) = app.get_webview_window(NOTCH) {
        if w.is_visible().map_err(err)? {
            w.hide().map_err(err)?;
            return Ok(false);
        }
        w.show().map_err(err)?;
        return Ok(true);
    }
    const WIDTH: f64 = 560.0;
    const HEIGHT: f64 = 132.0;
    let window = WebviewWindowBuilder::new(app, NOTCH, app_url("notch"))
        .title("Poolb Notch")
        .inner_size(WIDTH, HEIGHT)
        .decorations(false)
        .transparent(true)
        .shadow(false)
        .resizable(false)
        .always_on_top(true)
        .skip_taskbar(true)
        .focused(false)
        .build()
        .map_err(err)?;
    if let Ok(Some(monitor)) = window.primary_monitor() {
        let scale = monitor.scale_factor();
        let screen_w = f64::from(monitor.size().width) / scale;
        let origin_x = f64::from(monitor.position().x) / scale;
        let _ = window.set_position(LogicalPosition::new(
            origin_x + (screen_w - WIDTH) / 2.0,
            8.0,
        ));
    }
    Ok(true)
}

/// Shows the compact tray popup near the bottom-right corner; it hides itself on blur.
pub fn show_tray_popup(app: &AppHandle) -> Result<(), String> {
    const WIDTH: f64 = 340.0;
    const HEIGHT: f64 = 460.0;
    let window = match app.get_webview_window(TRAY_POPUP) {
        Some(w) => w,
        None => {
            let w = WebviewWindowBuilder::new(app, TRAY_POPUP, app_url("tray"))
                .title("Poolb Mail")
                .inner_size(WIDTH, HEIGHT)
                .decorations(false)
                .transparent(true)
                .resizable(false)
                .always_on_top(true)
                .skip_taskbar(true)
                .visible(false)
                .build()
                .map_err(err)?;
            let handle = w.clone();
            w.on_window_event(move |event| {
                if let tauri::WindowEvent::Focused(false) = event {
                    let _ = handle.hide();
                }
            });
            w
        }
    };
    if let Ok(Some(monitor)) = window.primary_monitor() {
        let scale = monitor.scale_factor();
        let screen_w = f64::from(monitor.size().width) / scale;
        let screen_h = f64::from(monitor.size().height) / scale;
        let _ = window.set_size(LogicalSize::new(WIDTH, HEIGHT));
        let _ = window.set_position(LogicalPosition::new(
            screen_w - WIDTH - 12.0,
            screen_h - HEIGHT - 56.0,
        ));
    }
    window.show().map_err(err)?;
    window.set_focus().map_err(err)?;
    Ok(())
}

/// Restores and focuses the main window.
pub fn show_main(app: &AppHandle) {
    if let Some(w) = app.get_webview_window(MAIN) {
        let _ = w.unminimize();
        let _ = w.show();
        let _ = w.set_focus();
    }
}

/// Hides the main window into the system tray (used by `--background` startup).
pub fn hide_main(app: &AppHandle) {
    if let Some(w) = app.get_webview_window(MAIN) {
        let _ = w.hide();
    }
}
