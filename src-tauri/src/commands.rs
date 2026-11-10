use tauri::{AppHandle, Emitter, State};

use crate::autostart;
use crate::config::{self, Settings};
use crate::poller::AccountSnapshot;
use crate::shortcut;
use crate::state::AppState;
use crate::window::{self, DesktopMode};

pub const SETTINGS_EVENT: &str = "settings-updated";

#[tauri::command]
pub fn get_snapshots(state: State<'_, AppState>) -> Vec<AccountSnapshot> {
    state.snapshots.read().expect("snapshots lock").clone()
}

#[tauri::command]
pub fn get_settings(state: State<'_, AppState>) -> Settings {
    state.config.read().expect("config lock").settings.clone()
}

#[tauri::command]
pub fn get_config_path(app: AppHandle) -> Result<String, String> {
    config::config_path(&app)
        .map(|p| p.display().to_string())
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub fn refresh_now(state: State<'_, AppState>) {
    state.refresh_requested.notify_one();
}

#[tauri::command]
pub fn set_desktop_mode(
    app: AppHandle,
    state: State<'_, AppState>,
    mode: DesktopMode,
) -> Result<(), String> {
    let mut settings = state.config.read().expect("config lock").settings.clone();
    settings.desktop_mode = mode;
    apply_and_save(&app, &state, settings)?;
    crate::tray::sync_toggles(&app);
    Ok(())
}

#[tauri::command]
pub fn update_settings(
    app: AppHandle,
    state: State<'_, AppState>,
    settings: Settings,
) -> Result<(), String> {
    apply_and_save(&app, &state, settings)?;
    crate::tray::sync_toggles(&app);
    Ok(())
}

pub fn apply_and_save(app: &AppHandle, state: &AppState, settings: Settings) -> Result<(), String> {
    settings.validate()?;
    let old = state.config.read().expect("config lock").settings.clone();

    apply(app, &old, &settings).map_err(|e| {
        if let Err(rollback) = apply(app, &settings, &old) {
            log::error!("settings rollback failed: {rollback}");
        }
        e
    })?;

    let persisted = {
        let mut config = state.config.write().expect("config lock");
        config.settings = settings.clone();
        config.clone()
    };
    if let Err(e) = app.emit(SETTINGS_EVENT, &settings) {
        log::warn!("emit {SETTINGS_EVENT} failed: {e}");
    }
    if old.poll_interval_sec != settings.poll_interval_sec {
        state.refresh_requested.notify_one();
    }
    config::save(app, &persisted).map_err(|e| format!("settings applied but not saved: {e}"))?;
    Ok(())
}

// Ordered so the steps most likely to fail (autostart registration, mode
// switch) run before the shortcut swap, keeping rollback paths short.
fn apply(app: &AppHandle, from: &Settings, to: &Settings) -> Result<(), String> {
    window::apply_appearance(app, to).map_err(|e| e.to_string())?;
    if from.launch_at_login != to.launch_at_login {
        autostart::sync(app, to.launch_at_login)?;
    }
    if from.desktop_mode != to.desktop_mode {
        window::apply_mode(app, to.desktop_mode).map_err(|e| e.to_string())?;
    }
    if from.toggle_shortcut != to.toggle_shortcut
        || from.settings_shortcut != to.settings_shortcut
    {
        shortcut::sync(app, from, to).map_err(|e| e.to_string())?;
    }
    Ok(())
}

#[tauri::command]
pub fn resize_widget(app: AppHandle, state: State<'_, AppState>, height: u32) -> Result<(), String> {
    let width = state.config.read().expect("config lock").settings.widget_width;
    window::resize_height(&app, width, height).map_err(|e| e.to_string())
}

#[tauri::command]
pub fn open_settings(app: AppHandle) -> Result<(), String> {
    window::show_settings(&app).map_err(|e| e.to_string())
}

#[tauri::command]
pub fn close_settings(app: AppHandle) -> Result<(), String> {
    window::hide_settings(&app).map_err(|e| e.to_string())
}
