#[derive(Debug, thiserror::Error)]
pub enum WorkerWError {
    #[cfg(not(windows))]
    #[error("wallpaper mode is only supported on Windows")]
    NotSupported,
    #[error("native window handle unavailable: {0}")]
    Handle(#[from] tauri::Error),
    #[error("desktop shell window (Progman) not found")]
    ProgmanNotFound,
    #[error("desktop wallpaper layer (WorkerW) not found")]
    WorkerWNotFound,
    #[error("win32 {0}")]
    Win32(String),
}

pub use imp::{attach, detach, move_to_screen, sync_corner_region};

#[cfg(windows)]
mod imp {
    use super::WorkerWError;
    use std::sync::atomic::{AtomicBool, Ordering};
    use tauri::WebviewWindow;
    use windows::core::{s, BOOL};
    use windows::Win32::Foundation::{HWND, LPARAM, POINT, RECT, WPARAM};
    use windows::Win32::Graphics::Dwm::{
        DwmSetWindowAttribute, DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_DEFAULT, DWMWCP_DONOTROUND,
        DWM_WINDOW_CORNER_PREFERENCE,
    };
    use windows::Win32::Graphics::Gdi::{
        CreateRoundRectRgn, DeleteObject, ScreenToClient, SetWindowRgn,
    };
    use windows::Win32::UI::WindowsAndMessaging::{
        EnumWindows, FindWindowA, FindWindowExA, GetAncestor, GetWindowRect, IsWindowVisible,
        SendMessageTimeoutA, SetParent, SetWindowPos, GA_PARENT, HWND_TOP, SMTO_NORMAL,
        SWP_FRAMECHANGED, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SWP_NOZORDER, SWP_SHOWWINDOW,
    };

    // Undocumented Progman message that makes the shell create the WorkerW layer
    // sitting between the wallpaper and the desktop icons.
    const WM_SPAWN_WORKERW: u32 = 0x052C;

    const FIND_WORKERW_ATTEMPTS: u32 = 3;
    const FIND_WORKERW_RETRY_MS: u64 = 100;
    const SPAWN_TIMEOUT_MS: u32 = 1000;

    static ATTACHED: AtomicBool = AtomicBool::new(false);

    // `tauri` may link a different `windows` crate version, so the HWND it hands
    // back is a distinct type; only the raw pointer inside is guaranteed common.
    fn window_handle(win: &WebviewWindow) -> Result<HWND, WorkerWError> {
        let hwnd = win.hwnd()?;
        Ok(HWND(hwnd.0 as *mut core::ffi::c_void))
    }

    fn has_desktop_icons(window: HWND) -> bool {
        unsafe {
            !FindWindowExA(Some(window), None, s!("SHELLDLL_DefView"), None)
                .unwrap_or_default()
                .is_invalid()
        }
    }

    extern "system" fn enum_worker_w(window: HWND, out_worker_w: LPARAM) -> BOOL {
        unsafe {
            if has_desktop_icons(window) {
                let worker_w = FindWindowExA(None, Some(window), s!("WorkerW"), None)
                    .unwrap_or_default();
                if !worker_w.is_invalid() && out_worker_w.0 != 0 {
                    *(out_worker_w.0 as *mut HWND) = worker_w;
                }
            }
            BOOL(1)
        }
    }

    // Windows 11 24H2 and later keep WorkerW as a child of Progman instead of a
    // top-level sibling. The child that hosts the icons must be skipped: parenting
    // to it would place the widget above the icons.
    fn find_progman_child_worker_w(progman: HWND) -> HWND {
        let mut after: Option<HWND> = None;
        loop {
            let candidate = unsafe {
                FindWindowExA(Some(progman), after, s!("WorkerW"), None).unwrap_or_default()
            };
            if candidate.is_invalid() {
                return HWND::default();
            }
            if !has_desktop_icons(candidate) {
                return candidate;
            }
            after = Some(candidate);
        }
    }

    fn find_worker_w() -> Result<HWND, WorkerWError> {
        unsafe {
            let progman =
                FindWindowA(s!("Progman"), None).map_err(|_| WorkerWError::ProgmanNotFound)?;

            for attempt in 0..FIND_WORKERW_ATTEMPTS {
                if attempt > 0 {
                    std::thread::sleep(std::time::Duration::from_millis(FIND_WORKERW_RETRY_MS));
                }

                SendMessageTimeoutA(
                    progman,
                    WM_SPAWN_WORKERW,
                    WPARAM(0xD),
                    LPARAM(0x1),
                    SMTO_NORMAL,
                    SPAWN_TIMEOUT_MS,
                    None,
                );

                let mut worker_w = HWND::default();
                let _ = EnumWindows(
                    Some(enum_worker_w),
                    LPARAM(&mut worker_w as *mut HWND as isize),
                );

                if worker_w.is_invalid() {
                    worker_w = find_progman_child_worker_w(progman);
                }

                if !worker_w.is_invalid() {
                    return Ok(worker_w);
                }
            }

            Err(WorkerWError::WorkerWNotFound)
        }
    }

    fn screen_rect(hwnd: HWND) -> Result<RECT, WorkerWError> {
        let mut rect = RECT::default();
        unsafe {
            GetWindowRect(hwnd, &mut rect)
                .map_err(|e| WorkerWError::Win32(format!("GetWindowRect: {e}")))?;
        }
        Ok(rect)
    }

    // SetParent keeps the window's client-relative position, so a screen
    // position must be re-expressed in the new parent's coordinate space
    // (the desktop layer's origin is the virtual-screen origin, often negative
    // on multi-monitor setups).
    fn move_to_screen_position(hwnd: HWND, parent: Option<HWND>, screen: &RECT) {
        let mut origin = POINT {
            x: screen.left,
            y: screen.top,
        };
        unsafe {
            if let Some(parent) = parent {
                let _ = ScreenToClient(parent, &mut origin);
            }
            let _ = SetWindowPos(
                hwnd,
                None,
                origin.x,
                origin.y,
                0,
                0,
                SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE,
            );
        }
    }

    fn set_corner_preference(hwnd: HWND, preference: DWM_WINDOW_CORNER_PREFERENCE) {
        // Best effort: the attribute does not exist before Windows 11, where
        // window corners are square anyway.
        unsafe {
            let _ = DwmSetWindowAttribute(
                hwnd,
                DWMWA_WINDOW_CORNER_PREFERENCE,
                &preference as *const _ as *const core::ffi::c_void,
                std::mem::size_of::<DWM_WINDOW_CORNER_PREFERENCE>() as u32,
            );
        }
    }

    pub fn move_to_screen(win: &WebviewWindow, x: i32, y: i32) -> Result<(), WorkerWError> {
        let hwnd = window_handle(win)?;
        // GetParent returns NULL here: SetParent does not add WS_CHILD. For a
        // top-level window GA_PARENT yields the desktop, whose client origin is (0,0).
        let parent = unsafe { GetAncestor(hwnd, GA_PARENT) };
        let parent = (!parent.is_invalid()).then_some(parent);
        let rect = RECT {
            left: x,
            top: y,
            ..Default::default()
        };
        move_to_screen_position(hwnd, parent, &rect);
        Ok(())
    }

    // DWM per-pixel transparency does not apply under WorkerW, so transparent
    // pixels would expose the opaque native surface; corners are cut instead.
    pub fn sync_corner_region(win: &WebviewWindow, radius: i32) -> Result<(), WorkerWError> {
        if !ATTACHED.load(Ordering::SeqCst) {
            return Ok(());
        }
        let hwnd = window_handle(win)?;
        let rect = screen_rect(hwnd)?;
        unsafe {
            let region = CreateRoundRectRgn(
                0,
                0,
                rect.right - rect.left + 1,
                rect.bottom - rect.top + 1,
                radius * 2,
                radius * 2,
            );
            // The system owns the region only when SetWindowRgn succeeds.
            if SetWindowRgn(hwnd, Some(region), true) == 0 {
                let _ = DeleteObject(region.into());
                return Err(WorkerWError::Win32("SetWindowRgn failed".to_string()));
            }
        }
        Ok(())
    }

    pub fn attach(win: &WebviewWindow) -> Result<(), WorkerWError> {
        let hwnd = window_handle(win)?;
        let worker_w = find_worker_w()?;
        let rect = screen_rect(hwnd)?;

        unsafe {
            SetParent(hwnd, Some(worker_w))
                .map_err(|e| WorkerWError::Win32(format!("SetParent: {e}")))?;
        }

        move_to_screen_position(hwnd, Some(worker_w), &rect);
        set_corner_preference(hwnd, DWMWCP_DONOTROUND);
        ATTACHED.store(true, Ordering::SeqCst);
        log::info!("attached to desktop layer (WorkerW {:?})", worker_w.0);
        Ok(())
    }

    // Every style changed by `attach` must be restored here, and the flag must
    // stay set while any of that is still pending, so a failed detach retries.
    pub fn detach(win: &WebviewWindow) -> Result<(), WorkerWError> {
        if !ATTACHED.load(Ordering::SeqCst) {
            return Ok(());
        }

        let hwnd = window_handle(win)?;
        let rect = screen_rect(hwnd)?;
        let was_visible = unsafe { IsWindowVisible(hwnd) }.as_bool();

        unsafe {
            SetParent(hwnd, None).map_err(|e| WorkerWError::Win32(format!("SetParent: {e}")))?;
        }

        move_to_screen_position(hwnd, None, &rect);
        // Re-parenting to the desktop leaves the frame and Z position stale
        // until the window is told its style changed; without this a visible
        // widget can stay invisible behind the shell after detaching.
        let mut flags = SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_FRAMECHANGED;
        if was_visible {
            flags |= SWP_SHOWWINDOW;
        }
        unsafe {
            let _ = SetWindowPos(hwnd, Some(HWND_TOP), 0, 0, 0, 0, flags);
        }
        set_corner_preference(hwnd, DWMWCP_DEFAULT);
        unsafe {
            SetWindowRgn(hwnd, None, true);
        }
        ATTACHED.store(false, Ordering::SeqCst);
        log::info!("detached from desktop layer");
        Ok(())
    }
}

#[cfg(not(windows))]
mod imp {
    use super::WorkerWError;
    use tauri::WebviewWindow;

    pub fn attach(_win: &WebviewWindow) -> Result<(), WorkerWError> {
        Err(WorkerWError::NotSupported)
    }

    pub fn detach(_win: &WebviewWindow) -> Result<(), WorkerWError> {
        Ok(())
    }

    pub fn move_to_screen(win: &WebviewWindow, x: i32, y: i32) -> Result<(), WorkerWError> {
        win.set_position(tauri::PhysicalPosition::new(x, y))?;
        Ok(())
    }

    pub fn sync_corner_region(_win: &WebviewWindow, _radius: i32) -> Result<(), WorkerWError> {
        Ok(())
    }
}
