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

use tauri::{Emitter, Manager, WebviewWindowBuilder};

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

            tray::init(app.handle())?;
            shortcut::register(app.handle())?;
            window::keep_settings_window_alive(app.handle())?;
            window::apply_appearance(app.handle(), &settings)?;
            if let Err(e) = window::apply_mode(app.handle(), settings.desktop_mode) {
                log::warn!(
                    "desktop mode {:?} unavailable, falling back to topmost: {e}",
                    settings.desktop_mode
                );
                window::apply_mode(app.handle(), window::DesktopMode::Topmost)?;
                // In memory only, so the next launch retries the configured mode; the
                // page styles itself from this value.
                let effective = {
                    let state = app.state::<AppState>();
                    let mut config = state.config.write().expect("config lock");
                    config.settings.desktop_mode = window::DesktopMode::Topmost;
                    config.settings.clone()
                };
                tray::sync_toggles(app.handle());
                if let Err(e) = app.emit(commands::SETTINGS_EVENT, &effective) {
                    log::warn!("emit {} failed: {e}", commands::SETTINGS_EVENT);
                }
            }
            window::keep_main_window_pinned(app.handle())?;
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
