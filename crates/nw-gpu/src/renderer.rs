//! Native `wgpu` Program Monitor surface supporting BOTH `DX12` (Windows default
//! for `CreateSwapChainForHwnd` + NVIDIA Overlay `Alt+Z` detection) and `Vulkan`.

#[cfg(feature = "surface")]
use crate::{
    color_grade::{ColorGrade, DisplayMode, GradeUniform},
    demo_scene::{DemoScene, render_demo_rgba},
};
use serde::{Deserialize, Serialize};
#[cfg(feature = "surface")]
use wgpu::util::DeviceExt;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SurfaceBackend {
    #[default]
    Auto,
    Dx12,
    Vulkan,
    Gl,
}

impl SurfaceBackend {
    pub fn resolve_from_env(self, env_override: Option<&str>) -> wgpu::Backends {
        if let Some(raw) = env_override {
            match raw.trim().to_ascii_lowercase().as_str() {
                "dx12" | "d3d12" => return wgpu::Backends::DX12,
                "vulkan" | "vk" => return wgpu::Backends::VULKAN,
                "gl" | "opengl" => return wgpu::Backends::GL,
                _ => {}
            }
        }
        match self {
            Self::Dx12 => wgpu::Backends::DX12,
            Self::Vulkan => wgpu::Backends::VULKAN,
            Self::Gl => wgpu::Backends::GL,
            // Default to DX12 on Windows (CreateSwapChainForHwnd for NVIDIA Overlay)
            // with Vulkan available immediately via switcher/env/fallback.
            Self::Auto if cfg!(windows) => wgpu::Backends::DX12 | wgpu::Backends::VULKAN,
            Self::Auto => wgpu::Backends::VULKAN | wgpu::Backends::GL,
        }
    }

    pub fn resolve_wgpu(self) -> wgpu::Backends {
        let env_val = std::env::var("NUMERA_WIZ_GPU_BACKEND").ok();
        self.resolve_from_env(env_val.as_deref())
    }

    /// Ordered backend attempts so `Auto` on Windows tries DX12 strictly BEFORE Vulkan.
    pub fn candidate_backends(self) -> Vec<wgpu::Backends> {
        let env_val = std::env::var("NUMERA_WIZ_GPU_BACKEND").ok();
        self.candidate_backends_with_env(env_val.as_deref())
    }

    pub fn candidate_backends_with_env(self, env_override: Option<&str>) -> Vec<wgpu::Backends> {
        if let Some(raw) = env_override {
            let trimmed = raw.trim().to_ascii_lowercase();
            match trimmed.as_str() {
                "dx12" | "d3d12" => return vec![wgpu::Backends::DX12],
                "vulkan" | "vk" => return vec![wgpu::Backends::VULKAN],
                "gl" | "opengl" => return vec![wgpu::Backends::GL],
                _ => {}
            }
        }
        match self {
            Self::Dx12 => vec![wgpu::Backends::DX12],
            Self::Vulkan => vec![wgpu::Backends::VULKAN],
            Self::Gl => vec![wgpu::Backends::GL],
            Self::Auto if cfg!(windows) => vec![wgpu::Backends::DX12, wgpu::Backends::VULKAN],
            Self::Auto => vec![wgpu::Backends::VULKAN, wgpu::Backends::GL],
        }
    }

    pub const fn label(self) -> &'static str {
        match self {
            Self::Auto => "Auto (DX12 / Vulkan)",
            Self::Dx12 => "Direct3D 12",
            Self::Vulkan => "Vulkan",
            Self::Gl => "OpenGL",
        }
    }
}

pub fn select_surface_format(formats: &[wgpu::TextureFormat]) -> wgpu::TextureFormat {
    formats
        .iter()
        .copied()
        .find(|f| {
            matches!(
                f,
                wgpu::TextureFormat::Bgra8UnormSrgb | wgpu::TextureFormat::Rgba8UnormSrgb
            )
        })
        .unwrap_or(formats[0])
}

pub fn select_present_mode(modes: &[wgpu::PresentMode]) -> wgpu::PresentMode {
    if modes.contains(&wgpu::PresentMode::Fifo) {
        wgpu::PresentMode::Fifo
    } else {
        modes[0]
    }
}

pub fn build_surface_config(
    format: wgpu::TextureFormat,
    present_mode: wgpu::PresentMode,
    alpha_mode: wgpu::CompositeAlphaMode,
    width: u32,
    height: u32,
) -> wgpu::SurfaceConfiguration {
    wgpu::SurfaceConfiguration {
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
        format,
        width: width.max(1),
        height: height.max(1),
        present_mode,
        alpha_mode,
        view_formats: vec![],
        desired_maximum_frame_latency: 2,
        color_space: wgpu::SurfaceColorSpace::default(),
    }
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct AdapterSummary {
    pub name: String,
    pub backend: String,
    pub device_type: String,
    pub driver: String,
    pub driver_info: String,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct GpuSurfaceStatus {
    pub active: bool,
    pub active_backend: String,
    pub active_adapter: String,
    pub requested_backend: SurfaceBackend,
    pub available_adapters: Vec<AdapterSummary>,
    pub present_count: u64,
    pub fallback_reason: Option<String>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct ViewportRect {
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
}

impl ViewportRect {
    pub fn clamped_to(self, surface_w: u32, surface_h: u32) -> (f32, f32, f32, f32) {
        let max_w = surface_w.max(1) as f32;
        let max_h = surface_h.max(1) as f32;
        let x = self.x.clamp(0.0, max_w - 1.0);
        let y = self.y.clamp(0.0, max_h - 1.0);
        let w = self.width.clamp(0.0, max_w - x);
        let h = self.height.clamp(0.0, max_h - y);
        (x, y, w, h)
    }
}

/// Enumerate every available GPU adapter across DX12, Vulkan, and GL.
pub fn enumerate_adapters() -> Vec<AdapterSummary> {
    let instance = wgpu::Instance::new(wgpu::InstanceDescriptor {
        backends: if cfg!(windows) {
            wgpu::Backends::DX12 | wgpu::Backends::VULKAN
        } else {
            wgpu::Backends::VULKAN | wgpu::Backends::GL
        },
        ..wgpu::InstanceDescriptor::new_without_display_handle()
    });
    let adapters = pollster::block_on(instance.enumerate_adapters(wgpu::Backends::all()));
    adapters
        .into_iter()
        .map(|a| {
            let info = a.get_info();
            AdapterSummary {
                name: info.name,
                backend: format!("{:?}", info.backend),
                device_type: format!("{:?}", info.device_type),
                driver: info.driver,
                driver_info: info.driver_info,
            }
        })
        .collect()
}

#[cfg(feature = "surface")]
pub struct WgpuProgramSurface {
    surface: wgpu::Surface<'static>,
    device: wgpu::Device,
    queue: wgpu::Queue,
    config: wgpu::SurfaceConfiguration,
    pipeline: wgpu::RenderPipeline,
    uniform_buf: wgpu::Buffer,
    bind_group: wgpu::BindGroup,
    tex_size: (u32, u32),
    src_tex: wgpu::Texture,
    sampler: wgpu::Sampler,
    bind_layout: wgpu::BindGroupLayout,
    pub status: GpuSurfaceStatus,
}

#[cfg(feature = "surface")]
impl WgpuProgramSurface {
    /// Attach a hardware `wgpu` surface directly to a Win32 child `HWND`.
    #[cfg(windows)]
    pub fn attach_win32_hwnd(
        hwnd: isize,
        hinstance: isize,
        width: u32,
        height: u32,
        requested: SurfaceBackend,
    ) -> Result<Self, String> {
        use raw_window_handle::{
            RawDisplayHandle, RawWindowHandle, Win32WindowHandle, WindowsDisplayHandle,
        };
        use std::num::NonZeroIsize;
        let nz_hwnd =
            NonZeroIsize::new(hwnd).ok_or_else(|| "child HWND must be non-null".to_string())?;
        let mut win_handle = Win32WindowHandle::new(nz_hwnd);
        win_handle.hinstance = NonZeroIsize::new(hinstance);
        let raw_window_handle = RawWindowHandle::Win32(win_handle);
        let raw_display_handle = RawDisplayHandle::Windows(WindowsDisplayHandle::new());

        let backends = requested.resolve_wgpu();
        let instance = wgpu::Instance::new(wgpu::InstanceDescriptor {
            backends,
            ..wgpu::InstanceDescriptor::new_without_display_handle()
        });
        #[expect(
            unsafe_code,
            reason = "Audited wgpu surface creation on an application-owned Win32 child HWND that outlives the surface."
        )]
        let surface = unsafe {
            instance.create_surface_unsafe(wgpu::SurfaceTargetUnsafe::RawHandle {
                raw_display_handle: Some(raw_display_handle),
                raw_window_handle,
            })
        }
        .map_err(|e| format!("create_surface_unsafe failed: {e}"))?;
        Self::finish_attach(instance, surface, width, height, requested)
    }

    /// Attach a hardware `wgpu` surface to a native window target (`DX12` strictly first on Windows).
    pub fn attach(
        target: impl Into<wgpu::SurfaceTarget<'static>>,
        width: u32,
        height: u32,
        requested: SurfaceBackend,
    ) -> Result<Self, String> {
        let backends = requested.resolve_wgpu();
        let instance = wgpu::Instance::new(wgpu::InstanceDescriptor {
            backends,
            ..wgpu::InstanceDescriptor::new_without_display_handle()
        });
        let surface = instance
            .create_surface(target)
            .map_err(|e| format!("create_surface failed: {e}"))?;
        Self::finish_attach(instance, surface, width, height, requested)
    }

    fn finish_attach(
        instance: wgpu::Instance,
        surface: wgpu::Surface<'static>,
        width: u32,
        height: u32,
        requested: SurfaceBackend,
    ) -> Result<Self, String> {
        let available_adapters = enumerate_adapters();

        let candidates = requested.candidate_backends();
        let mut chosen_adapter = None;
        let mut last_err = String::new();
        for cand in candidates {
            let opt = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
                power_preference: wgpu::PowerPreference::HighPerformance,
                compatible_surface: Some(&surface),
                force_fallback_adapter: false,
                apply_limit_buckets: false,
            }));
            match opt {
                Ok(a) if cand.contains(wgpu::Backends::from(a.get_info().backend)) => {
                    chosen_adapter = Some(a);
                    break;
                }
                Ok(a) => {
                    if chosen_adapter.is_none() {
                        chosen_adapter = Some(a);
                    }
                }
                Err(e) => last_err = format!("{e}"),
            }
        }
        let adapter =
            chosen_adapter.ok_or_else(|| format!("request_adapter failed: {last_err}"))?;

        let info = adapter.get_info();
        tracing::info!(
            adapter = %info.name,
            backend = ?info.backend,
            device_type = ?info.device_type,
            driver = %info.driver,
            "nw-gpu native surface initialized"
        );

        let (device, queue) = pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor {
            label: Some("numera-wiz-gpu"),
            ..Default::default()
        }))
        .map_err(|e| format!("request_device failed: {e}"))?;

        let caps = surface.get_capabilities(&adapter);
        let format = select_surface_format(&caps.formats);
        let present_mode = select_present_mode(&caps.present_modes);
        let alpha_mode = caps.alpha_modes[0];

        let config = build_surface_config(format, present_mode, alpha_mode, width, height);
        surface.configure(&device, &config);

        let tex_size = (640u32, 360u32);
        let demo = render_demo_rgba(DemoScene::OceanSunset, tex_size.0, tex_size.1, 4.25);
        let src_tex = device.create_texture_with_data(
            &queue,
            &wgpu::TextureDescriptor {
                label: Some("program-src-tex"),
                size: wgpu::Extent3d {
                    width: tex_size.0,
                    height: tex_size.1,
                    depth_or_array_layers: 1,
                },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: wgpu::TextureFormat::Rgba8UnormSrgb,
                usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
                view_formats: &[],
                texture_binding_view_dimension: None,
            },
            wgpu::util::TextureDataOrder::LayerMajor,
            &demo,
        );
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            ..Default::default()
        });
        let init_uniform = ColorGrade::default().to_uniform(DisplayMode::Composite);
        let uniform_buf = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("program-grade-uniform"),
            contents: bytemuck::bytes_of(&init_uniform),
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
        });
        let bind_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("program-grade-layout"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 2,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
            ],
        });
        let tex_view = src_tex.create_view(&wgpu::TextureViewDescriptor::default());
        let bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("program-grade-bg"),
            layout: &bind_layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::TextureView(&tex_view),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::Sampler(&sampler),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: uniform_buf.as_entire_binding(),
                },
            ],
        });
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("program-grade-wgsl"),
            source: wgpu::ShaderSource::Wgsl(include_str!("shaders/program_grade.wgsl").into()),
        });
        let pipe_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("program-grade-pipe-layout"),
            bind_group_layouts: &[Some(&bind_layout)],
            immediate_size: 0,
        });
        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("program-grade-pipeline"),
            layout: Some(&pipe_layout),
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vs_main"),
                buffers: &[],
                compilation_options: Default::default(),
            },
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("fs_main"),
                targets: &[Some(wgpu::ColorTargetState {
                    format,
                    blend: Some(wgpu::BlendState::REPLACE),
                    write_mask: wgpu::ColorWrites::ALL,
                })],
                compilation_options: Default::default(),
            }),
            primitive: wgpu::PrimitiveState::default(),
            depth_stencil: None,
            multisample: wgpu::MultisampleState::default(),
            multiview_mask: None,
            cache: None,
        });

        Ok(Self {
            surface,
            device,
            queue,
            config,
            pipeline,
            uniform_buf,
            bind_group,
            tex_size,
            src_tex,
            sampler,
            bind_layout,
            status: GpuSurfaceStatus {
                active: true,
                active_backend: format!("{:?}", info.backend),
                active_adapter: info.name,
                requested_backend: requested,
                available_adapters,
                present_count: 0,
                fallback_reason: None,
            },
        })
    }

    pub fn resize(&mut self, width: u32, height: u32) {
        let w = width.max(1);
        let h = height.max(1);
        if self.config.width != w || self.config.height != h {
            self.config.width = w;
            self.config.height = h;
            self.surface.configure(&self.device, &self.config);
        }
    }

    pub fn upload_rgba(&mut self, rgba: &[u8], width: u32, height: u32) {
        if width == 0 || height == 0 || rgba.len() < (width * height * 4) as usize {
            return;
        }
        if self.tex_size != (width, height) {
            self.tex_size = (width, height);
            self.src_tex = self.device.create_texture_with_data(
                &self.queue,
                &wgpu::TextureDescriptor {
                    label: Some("program-src-tex"),
                    size: wgpu::Extent3d {
                        width,
                        height,
                        depth_or_array_layers: 1,
                    },
                    mip_level_count: 1,
                    sample_count: 1,
                    dimension: wgpu::TextureDimension::D2,
                    format: wgpu::TextureFormat::Rgba8UnormSrgb,
                    usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
                    view_formats: &[],
                    texture_binding_view_dimension: None,
                },
                wgpu::util::TextureDataOrder::LayerMajor,
                rgba,
            );
            let tex_view = self
                .src_tex
                .create_view(&wgpu::TextureViewDescriptor::default());
            self.bind_group = self.device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("program-grade-bg"),
                layout: &self.bind_layout,
                entries: &[
                    wgpu::BindGroupEntry {
                        binding: 0,
                        resource: wgpu::BindingResource::TextureView(&tex_view),
                    },
                    wgpu::BindGroupEntry {
                        binding: 1,
                        resource: wgpu::BindingResource::Sampler(&self.sampler),
                    },
                    wgpu::BindGroupEntry {
                        binding: 2,
                        resource: self.uniform_buf.as_entire_binding(),
                    },
                ],
            });
        } else {
            self.queue.write_texture(
                wgpu::TexelCopyTextureInfo {
                    texture: &self.src_tex,
                    mip_level: 0,
                    origin: wgpu::Origin3d::ZERO,
                    aspect: wgpu::TextureAspect::All,
                },
                rgba,
                wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(4 * width),
                    rows_per_image: Some(height),
                },
                wgpu::Extent3d {
                    width,
                    height,
                    depth_or_array_layers: 1,
                },
            );
        }
    }

    pub fn update_grade(&self, uniform: &GradeUniform) {
        self.queue
            .write_buffer(&self.uniform_buf, 0, bytemuck::bytes_of(uniform));
    }

    pub fn render_frame(&mut self, viewport: Option<ViewportRect>) -> Result<(), String> {
        let frame = match self.surface.get_current_texture() {
            wgpu::CurrentSurfaceTexture::Success(tex)
            | wgpu::CurrentSurfaceTexture::Suboptimal(tex) => tex,
            wgpu::CurrentSurfaceTexture::Timeout | wgpu::CurrentSurfaceTexture::Occluded => {
                return Ok(());
            }
            wgpu::CurrentSurfaceTexture::Outdated | wgpu::CurrentSurfaceTexture::Lost => {
                self.surface.configure(&self.device, &self.config);
                return Ok(());
            }
            wgpu::CurrentSurfaceTexture::Validation => {
                return Err("surface validation error".into());
            }
        };
        let view = frame
            .texture
            .create_view(&wgpu::TextureViewDescriptor::default());
        let mut encoder = self
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("numera-wiz-frame"),
            });
        {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("program-grade-pass"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &view,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color {
                            r: 0.04,
                            g: 0.04,
                            b: 0.045,
                            a: 1.0,
                        }),
                        store: wgpu::StoreOp::Store,
                    },
                    depth_slice: None,
                })],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
            if let Some(vp) = viewport {
                let (x, y, w, h) = vp.clamped_to(self.config.width, self.config.height);
                if w >= 2.0 && h >= 2.0 {
                    pass.set_viewport(x, y, w, h, 0.0, 1.0);
                    pass.set_scissor_rect(x as u32, y as u32, w as u32, h as u32);
                    pass.set_pipeline(&self.pipeline);
                    pass.set_bind_group(0, &self.bind_group, &[]);
                    pass.draw(0..3, 0..1);
                }
            } else {
                pass.set_pipeline(&self.pipeline);
                pass.set_bind_group(0, &self.bind_group, &[]);
                pass.draw(0..3, 0..1);
            }
        }
        self.queue.submit(std::iter::once(encoder.finish()));
        self.queue.present(frame);
        self.status.present_count = self.status.present_count.saturating_add(1);
        Ok(())
    }
}
