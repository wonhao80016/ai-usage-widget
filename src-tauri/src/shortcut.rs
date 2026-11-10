use tauri::{AppHandle, Manager};
use tauri_plugin_global_shortcut::{GlobalShortcutExt, Shortcut, ShortcutEvent, ShortcutState};

use crate::config::Settings;
use crate::state::AppState;
use crate::window;

fn current_settings(app: &AppHandle) -> Settings {
    app.state::<AppState>()
        .config
        .read()
        .expect("config lock")
        .settings
        .clone()
}

fn wanted(settings: &Settings) -> Result<Vec<Shortcut>, String> {
    Ok(vec![
        parse(&settings.toggle_shortcut)?,
        parse(&settings.settings_shortcut)?,
    ])
}

pub fn register(app: &AppHandle) -> Result<(), Box<dyn std::error::Error>> {
    for shortcut in wanted(&current_settings(app))? {
        app.global_shortcut().register(shortcut)?;
    }
    Ok(())
}

// New shortcuts are registered before old ones are released so a failure
// never leaves the app without its escape hatches.
pub fn sync(app: &AppHandle, from: &Settings, to: &Settings) -> Result<(), Box<dyn std::error::Error>> {
    let next = wanted(to)?;
    let previous = wanted(from).unwrap_or_default();
    for shortcut in &next {
        if !previous.contains(shortcut) {
            app.global_shortcut().register(*shortcut)?;
        }
    }
    for shortcut in &previous {
        if !next.contains(shortcut) {
            if let Err(e) = app.global_shortcut().unregister(*shortcut) {
                log::warn!("unregister {shortcut:?} failed: {e}");
            }
        }
    }
    Ok(())
}

fn parse(spec: &str) -> Result<Shortcut, String> {
    spec.parse()
        .map_err(|e| format!("invalid shortcut {spec:?}: {e}"))
}

pub fn on_shortcut(app: &AppHandle, shortcut: &Shortcut, event: ShortcutEvent) {
    if event.state() != ShortcutState::Pressed {
        return;
    }
    let settings = current_settings(app);
    if parse(&settings.settings_shortcut).ok().as_ref() == Some(shortcut) {
        if let Err(e) = window::show_settings(app) {
            log::warn!("open settings via shortcut failed: {e}");
        }
    } else if parse(&settings.toggle_shortcut).ok().as_ref() == Some(shortcut) {
        window::toggle_visible(app);
    }
}
