//! Native `wgpu` surface host (DX12 default on Windows for NVIDIA Overlay, Vulkan switchable).

use std::sync::{
    Arc, Mutex,
    atomic::{AtomicBool, Ordering},
};

use nw_gpu::{
    ColorGrade, DisplayMode, GpuSurfaceStatus, SurfaceBackend, ViewportRect, WgpuProgramSurface,
    enumerate_adapters,
};

#[derive(Default)]
pub struct GpuHostState {
    pub inner: Arc<Mutex<GpuHostInner>>,
    stop_flag: Arc<AtomicBool>,
}

pub struct GpuHostInner {
    pub surface: Option<WgpuProgramSurface>,
    pub child_hwnd: isize,
    pub child_hinst: isize,
    pub status: GpuSurfaceStatus,
    pub viewport: Option<ViewportRect>,
    pub grade: ColorGrade,
    pub display_mode: DisplayMode,
    pub last_scene: Option<(nw_gpu::DemoScene, i32)>,
    pub rgba_scratch: Vec<u8>,
}

impl Default for GpuHostInner {
    fn default() -> Self {
        let adapters = enumerate_adapters();
        let first_backend = adapters
            .first()
            .map(|a| a.backend.clone())
            .unwrap_or_else(|| {
                if cfg!(windows) {
                    "Dx12".into()
                } else {
                    "Vulkan".into()
                }
            });
        let first_adapter = adapters
            .first()
            .map(|a| a.name.clone())
            .unwrap_or_else(|| "Unavailable".into());
        Self {
            surface: None,
            child_hwnd: 0,
            child_hinst: 0,
            status: GpuSurfaceStatus {
                active: false,
                active_backend: first_backend,
                active_adapter: first_adapter,
                requested_backend: if cfg!(windows) {
                    SurfaceBackend::Dx12
                } else {
                    SurfaceBackend::Auto
                },
                available_adapters: adapters,
                present_count: 0,
                fallback_reason: Some(
                    "Canvas2D preview active (native child swapchain pending)".into(),
                ),
            },
            viewport: None,
            grade: ColorGrade::default(),
            display_mode: DisplayMode::Composite,
            last_scene: None,
            rgba_scratch: Vec::new(),
        }
    }
}

impl GpuHostState {
    /// Create a Win32 child `HWND` beneath WebView2, attach DX12-first `wgpu`, and start presenting.
    #[cfg(windows)]
    pub fn attach_to_parent_hwnd(&self, parent_hwnd: isize) {
        let Some((child, hinst)) =
            nw_platform::windows_gpu_child::create_gpu_child_hwnd(parent_hwnd, 0, 0, 1, 1)
        else {
            let mut g = self.inner.lock().unwrap_or_else(|e| e.into_inner());
            g.status.fallback_reason = Some("Failed to create Win32 GPU child HWND".into());
            return;
        };
        {
            let mut g = self.inner.lock().unwrap_or_else(|e| e.into_inner());
            g.child_hwnd = child;
            g.child_hinst = hinst;
            match WgpuProgramSurface::attach_win32_hwnd(child, hinst, 16, 16, SurfaceBackend::Dx12)
            {
                Ok(surf) => {
                    g.status = surf.status.clone();
                    g.surface = Some(surf);
                    tracing::info!(
                        backend = %g.status.active_backend,
                        adapter = %g.status.active_adapter,
                        "Attached native DX12-first wgpu surface on child HWND"
                    );
                }
                Err(err) => {
                    tracing::warn!(%err, "Native DX12 wgpu attach failed; using Canvas2D fallback");
                    g.status.active = false;
                    g.status.fallback_reason = Some(err);
                }
            }
        }
        self.spawn_present_loop();
    }

    #[cfg(windows)]
    fn spawn_present_loop(&self) {
        let inner = Arc::clone(&self.inner);
        let stop = Arc::clone(&self.stop_flag);
        std::thread::Builder::new()
            .name("nw-gpu-present".into())
            .spawn(move || {
                while !stop.load(Ordering::Relaxed) {
                    let mut presented = false;
                    {
                        let mut g = inner.lock().unwrap_or_else(|e| e.into_inner());
                        let vp = g.viewport;
                        if let Some(surf) = g.surface.as_mut()
                            && vp.is_some()
                        {
                            // Child HWND origin is already offset to (rect.x, rect.y) via SetWindowPos.
                            let _ = surf.render_frame(None);
                            g.status.present_count = surf.status.present_count;
                            presented = true;
                        }
                    }
                    let wait_ms = if presented { 33 } else { 100 };
                    std::thread::sleep(std::time::Duration::from_millis(wait_ms));
                }
            })
            .ok();
    }

    pub fn shutdown(&self) {
        self.stop_flag.store(true, Ordering::Relaxed);
        let child = {
            let mut g = self.inner.lock().unwrap_or_else(|e| e.into_inner());
            g.surface = None;
            let h = g.child_hwnd;
            g.child_hwnd = 0;
            h
        };
        #[cfg(windows)]
        nw_platform::windows_gpu_child::destroy_gpu_child_hwnd(child);
        #[cfg(not(windows))]
        let _ = child;
    }

    pub fn snapshot_status(&self) -> GpuSurfaceStatus {
        let guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        guard.status.clone()
    }

    pub fn switch_backend(&self, requested: SurfaceBackend) -> GpuSurfaceStatus {
        let mut guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        guard.status.requested_backend = requested;
        #[cfg(windows)]
        if guard.child_hwnd != 0 {
            let (w, h) = guard
                .viewport
                .map(|v| (v.width.max(1.0) as u32, v.height.max(1.0) as u32))
                .unwrap_or((16, 16));
            guard.surface = None;
            match WgpuProgramSurface::attach_win32_hwnd(
                guard.child_hwnd,
                guard.child_hinst,
                w,
                h,
                requested,
            ) {
                Ok(surf) => {
                    surf.update_grade(&guard.grade.to_uniform(guard.display_mode));
                    guard.last_scene = None;
                    guard.status = surf.status.clone();
                    guard.surface = Some(surf);
                    return guard.status.clone();
                }
                Err(err) => {
                    guard.status.active = false;
                    guard.status.fallback_reason = Some(err);
                    return guard.status.clone();
                }
            }
        }
        guard.status.active_backend = requested.label().to_string();
        guard.status.clone()
    }

    pub fn set_viewport(&self, rect: ViewportRect) {
        let mut guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        let visible = rect.width >= 2.0 && rect.height >= 2.0;
        guard.viewport = visible.then_some(rect);
        #[cfg(windows)]
        nw_platform::windows_gpu_child::move_gpu_child_hwnd(
            guard.child_hwnd,
            rect.x as i32,
            rect.y as i32,
            rect.width as i32,
            rect.height as i32,
        );
        if visible && let Some(surf) = guard.surface.as_mut() {
            surf.resize(rect.width.max(1.0) as u32, rect.height.max(1.0) as u32);
        }
    }

    pub fn update_grade(&self, grade: ColorGrade, mode: DisplayMode) {
        let mut guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        guard.grade = grade.clone();
        guard.display_mode = mode;
        if let Some(surf) = guard.surface.as_mut() {
            surf.update_grade(&grade.to_uniform(mode));
        }
    }

    pub fn set_preview_frame(&self, scene: nw_gpu::DemoScene, time_sec: f32) {
        let frame_idx = (time_sec * 24.0).round() as i32;
        let mut guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        if guard.last_scene == Some((scene, frame_idx)) || guard.surface.is_none() {
            return;
        }
        let GpuHostInner {
            surface,
            rgba_scratch,
            last_scene,
            ..
        } = &mut *guard;
        if let Some(surf) = surface.as_mut() {
            nw_gpu::render_demo_rgba_into(scene, 640, 360, time_sec, rgba_scratch);
            surf.upload_rgba(rgba_scratch, 640, 360);
            *last_scene = Some((scene, frame_idx));
        }
    }
}
