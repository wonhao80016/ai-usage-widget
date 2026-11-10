use tauri::menu::{CheckMenuItem, Menu, MenuItem, PredefinedMenuItem};
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use tauri::{AppHandle, Manager, Wry};

use crate::commands;
use crate::config::Settings;
use crate::state::AppState;
use crate::window::{self, DesktopMode};

const TRAY_ID: &str = "main-tray";

// The widget cannot be clicked while pinned to the desktop or click-through,
// so these toggles must stay reachable from the tray.
pub struct TrayToggles {
    topmost: CheckMenuItem<Wry>,
    click_through: CheckMenuItem<Wry>,
}

impl TrayToggles {
    pub fn sync(&self, settings: &Settings) {
        let _ = self
            .topmost
            .set_checked(settings.desktop_mode == DesktopMode::Topmost);
        let _ = self.click_through.set_checked(settings.click_through);
    }
}

pub fn init(app: &AppHandle) -> Result<(), Box<dyn std::error::Error>> {
    let settings = app
        .state::<AppState>()
        .config
        .read()
        .expect("config lock")
        .settings
        .clone();

    let show = MenuItem::with_id(app, "show", "Show", true, None::<&str>)?;
    let hide = MenuItem::with_id(app, "hide", "Hide", true, None::<&str>)?;
    let refresh = MenuItem::with_id(app, "refresh", "Refresh now", true, None::<&str>)?;
    let topmost = CheckMenuItem::with_id(
        app,
        "topmost",
        "Always on top",
        true,
        settings.desktop_mode == DesktopMode::Topmost,
        None::<&str>,
    )?;
    let click_through = CheckMenuItem::with_id(
        app,
        "clickthrough",
        "Click-through",
        true,
        settings.click_through,
        None::<&str>,
    )?;
    let settings_item = MenuItem::with_id(app, "settings", "Settings...", true, None::<&str>)?;
    let separator = PredefinedMenuItem::separator(app)?;
    let quit = MenuItem::with_id(app, "quit", "Quit", true, None::<&str>)?;
    let menu = Menu::with_items(
        app,
        &[
            &show,
            &hide,
            &refresh,
            &separator,
            &topmost,
            &click_through,
            &settings_item,
            &PredefinedMenuItem::separator(app)?,
            &quit,
        ],
    )?;

    *app.state::<AppState>().tray_toggles.lock().expect("tray lock") = Some(TrayToggles {
        topmost,
        click_through,
    });

    let icon = app
        .default_window_icon()
        .cloned()
        .ok_or("default window icon missing; run `npm run gen-icons`")?;

    TrayIconBuilder::with_id(TRAY_ID)
        .icon(icon)
        .tooltip("AI Integrity Surface")
        .menu(&menu)
        .show_menu_on_left_click(false)
        .on_tray_icon_event(|tray, event| {
            if let TrayIconEvent::Click {
                button: MouseButton::Left,
                button_state: MouseButtonState::Up,
                ..
            } = event
            {
                if let Err(e) = window::show_settings(tray.app_handle()) {
                    log::warn!("open settings from tray click failed: {e}");
                }
            }
        })
        .on_menu_event(|app, event| match event.id().as_ref() {
            "show" => window::set_visible(app, true),
            "hide" => window::set_visible(app, false),
            "refresh" => app.state::<AppState>().refresh_requested.notify_one(),
            "topmost" => toggle(app, |s| {
                s.desktop_mode = match s.desktop_mode {
                    DesktopMode::Topmost => DesktopMode::Wallpaper,
                    DesktopMode::Wallpaper => DesktopMode::Topmost,
                };
            }),
            "clickthrough" => toggle(app, |s| s.click_through = !s.click_through),
            "settings" => {
                if let Err(e) = window::show_settings(app) {
                    log::warn!("open settings failed: {e}");
                }
            }
            "quit" => app.exit(0),
            _ => {}
        })
        .build(app)?;
    Ok(())
}

fn toggle(app: &AppHandle, change: impl FnOnce(&mut Settings)) {
    let state = app.state::<AppState>();
    let mut settings = state.config.read().expect("config lock").settings.clone();
    change(&mut settings);
    let summary = format!(
        "mode={:?} clickThrough={}",
        settings.desktop_mode, settings.click_through
    );
    match commands::apply_and_save(app, &state, settings) {
        Ok(()) => log::info!("tray toggle applied: {summary}"),
        Err(e) => log::warn!("tray toggle failed ({summary}): {e}"),
    }
    sync_toggles(app);
}

pub fn sync_toggles(app: &AppHandle) {
    let state = app.state::<AppState>();
    let settings = state.config.read().expect("config lock").settings.clone();
    let toggles = state.tray_toggles.lock().expect("tray lock");
    if let Some(toggles) = toggles.as_ref() {
        toggles.sync(&settings);
    }
}
