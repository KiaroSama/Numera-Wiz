//! Native Windows DWM titlebar theme and color synchronization.
//!
//! Synchronizes `DWMWA_USE_IMMERSIVE_DARK_MODE` (20 / Win10 fallback 19),
//! `DWMWA_CAPTION_COLOR` (35), `DWMWA_TEXT_COLOR` (36), and forces an immediate
//! non-client frame repaint via `SetWindowPos(..., SWP_FRAMECHANGED)`.

#[cfg(windows)]
use windows_sys::Win32::{
    Foundation::HWND,
    Graphics::Dwm::{
        DWMWA_CAPTION_COLOR, DWMWA_TEXT_COLOR, DWMWA_USE_IMMERSIVE_DARK_MODE, DwmSetWindowAttribute,
    },
    UI::WindowsAndMessaging::{
        SWP_FRAMECHANGED, SWP_NOMOVE, SWP_NOSIZE, SWP_NOZORDER, SetWindowPos,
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
        reason = "Audited Win32 DwmSetWindowAttribute and SetWindowPos calls on an application-owned non-null HWND with stack-allocated POD values."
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
        let _ = SetWindowPos(
            hwnd,
            std::ptr::null_mut(),
            0,
            0,
            0,
            0,
            SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_FRAMECHANGED,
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
