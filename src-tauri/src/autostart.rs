use tauri::AppHandle;
use tauri_plugin_autostart::ManagerExt;

// Dev and installed builds share one Run value name, so a dev build must not
// write or delete it.
pub fn sync(app: &AppHandle, enabled: bool) -> Result<(), String> {
    if cfg!(debug_assertions) {
        return Err(
            "launch at login is managed by the installed build; a dev build leaves the startup entry unchanged"
                .into(),
        );
    }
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
    // auto-launch writes the Run value before the StartupApproved flag, so a
    // late failure leaves a Run value behind that must not outlive the error.
    if let Err(e) = manager.enable() {
        if let Err(cleanup) = manager.disable() {
            log::warn!("cannot remove partial autostart entry: {cleanup}");
        }
        return Err(e.to_string());
    }
    if let Err(e) = quote_run_command(app) {
        log::warn!("cannot quote autostart command: {e}");
    }
    Ok(())
}

// An enabled Run value can still hold the unquoted path auto-launch writes, so
// installed builds rewrite it on startup.
pub fn quote_existing_entry(app: &AppHandle, enabled: bool) {
    if cfg!(debug_assertions) || !enabled {
        return;
    }
    match run_command_is_quoted(app) {
        Ok(true) => {}
        Ok(false) => match quote_run_command(app) {
            Ok(()) => log::info!("quoted existing autostart command"),
            Err(e) => log::warn!("cannot quote existing autostart command: {e}"),
        },
        Err(e) => log::warn!("cannot read autostart command: {e}"),
    }
}

#[cfg(windows)]
const RUN_KEY: &str = r"SOFTWARE\Microsoft\Windows\CurrentVersion\Run";

// auto-launch writes the executable path unquoted, and the install directory
// contains spaces. The value name and the empty argument list must match what
// tauri_plugin_autostart::init is given in lib.rs.
#[cfg(windows)]
fn quote_run_command(app: &AppHandle) -> std::io::Result<()> {
    use winreg::enums::{HKEY_CURRENT_USER, KEY_SET_VALUE};
    use winreg::RegKey;

    let exe = std::env::current_exe()?;
    RegKey::predef(HKEY_CURRENT_USER)
        .open_subkey_with_flags(RUN_KEY, KEY_SET_VALUE)?
        .set_value(&app.package_info().name, &format!("\"{}\"", exe.display()))
}

#[cfg(windows)]
fn run_command_is_quoted(app: &AppHandle) -> std::io::Result<bool> {
    use winreg::enums::{HKEY_CURRENT_USER, KEY_READ};
    use winreg::RegKey;

    let command: String = RegKey::predef(HKEY_CURRENT_USER)
        .open_subkey_with_flags(RUN_KEY, KEY_READ)?
        .get_value(&app.package_info().name)?;
    Ok(command.starts_with('"'))
}

#[cfg(not(windows))]
fn quote_run_command(_app: &AppHandle) -> std::io::Result<()> {
    Ok(())
}

#[cfg(not(windows))]
fn run_command_is_quoted(_app: &AppHandle) -> std::io::Result<bool> {
    Ok(true)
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
