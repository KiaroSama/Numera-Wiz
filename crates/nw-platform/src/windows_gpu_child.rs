//! Native Win32 child HWND host layered behind WebView2 for direct DX12/Vulkan swapchain output.

#[cfg(windows)]
mod imp {
    use std::sync::OnceLock;
    use windows_sys::Win32::{
        Foundation::{HWND, LPARAM, LRESULT, WPARAM},
        System::LibraryLoader::GetModuleHandleW,
        UI::WindowsAndMessaging::{
            CreateWindowExW, DefWindowProcW, DestroyWindow, HTTRANSPARENT, HWND_TOP,
            RegisterClassW, SW_HIDE, SW_SHOWNOACTIVATE, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE,
            SWP_SHOWWINDOW, SetWindowPos, ShowWindow, WM_NCHITTEST, WNDCLASSW, WS_CHILD,
            WS_CLIPSIBLINGS, WS_VISIBLE,
        },
    };

    const CLASS_NAME: &[u16] = &[
        b'N' as u16,
        b'W' as u16,
        b'G' as u16,
        b'p' as u16,
        b'u' as u16,
        b'S' as u16,
        b'u' as u16,
        b'r' as u16,
        b'f' as u16,
        0,
    ];

    static REGISTERED: OnceLock<bool> = OnceLock::new();

    #[expect(
        unsafe_code,
        reason = "Win32 window procedure returning HTTRANSPARENT for WM_NCHITTEST so WebView2 receives all input."
    )]
    unsafe extern "system" fn gpu_wnd_proc(
        hwnd: HWND,
        msg: u32,
        wparam: WPARAM,
        lparam: LPARAM,
    ) -> LRESULT {
        if msg == WM_NCHITTEST {
            return HTTRANSPARENT as LRESULT;
        }
        unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
    }

    fn ensure_class_registered() -> Option<isize> {
        #[expect(
            unsafe_code,
            reason = "GetModuleHandleW(null) and RegisterClassW for our own static child window class."
        )]
        unsafe {
            let hinst = GetModuleHandleW(std::ptr::null());
            if hinst.is_null() {
                return None;
            }
            let ok = *REGISTERED.get_or_init(|| {
                let wc = WNDCLASSW {
                    lpfnWndProc: Some(gpu_wnd_proc),
                    hInstance: hinst,
                    lpszClassName: CLASS_NAME.as_ptr(),
                    ..std::mem::zeroed()
                };
                RegisterClassW(&wc) != 0
            });
            ok.then_some(hinst as isize)
        }
    }

    pub fn create_gpu_child_hwnd(
        parent_hwnd: isize,
        x: i32,
        y: i32,
        w: i32,
        h: i32,
    ) -> Option<(isize, isize)> {
        if parent_hwnd == 0 {
            return None;
        }
        let hinst = ensure_class_registered()?;
        #[expect(
            unsafe_code,
            reason = "Create a child HWND owned by the application main window for wgpu DX12/Vulkan presentation."
        )]
        unsafe {
            let hwnd = CreateWindowExW(
                0,
                CLASS_NAME.as_ptr(),
                CLASS_NAME.as_ptr(),
                WS_CHILD | WS_VISIBLE | WS_CLIPSIBLINGS,
                x,
                y,
                w.max(1),
                h.max(1),
                parent_hwnd as HWND,
                std::ptr::null_mut(),
                hinst as _,
                std::ptr::null(),
            );
            if hwnd.is_null() {
                return None;
            }
            SetWindowPos(
                hwnd,
                HWND_TOP,
                0,
                0,
                0,
                0,
                SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_SHOWWINDOW,
            );
            Some((hwnd as isize, hinst))
        }
    }

    pub fn move_gpu_child_hwnd(child_hwnd: isize, x: i32, y: i32, w: i32, h: i32) {
        if child_hwnd == 0 {
            return;
        }
        if w < 2 || h < 2 {
            #[expect(
                unsafe_code,
                reason = "Hide our own DX12 child HWND when occluded by menus, modals, or non-Program views."
            )]
            unsafe {
                ShowWindow(child_hwnd as HWND, SW_HIDE);
            }
            return;
        }
        #[expect(
            unsafe_code,
            reason = "Position our own DX12 child HWND at HWND_TOP for unoccluded swapchain presentation without stealing focus."
        )]
        unsafe {
            SetWindowPos(
                child_hwnd as HWND,
                HWND_TOP,
                x,
                y,
                w,
                h,
                SWP_NOACTIVATE | SWP_SHOWWINDOW,
            );
            ShowWindow(child_hwnd as HWND, SW_SHOWNOACTIVATE);
        }
    }

    pub fn destroy_gpu_child_hwnd(child_hwnd: isize) {
        if child_hwnd == 0 {
            return;
        }
        #[expect(
            unsafe_code,
            reason = "Destroy our own child HWND on application shutdown."
        )]
        unsafe {
            DestroyWindow(child_hwnd as HWND);
        }
    }
}

#[cfg(windows)]
pub use imp::{create_gpu_child_hwnd, destroy_gpu_child_hwnd, move_gpu_child_hwnd};
