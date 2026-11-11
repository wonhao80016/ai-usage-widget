mod anchor;
pub mod workerw;

use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Emitter, LogicalSize, Manager, WebviewWindow};

use crate::config::Settings;

pub const MAIN_WINDOW: &str = "main";
pub const SETTINGS_WINDOW: &str = "settings";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum DesktopMode {
    Topmost,
    Wallpaper,
}

#[derive(Debug, thiserror::Error)]
pub enum WindowError {
    #[error("window {0:?} not found")]
    NotFound(&'static str),
    #[error(transparent)]
    Tauri(#[from] tauri::Error),
    #[error(transparent)]
    WorkerW(#[from] workerw::WorkerWError),
}

fn main_window(app: &AppHandle) -> Result<WebviewWindow, WindowError> {
    app.get_webview_window(MAIN_WINDOW)
        .ok_or(WindowError::NotFound(MAIN_WINDOW))
}

fn settings_window(app: &AppHandle) -> Result<WebviewWindow, WindowError> {
    app.get_webview_window(SETTINGS_WINDOW)
        .ok_or(WindowError::NotFound(SETTINGS_WINDOW))
}

// May fail after the window has already been attached or detached; callers
// recover by applying a known mode again, which is safe to repeat.
pub fn apply_mode(app: &AppHandle, mode: DesktopMode) -> Result<(), WindowError> {
    let win = main_window(app)?;
    log::info!("applying desktop mode {mode:?}");
    match mode {
        DesktopMode::Topmost => {
            workerw::detach(&win)?;
            win.set_always_on_top(true)?;
            win.show()?;
            win.set_focus()?;
        }
        DesktopMode::Wallpaper => {
            workerw::attach(&win)?;
            sync_wallpaper_corners(&win);
            win.set_always_on_top(false)?;
        }
    }
    anchor::pin_top_right(&win)?;
    Ok(())
}

pub const MIN_WIDGET_HEIGHT: u32 = 40;
pub const MAX_WIDGET_HEIGHT: u32 = 2000;

// Height is owned by the webview (it reports its content height through
// `resize_height`), so only the width is taken from settings here.
pub fn apply_appearance(app: &AppHandle, settings: &Settings) -> Result<(), WindowError> {
    let win = main_window(app)?;
    let height = win.inner_size()?.to_logical::<u32>(win.scale_factor()?).height;
    win.set_size(LogicalSize::new(
        settings.widget_width,
        height.clamp(MIN_WIDGET_HEIGHT, MAX_WIDGET_HEIGHT),
    ))?;
    win.set_ignore_cursor_events(settings.click_through)?;
    Ok(())
}

pub fn resize_height(app: &AppHandle, width: u32, height: u32) -> Result<(), WindowError> {
    let win = main_window(app)?;
    win.set_size(LogicalSize::new(
        width,
        height.clamp(MIN_WIDGET_HEIGHT, MAX_WIDGET_HEIGHT),
    ))?;
    Ok(())
}

pub fn set_visible(app: &AppHandle, visible: bool) {
    if let Ok(win) = main_window(app) {
        let result = if visible { win.show() } else { win.hide() };
        if let Err(e) = result {
            log::warn!("set_visible({visible}) failed: {e}");
        }
    }
}

pub fn toggle_visible(app: &AppHandle) {
    if let Ok(win) = main_window(app) {
        match win.is_visible() {
            Ok(v) => set_visible(app, !v),
            Err(e) => log::warn!("is_visible failed: {e}"),
        }
    }
}

pub const SETTINGS_OPENED_EVENT: &str = "settings-opened";

// The page drops unsaved edits on this event, so it is sent only when a hidden
// window is reopened, never while the user may be editing.
pub fn show_settings(app: &AppHandle) -> Result<(), WindowError> {
    let win = settings_window(app)?;
    if !win.is_visible().unwrap_or(false) {
        if let Err(e) = app.emit_to(SETTINGS_WINDOW, SETTINGS_OPENED_EVENT, ()) {
            log::warn!("emit {SETTINGS_OPENED_EVENT} failed: {e}");
        }
    }
    win.show()?;
    win.set_focus()?;
    Ok(())
}

pub fn hide_settings(app: &AppHandle) -> Result<(), WindowError> {
    settings_window(app)?.hide()?;
    Ok(())
}

// Must match --radius in src/styles.css.
const CORNER_RADIUS_LOGICAL: f64 = 10.0;

fn sync_wallpaper_corners(win: &WebviewWindow) {
    let result = win
        .scale_factor()
        .map_err(WindowError::from)
        .and_then(|scale| {
            let radius = (CORNER_RADIUS_LOGICAL * scale).round() as i32;
            Ok(workerw::sync_corner_region(win, radius)?)
        });
    if let Err(e) = result {
        log::warn!("sync wallpaper corners failed: {e}");
    }
}

const PIN_RECHECK_INTERVAL: std::time::Duration = std::time::Duration::from_secs(2);

// Window events alone miss display-topology changes while the widget is a
// WorkerW child, so a periodic recheck backs them up.
pub fn keep_main_window_pinned(app: &AppHandle) -> Result<(), WindowError> {
    let win = main_window(app)?;
    let target = win.clone();
    win.on_window_event(move |event| {
        let resized = matches!(
            event,
            tauri::WindowEvent::Resized(_) | tauri::WindowEvent::ScaleFactorChanged { .. }
        );
        if resized {
            sync_wallpaper_corners(&target);
        }
        if resized || matches!(event, tauri::WindowEvent::Moved(_)) {
            if let Err(e) = anchor::pin_top_right(&target) {
                log::warn!("pin widget failed: {e}");
            }
        }
    });
    std::thread::spawn(move || loop {
        std::thread::sleep(PIN_RECHECK_INTERVAL);
        if let Err(e) = anchor::pin_top_right(&win) {
            log::warn!("pin widget recheck failed: {e}");
        }
    });
    Ok(())
}

// Windows are declared once in tauri.conf.json and never recreated; closing one
// (for example with Alt+F4) would destroy it, so close requests become hide.
pub fn keep_windows_alive(app: &AppHandle) {
    for label in [MAIN_WINDOW, SETTINGS_WINDOW] {
        match app.get_webview_window(label) {
            Some(win) => hide_on_close(&win),
            None => log::error!("close-to-hide setup failed: window {label:?} not found"),
        }
    }
}

fn hide_on_close(win: &WebviewWindow) {
    let target = win.clone();
    win.on_window_event(move |event| {
        if let tauri::WindowEvent::CloseRequested { api, .. } = event {
            api.prevent_close();
            if let Err(e) = target.hide() {
                log::warn!("hide {} on close failed: {e}", target.label());
            }
        }
    });
}
