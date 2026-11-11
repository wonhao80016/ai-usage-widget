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
    let result = apply_and_save(&app, &state, settings);
    crate::tray::sync_toggles(&app);
    result
}

#[tauri::command]
pub fn update_settings(
    app: AppHandle,
    state: State<'_, AppState>,
    settings: Settings,
) -> Result<(), String> {
    let result = apply_and_save(&app, &state, settings);
    crate::tray::sync_toggles(&app);
    result
}

pub fn apply_and_save(app: &AppHandle, state: &AppState, settings: Settings) -> Result<(), String> {
    settings.validate()?;
    let old = state.config.read().expect("config lock").settings.clone();

    apply(app, &old, &settings)?;

    let persisted = {
        let mut config = state.config.write().expect("config lock");
        config.settings = settings.clone();
        let mut configured = state.configured_desktop_mode.lock().expect("mode lock");
        let mut persisted = config.clone();
        persisted.settings = settings_to_persist(&old, &settings, &mut configured);
        persisted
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

// The saved mode survives a startup fallback until the user changes the mode.
fn settings_to_persist(
    old: &Settings,
    new: &Settings,
    configured_mode: &mut Option<DesktopMode>,
) -> Settings {
    if old.desktop_mode != new.desktop_mode {
        *configured_mode = None;
    }
    let mut persisted = new.clone();
    if let Some(mode) = *configured_mode {
        persisted.desktop_mode = mode;
    }
    persisted
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Step {
    Appearance,
    Autostart,
    Mode,
    Shortcuts,
}

// Ordered so the steps most likely to fail (autostart registration, mode
// switch) run before the shortcut swap, keeping rollback paths short.
// `shortcuts_missing` retries shortcuts that failed to register earlier.
fn planned_steps(from: &Settings, to: &Settings, shortcuts_missing: bool) -> Vec<Step> {
    let mut steps = vec![Step::Appearance];
    if from.launch_at_login != to.launch_at_login {
        steps.push(Step::Autostart);
    }
    if from.desktop_mode != to.desktop_mode {
        steps.push(Step::Mode);
    }
    if shortcuts_missing
        || from.toggle_shortcut != to.toggle_shortcut
        || from.settings_shortcut != to.settings_shortcut
    {
        steps.push(Step::Shortcuts);
    }
    steps
}

fn apply(app: &AppHandle, from: &Settings, to: &Settings) -> Result<(), String> {
    let steps = planned_steps(from, to, shortcut::any_unregistered(app, to));
    run_with_rollback(&steps, |step, forward| {
        let (current, target) = if forward { (from, to) } else { (to, from) };
        run_step(app, step, current, target)
    })
}

// These steps can fail after changing window state. Reapplying the previous
// value is safe for both: attach and detach tolerate repeated calls.
fn undoes_own_failure(step: Step) -> bool {
    matches!(step, Step::Appearance | Step::Mode)
}

// Undoes completed steps newest first, starting with the failed step when it can
// stop halfway; autostart and shortcut sync restore their own state on failure.
fn run_with_rollback(
    steps: &[Step],
    mut run: impl FnMut(Step, bool) -> Result<(), String>,
) -> Result<(), String> {
    for (index, &step) in steps.iter().enumerate() {
        if let Err(e) = run(step, true) {
            let undo_count = if undoes_own_failure(step) { index + 1 } else { index };
            for &undo in steps[..undo_count].iter().rev() {
                if let Err(rollback) = run(undo, false) {
                    log::error!("settings rollback of {undo:?} failed: {rollback}");
                }
            }
            return Err(e);
        }
    }
    Ok(())
}

fn run_step(app: &AppHandle, step: Step, current: &Settings, target: &Settings) -> Result<(), String> {
    match step {
        Step::Appearance => window::apply_appearance(app, target).map_err(|e| e.to_string()),
        Step::Autostart => autostart::sync(app, target.launch_at_login),
        Step::Mode => window::apply_mode(app, target.desktop_mode).map_err(|e| e.to_string()),
        Step::Shortcuts => shortcut::sync(app, current, target),
    }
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

#[cfg(test)]
mod tests {
    use super::*;

    fn record(steps: &[Step], failing: Step) -> (Result<(), String>, Vec<(Step, bool)>) {
        let mut calls = Vec::new();
        let result = run_with_rollback(steps, |step, forward| {
            calls.push((step, forward));
            if forward && step == failing {
                Err(format!("{step:?} failed"))
            } else {
                Ok(())
            }
        });
        (result, calls)
    }

    #[test]
    fn plans_only_changed_steps() {
        let from = Settings::default();
        assert_eq!(planned_steps(&from, &from, false), vec![Step::Appearance]);
        let to = Settings {
            desktop_mode: DesktopMode::Wallpaper,
            settings_shortcut: "ctrl+alt+k".into(),
            ..Settings::default()
        };
        assert_eq!(
            planned_steps(&from, &to, false),
            vec![Step::Appearance, Step::Mode, Step::Shortcuts]
        );
    }

    #[test]
    fn plans_shortcut_retry_when_registration_is_missing() {
        let same = Settings::default();
        assert_eq!(
            planned_steps(&same, &same, true),
            vec![Step::Appearance, Step::Shortcuts]
        );
    }

    #[test]
    fn failed_mode_is_rolled_back_with_completed_steps() {
        let steps = [Step::Appearance, Step::Autostart, Step::Mode, Step::Shortcuts];
        let (result, calls) = record(&steps, Step::Mode);
        assert!(result.is_err());
        assert_eq!(
            calls,
            vec![
                (Step::Appearance, true),
                (Step::Autostart, true),
                (Step::Mode, true),
                (Step::Mode, false),
                (Step::Autostart, false),
                (Step::Appearance, false),
            ]
        );
    }

    #[test]
    fn failed_shortcut_sync_is_not_rolled_back() {
        let (_, calls) = record(&[Step::Appearance, Step::Shortcuts], Step::Shortcuts);
        assert_eq!(
            calls,
            vec![
                (Step::Appearance, true),
                (Step::Shortcuts, true),
                (Step::Appearance, false),
            ]
        );
    }

    #[test]
    fn failed_autostart_is_not_rolled_back() {
        let steps = [Step::Appearance, Step::Autostart, Step::Mode];
        let (result, calls) = record(&steps, Step::Autostart);
        assert!(result.is_err());
        assert_eq!(
            calls,
            vec![
                (Step::Appearance, true),
                (Step::Autostart, true),
                (Step::Appearance, false),
            ]
        );
    }

    #[test]
    fn completed_steps_roll_back_newest_first() {
        let steps = [Step::Appearance, Step::Autostart, Step::Mode, Step::Shortcuts];
        let (_, calls) = record(&steps, Step::Shortcuts);
        assert_eq!(
            &calls[4..],
            &[
                (Step::Mode, false),
                (Step::Autostart, false),
                (Step::Appearance, false),
            ]
        );
    }

    #[test]
    fn failed_appearance_is_reapplied() {
        let (_, calls) = record(&[Step::Appearance, Step::Mode], Step::Appearance);
        assert_eq!(calls, vec![(Step::Appearance, true), (Step::Appearance, false)]);
    }

    #[test]
    fn persists_configured_mode_until_user_changes_mode() {
        let fallback = Settings::default();
        let mut configured = Some(DesktopMode::Wallpaper);

        let widened = Settings { widget_width: 400, ..fallback.clone() };
        let saved = settings_to_persist(&fallback, &widened, &mut configured);
        assert_eq!(saved.desktop_mode, DesktopMode::Wallpaper);
        assert_eq!(saved.widget_width, 400);
        assert_eq!(configured, Some(DesktopMode::Wallpaper));

        let switched = Settings { desktop_mode: DesktopMode::Wallpaper, ..widened.clone() };
        let saved = settings_to_persist(&widened, &switched, &mut configured);
        assert_eq!(saved.desktop_mode, DesktopMode::Wallpaper);
        assert_eq!(configured, None);

        let back = Settings { desktop_mode: DesktopMode::Topmost, ..switched.clone() };
        let saved = settings_to_persist(&switched, &back, &mut configured);
        assert_eq!(saved.desktop_mode, DesktopMode::Topmost);
    }
}
