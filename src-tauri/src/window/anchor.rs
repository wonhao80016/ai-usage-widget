use tauri::{Monitor, PhysicalPosition, WebviewWindow};

use super::{workerw, WindowError};

const EDGE_MARGIN_LOGICAL: f64 = 12.0;

// Prefers the built-in panel so plugging in an external monitor (which may
// become primary) does not move the widget off the laptop screen.
fn target_monitor(win: &WebviewWindow) -> Result<Option<Monitor>, WindowError> {
    if let Some(name) = internal_display::gdi_device_name() {
        if let Some(m) = win
            .available_monitors()?
            .into_iter()
            .find(|m| m.name().is_some_and(|n| n.eq_ignore_ascii_case(&name)))
        {
            return Ok(Some(m));
        }
    }
    Ok(win.primary_monitor()?)
}

// Idempotent so it can run from Moved events without feedback loops.
pub fn pin_top_right(win: &WebviewWindow) -> Result<(), WindowError> {
    let Some(monitor) = target_monitor(win)? else {
        return Ok(());
    };
    let area = monitor.work_area();
    let margin = (EDGE_MARGIN_LOGICAL * monitor.scale_factor()).round() as i32;
    let size = win.outer_size()?;
    let target = PhysicalPosition::new(
        area.position.x + area.size.width as i32 - size.width as i32 - margin,
        area.position.y + margin,
    );
    if win.outer_position()? == target {
        return Ok(());
    }
    workerw::move_to_screen(win, target.x, target.y)?;
    Ok(())
}

#[cfg(windows)]
mod internal_display {
    use windows::Win32::Devices::Display::{
        DisplayConfigGetDeviceInfo, GetDisplayConfigBufferSizes, QueryDisplayConfig,
        DISPLAYCONFIG_DEVICE_INFO_GET_SOURCE_NAME, DISPLAYCONFIG_MODE_INFO,
        DISPLAYCONFIG_OUTPUT_TECHNOLOGY_DISPLAYPORT_EMBEDDED,
        DISPLAYCONFIG_OUTPUT_TECHNOLOGY_INTERNAL, DISPLAYCONFIG_OUTPUT_TECHNOLOGY_UDI_EMBEDDED,
        DISPLAYCONFIG_PATH_INFO, DISPLAYCONFIG_SOURCE_DEVICE_NAME, QDC_ONLY_ACTIVE_PATHS,
    };
    use windows::Win32::Foundation::{ERROR_INSUFFICIENT_BUFFER, ERROR_SUCCESS};

    const QUERY_ATTEMPTS: u32 = 3;

    // The topology can change between the size query and the fetch, which
    // surfaces as ERROR_INSUFFICIENT_BUFFER and requires re-sizing.
    unsafe fn query_active_paths() -> Option<Vec<DISPLAYCONFIG_PATH_INFO>> {
        for _ in 0..QUERY_ATTEMPTS {
            let mut path_count = 0u32;
            let mut mode_count = 0u32;
            if GetDisplayConfigBufferSizes(QDC_ONLY_ACTIVE_PATHS, &mut path_count, &mut mode_count)
                != ERROR_SUCCESS
            {
                return None;
            }
            let mut paths = vec![DISPLAYCONFIG_PATH_INFO::default(); path_count as usize];
            let mut modes = vec![DISPLAYCONFIG_MODE_INFO::default(); mode_count as usize];
            let status = QueryDisplayConfig(
                QDC_ONLY_ACTIVE_PATHS,
                &mut path_count,
                paths.as_mut_ptr(),
                &mut mode_count,
                modes.as_mut_ptr(),
                None,
            );
            if status == ERROR_SUCCESS {
                paths.truncate(path_count as usize);
                return Some(paths);
            }
            if status != ERROR_INSUFFICIENT_BUFFER {
                return None;
            }
        }
        None
    }

    // Returns the GDI name (e.g. `\\.\DISPLAY1`) of the active built-in panel,
    // which is what tao reports as the monitor name.
    pub fn gdi_device_name() -> Option<String> {
        unsafe {
            let paths = query_active_paths()?;
            let path = paths.iter().find(|p| {
                matches!(
                    p.targetInfo.outputTechnology,
                    DISPLAYCONFIG_OUTPUT_TECHNOLOGY_INTERNAL
                        | DISPLAYCONFIG_OUTPUT_TECHNOLOGY_DISPLAYPORT_EMBEDDED
                        | DISPLAYCONFIG_OUTPUT_TECHNOLOGY_UDI_EMBEDDED
                )
            })?;

            let mut source = DISPLAYCONFIG_SOURCE_DEVICE_NAME::default();
            source.header.r#type = DISPLAYCONFIG_DEVICE_INFO_GET_SOURCE_NAME;
            source.header.size = std::mem::size_of::<DISPLAYCONFIG_SOURCE_DEVICE_NAME>() as u32;
            source.header.adapterId = path.sourceInfo.adapterId;
            source.header.id = path.sourceInfo.id;
            if DisplayConfigGetDeviceInfo(&mut source.header) != 0 {
                return None;
            }
            let name = &source.viewGdiDeviceName;
            let len = name.iter().position(|&c| c == 0).unwrap_or(name.len());
            Some(String::from_utf16_lossy(&name[..len]))
        }
    }
}

#[cfg(not(windows))]
mod internal_display {
    pub fn gdi_device_name() -> Option<String> {
        None
    }
}
