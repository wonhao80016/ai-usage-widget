mod autostart;
mod commands;
mod config;
mod poller;
// Public: the adapter layer is the extension surface for new providers, and
// exporting it keeps not-yet-wired trait methods out of dead_code warnings.
pub mod provider;
mod shortcut;
mod state;
mod sysmon;
mod tray;
mod window;

pub use state::AppState;

use tauri::{AppHandle, Emitter, Manager, WebviewWindowBuilder};
use tauri_plugin_notification::NotificationExt;

pub fn run() {
    tauri::Builder::default()
        // A duplicate launch exits from inside this plugin, so registering it first
        // keeps the rest of the startup path from running twice.
        .plugin(tauri_plugin_single_instance::init(|app, _argv, _cwd| {
            window::set_visible(app, true);
        }))
        .plugin(tauri_plugin_autostart::init(
            tauri_plugin_autostart::MacosLauncher::LaunchAgent,
            None,
        ))
        .plugin(
            tauri_plugin_log::Builder::new()
                .level(log::LevelFilter::Info)
                .build(),
        )
        .plugin(tauri_plugin_notification::init())
        .plugin(
            tauri_plugin_global_shortcut::Builder::new()
                .with_handler(shortcut::on_shortcut)
                .build(),
        )
        .setup(|app| {
            let mut config = config::load_or_init(app.handle())?;
            config.settings.launch_at_login =
                autostart::effective_state(app.handle(), config.settings.launch_at_login);
            autostart::quote_existing_entry(app.handle(), config.settings.launch_at_login);
            let settings = config.settings.clone();
            log::info!(
                "starting v{} mode={:?} clickThrough={} poll={}s",
                env!("CARGO_PKG_VERSION"),
                settings.desktop_mode,
                settings.click_through,
                settings.poll_interval_sec
            );
            app.manage(AppState::new(config));
            // Windows are declared with `create: false` so their pages cannot invoke
            // commands before AppState is managed.
            for window_config in app.config().app.windows.iter().filter(|w| !w.create) {
                WebviewWindowBuilder::from_config(app.handle(), window_config)?.build()?;
            }

            let handle = app.handle();
            let mut problems = Vec::new();
            let tray_ready = match tray::init(handle) {
                Ok(()) => true,
                Err(e) => {
                    log::error!("tray init failed: {e}");
                    problems.push("Tray icon unavailable.".to_string());
                    false
                }
            };
            let unavailable = shortcut::register(handle);
            if !unavailable.is_empty() {
                problems.push(format!("Shortcuts unavailable: {}.", unavailable.join(", ")));
                problems.push(if tray_ready {
                    "Choose other shortcuts in Settings (tray icon menu).".to_string()
                } else {
                    "Choose other shortcuts in Settings.".to_string()
                });
            }
            window::keep_windows_alive(handle);
            if let Err(e) = window::apply_appearance(handle, &settings) {
                log::error!("apply appearance failed: {e}");
            }
            if let Err(e) = window::apply_mode(handle, settings.desktop_mode) {
                log::warn!(
                    "desktop mode {:?} unavailable, falling back to topmost: {e}",
                    settings.desktop_mode
                );
                if let Err(e) = window::apply_mode(handle, window::DesktopMode::Topmost) {
                    log::error!("fallback to topmost failed: {e}");
                }
                // In memory only: saves keep writing the configured mode, so the next
                // launch retries it. The page styles itself from this value.
                let effective = {
                    let state = app.state::<AppState>();
                    let mut config = state.config.write().expect("config lock");
                    config.settings.desktop_mode = window::DesktopMode::Topmost;
                    *state.configured_desktop_mode.lock().expect("mode lock") =
                        Some(settings.desktop_mode);
                    config.settings.clone()
                };
                tray::sync_toggles(handle);
                if let Err(e) = app.emit(commands::SETTINGS_EVENT, &effective) {
                    log::warn!("emit {} failed: {e}", commands::SETTINGS_EVENT);
                }
            }
            if let Err(e) = window::keep_main_window_pinned(handle) {
                log::error!("pin setup failed: {e}");
            }
            if !problems.is_empty() {
                notify_startup_problems(handle, &problems);
            }
            poller::spawn(app.handle().clone());
            sysmon::spawn(app.handle().clone());
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            commands::get_snapshots,
            commands::get_settings,
            commands::get_config_path,
            commands::refresh_now,
            commands::set_desktop_mode,
            commands::update_settings,
            commands::resize_widget,
            commands::open_settings,
            commands::close_settings,
        ])
        .run(tauri::generate_context!())
        .expect("error while running tauri application");
}

fn notify_startup_problems(app: &AppHandle, problems: &[String]) {
    if let Err(e) = app
        .notification()
        .builder()
        .title("AI Integrity Surface started with problems")
        .body(problems.join("\n"))
        .show()
    {
        log::warn!("startup notification failed: {e}");
    }
}
