//! Window chrome helpers (maximize vs headless bottom-of-z-order QA mode).

pub fn should_start_headless() -> bool {
    std::env::var_os("NUMERA_WIZ_HEADLESS_WINDOW")
        .is_some_and(|v| v == "1" || v.eq_ignore_ascii_case("true"))
}

pub fn apply_startup_window_state(window: &tauri::WebviewWindow, headless_qa: bool) {
    if headless_qa {
        #[cfg(windows)]
        {
            use raw_window_handle::{HasWindowHandle, RawWindowHandle};
            if let Ok(handle) = window.window_handle()
                && let RawWindowHandle::Win32(win32) = handle.as_raw()
            {
                nw_platform::windows_titlebar::send_window_to_bottom_work_area(win32.hwnd.get());
            }
        }
        let _ = window;
    } else {
        let _ = window.maximize();
        let _ = window.show();
        let _ = window.set_focus();
    }
}
