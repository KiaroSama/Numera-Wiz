//! Native Windows DWM titlebar theme and color synchronization.
//!
//! Synchronizes `DWMWA_USE_IMMERSIVE_DARK_MODE` (20 / Win10 fallback 19),
//! `DWMWA_CAPTION_COLOR` (35), and `DWMWA_TEXT_COLOR` (36) without calling
//! `SetWindowPos(..., SWP_FRAMECHANGED)` so WGL presentation stays attached.

#[cfg(windows)]
use windows_sys::Win32::{
    Foundation::HWND,
    Graphics::Dwm::{
        DWMWA_CAPTION_COLOR, DWMWA_TEXT_COLOR, DWMWA_USE_IMMERSIVE_DARK_MODE, DwmSetWindowAttribute,
    },
};

#[cfg(windows)]
fn rgb_to_colorref(rgb: [u8; 3]) -> u32 {
    u32::from(rgb[0]) | (u32::from(rgb[1]) << 8) | (u32::from(rgb[2]) << 16)
}

#[cfg(windows)]
pub fn apply_titlebar_colors(
    hwnd_raw: isize,
    is_dark: bool,
    caption_rgb: [u8; 3],
    text_rgb: [u8; 3],
) {
    if hwnd_raw == 0 {
        return;
    }
    let hwnd = hwnd_raw as HWND;
    let dark_val: i32 = i32::from(is_dark);
    let caption_color = rgb_to_colorref(caption_rgb);
    let text_color = rgb_to_colorref(text_rgb);
    #[expect(
        unsafe_code,
        reason = "Audited Win32 DwmSetWindowAttribute calls on an application-owned non-null HWND with stack-allocated POD values."
    )]
    unsafe {
        let attr = DWMWA_USE_IMMERSIVE_DARK_MODE as u32;
        let hr = DwmSetWindowAttribute(
            hwnd,
            attr,
            (&raw const dark_val).cast(),
            std::mem::size_of::<i32>() as u32,
        );
        if hr != 0 {
            let _ = DwmSetWindowAttribute(
                hwnd,
                19,
                (&raw const dark_val).cast(),
                std::mem::size_of::<i32>() as u32,
            );
        }
        let _ = DwmSetWindowAttribute(
            hwnd,
            DWMWA_CAPTION_COLOR as u32,
            (&raw const caption_color).cast(),
            std::mem::size_of::<u32>() as u32,
        );
        let _ = DwmSetWindowAttribute(
            hwnd,
            DWMWA_TEXT_COLOR as u32,
            (&raw const text_color).cast(),
            std::mem::size_of::<u32>() as u32,
        );
    }
}

#[cfg(not(windows))]
pub fn apply_titlebar_colors(
    _hwnd_raw: isize,
    _is_dark: bool,
    _caption_rgb: [u8; 3],
    _text_rgb: [u8; 3],
) {
}

/// Place the application window at the bottom of the Z-order sized to the primary work area
/// without stealing focus or activating it (used during zero-intrusion headless QA).
#[cfg(windows)]
pub fn send_window_to_bottom_work_area(hwnd_raw: isize) {
    use windows_sys::Win32::{
        Foundation::RECT,
        UI::WindowsAndMessaging::{
            HWND_BOTTOM, SPI_GETWORKAREA, SWP_NOACTIVATE, SWP_NOOWNERZORDER, SWP_SHOWWINDOW,
            SetWindowPos, SystemParametersInfoW,
        },
    };
    if hwnd_raw == 0 {
        return;
    }
    let hwnd = hwnd_raw as HWND;
    let mut work = RECT {
        left: 0,
        top: 0,
        right: 1280,
        bottom: 800,
    };
    #[expect(
        unsafe_code,
        reason = "Audited Win32 SPI_GETWORKAREA + SetWindowPos(HWND_BOTTOM, SWP_NOACTIVATE | SWP_SHOWWINDOW) on application-owned HWND."
    )]
    unsafe {
        let _ = SystemParametersInfoW(SPI_GETWORKAREA, 0, (&raw mut work).cast(), 0);
        let w = (work.right - work.left).max(1024);
        let h = (work.bottom - work.top).max(640);
        let _ = SetWindowPos(
            hwnd,
            HWND_BOTTOM,
            work.left,
            work.top,
            w,
            h,
            SWP_NOACTIVATE | SWP_NOOWNERZORDER | SWP_SHOWWINDOW,
        );
    }
}

#[cfg(not(windows))]
pub fn send_window_to_bottom_work_area(_hwnd_raw: isize) {}

/// Explicitly bind `ICON_BIG` and `ICON_SMALL` from the executable's embedded `#32512` icon
/// group so Windows 11 taskbar buttons never fall back to a blank generic window icon.
#[cfg(windows)]
pub fn apply_window_taskbar_icon(hwnd_raw: isize) {
    use windows_sys::Win32::{
        Foundation::{HWND, LPARAM, WPARAM},
        System::LibraryLoader::GetModuleHandleW,
        UI::WindowsAndMessaging::{
            GetSystemMetrics, ICON_BIG, ICON_SMALL, IMAGE_ICON, LR_DEFAULTSIZE, LoadImageW,
            SM_CXSMICON, SM_CYSMICON, SendMessageW, WM_SETICON,
        },
    };
    if hwnd_raw == 0 {
        return;
    }
    let hwnd = hwnd_raw as HWND;
    #[expect(
        unsafe_code,
        reason = "Audited Win32 LoadImageW + SendMessageW(WM_SETICON) loading embedded icon group 32512 onto an application-owned HWND."
    )]
    unsafe {
        let hinst = GetModuleHandleW(std::ptr::null());
        if hinst.is_null() {
            return;
        }
        let icon_res: *const u16 = 32512usize as *const u16;
        let hicon_big = LoadImageW(hinst, icon_res, IMAGE_ICON, 0, 0, LR_DEFAULTSIZE);
        if !hicon_big.is_null() {
            SendMessageW(hwnd, WM_SETICON, ICON_BIG as WPARAM, hicon_big as LPARAM);
        }
        let sm_w = GetSystemMetrics(SM_CXSMICON).max(16);
        let sm_h = GetSystemMetrics(SM_CYSMICON).max(16);
        let hicon_small = LoadImageW(hinst, icon_res, IMAGE_ICON, sm_w, sm_h, 0);
        if !hicon_small.is_null() {
            SendMessageW(
                hwnd,
                WM_SETICON,
                ICON_SMALL as WPARAM,
                hicon_small as LPARAM,
            );
        }
    }
}

#[cfg(not(windows))]
pub fn apply_window_taskbar_icon(_hwnd_raw: isize) {}

/// Display a native Windows error dialog when interactive startup fails before a UI frame exists.
#[cfg(windows)]
pub fn show_error_dialog(title: &str, message: &str) {
    use std::ffi::OsStr;
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::UI::WindowsAndMessaging::{MB_ICONERROR, MB_OK, MessageBoxW};

    let title_w: Vec<u16> = OsStr::new(title).encode_wide().chain(Some(0)).collect();
    let msg_w: Vec<u16> = OsStr::new(message).encode_wide().chain(Some(0)).collect();
    #[expect(
        unsafe_code,
        reason = "Audited Win32 MessageBoxW call with null owner and null-terminated UTF-16 stack buffers."
    )]
    unsafe {
        let _ = MessageBoxW(
            std::ptr::null_mut(),
            msg_w.as_ptr(),
            title_w.as_ptr(),
            MB_OK | MB_ICONERROR,
        );
    }
}

#[cfg(not(windows))]
pub fn show_error_dialog(_title: &str, _message: &str) {}
