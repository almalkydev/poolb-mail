//! Native window management: Mica/Acrylic vibrancy, Settings window, Notch HUD, tray popup.

use std::path::PathBuf;

use poolb_core::{AppSettings, VibrancyMaterial};
use tauri::{
    window::Color, AppHandle, LogicalPosition, LogicalSize, Manager, WebviewUrl,
    WebviewWindowBuilder,
};

pub const MAIN: &str = "main";
pub const SETTINGS: &str = "settings";
pub const NOTCH: &str = "notch-hud";
pub const TRAY_POPUP: &str = "tray-popup";

pub const NOTCH_COLLAPSED_W: f64 = 196.0;
pub const NOTCH_COLLAPSED_H: f64 = 52.0;
pub const NOTCH_TOP_MARGIN: f64 = 6.0;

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

fn position_notch_top_center(window: &tauri::WebviewWindow, width: f64) {
    let monitor = window
        .current_monitor()
        .ok()
        .flatten()
        .or_else(|| window.primary_monitor().ok().flatten());
    if let Some(monitor) = monitor {
        let scale = monitor.scale_factor().max(1.0);
        let screen_w = f64::from(monitor.size().width) / scale;
        let origin_x = f64::from(monitor.position().x) / scale;
        let origin_y = f64::from(monitor.position().y) / scale;
        let _ = window.set_position(LogicalPosition::new(
            origin_x + (screen_w - width) / 2.0,
            origin_y + NOTCH_TOP_MARGIN,
        ));
    }
}

fn ensure_notch_window(app: &AppHandle) -> Result<tauri::WebviewWindow, String> {
    if let Some(w) = app.get_webview_window(NOTCH) {
        return Ok(w);
    }
    let window = WebviewWindowBuilder::new(app, NOTCH, app_url("notch"))
        .title("Poolb Notch")
        .inner_size(NOTCH_COLLAPSED_W, NOTCH_COLLAPSED_H)
        .decorations(false)
        .transparent(true)
        .shadow(false)
        .background_color(Color(0, 0, 0, 0))
        .resizable(false)
        .always_on_top(true)
        .skip_taskbar(true)
        .focused(false)
        .build()
        .map_err(err)?;
    let _ = window.set_background_color(Some(Color(0, 0, 0, 0)));
    position_notch_top_center(&window, NOTCH_COLLAPSED_W);
    Ok(window)
}

/// Toggles the borderless, transparent, always-on-top Notch HUD. Returns `true` when visible.
pub fn toggle_notch(app: &AppHandle) -> Result<bool, String> {
    if let Some(w) = app.get_webview_window(NOTCH) {
        if w.is_visible().map_err(err)? {
            w.hide().map_err(err)?;
            return Ok(false);
        }
        let _ = w.set_background_color(Some(Color(0, 0, 0, 0)));
        w.show().map_err(err)?;
        return Ok(true);
    }
    let _ = ensure_notch_window(app)?;
    Ok(true)
}

/// Ensures the Notch HUD exists and is visible without toggling it off.
pub fn show_notch(app: &AppHandle) -> Result<(), String> {
    let w = ensure_notch_window(app)?;
    let _ = w.set_background_color(Some(Color(0, 0, 0, 0)));
    w.show().map_err(err)?;
    Ok(())
}

/// Hides the Notch HUD if open.
pub fn hide_notch(app: &AppHandle) -> Result<(), String> {
    if let Some(w) = app.get_webview_window(NOTCH) {
        w.hide().map_err(err)?;
    }
    Ok(())
}

/// Resizes and top-centers the Notch HUD tightly around its collapsed pill or expanded card
/// so it never clips content or leaves a large click-blocking box over other Windows apps.
pub fn resize_notch(app: &AppHandle, width: f64, height: f64) -> Result<(), String> {
    let Some(w) = app.get_webview_window(NOTCH) else {
        return Ok(());
    };
    let clamped_w = width.clamp(140.0, 520.0);
    let clamped_h = height.clamp(44.0, 340.0);
    w.set_size(LogicalSize::new(clamped_w, clamped_h))
        .map_err(err)?;
    position_notch_top_center(&w, clamped_w);
    Ok(())
}

/// Shows the compact tray popup near the bottom-right corner; it hides itself on blur.
pub fn show_tray_popup(app: &AppHandle) -> Result<(), String> {
    const WIDTH: f64 = 348.0;
    const HEIGHT: f64 = 468.0;
    let window = match app.get_webview_window(TRAY_POPUP) {
        Some(w) => w,
        None => {
            let w = WebviewWindowBuilder::new(app, TRAY_POPUP, app_url("tray"))
                .title("Poolb Mail")
                .inner_size(WIDTH, HEIGHT)
                .decorations(false)
                .transparent(true)
                .shadow(false)
                .background_color(Color(0, 0, 0, 0))
                .resizable(false)
                .always_on_top(true)
                .skip_taskbar(true)
                .visible(false)
                .build()
                .map_err(err)?;
            let _ = w.set_background_color(Some(Color(0, 0, 0, 0)));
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
        let scale = monitor.scale_factor().max(1.0);
        let screen_w = f64::from(monitor.size().width) / scale;
        let screen_h = f64::from(monitor.size().height) / scale;
        let origin_x = f64::from(monitor.position().x) / scale;
        let origin_y = f64::from(monitor.position().y) / scale;
        let _ = window.set_size(LogicalSize::new(WIDTH, HEIGHT));
        let _ = window.set_position(LogicalPosition::new(
            origin_x + screen_w - WIDTH - 12.0,
            origin_y + screen_h - HEIGHT - 56.0,
        ));
    }
    let _ = window.set_background_color(Some(Color(0, 0, 0, 0)));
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
