use tauri::AppHandle;
use tauri_plugin_autostart::ManagerExt;

pub fn sync(app: &AppHandle, enabled: bool) -> Result<(), String> {
    let manager = app.autolaunch();
    if !enabled {
        if let Err(e) = manager.disable() {
            // auto-launch reports an error when the registry value is already gone.
            if manager.is_enabled().unwrap_or(false) {
                return Err(e.to_string());
            }
            log::debug!("autostart entry already absent: {e}");
        }
        return Ok(());
    }
    if cfg!(debug_assertions) {
        return Err(
            "launch at login registers the running executable; turn it on from the installed build, not from a dev build"
                .into(),
        );
    }
    manager.enable().map_err(|e| e.to_string())
}

// Windows keeps its own enable/disable state under StartupApproved, so the stored
// setting goes stale whenever the user flips it in Task Manager.
pub fn effective_state(app: &AppHandle, configured: bool) -> bool {
    match app.autolaunch().is_enabled() {
        Ok(enabled) => enabled,
        Err(e) => {
            log::warn!("cannot read autostart state: {e}");
            configured
        }
    }
}
