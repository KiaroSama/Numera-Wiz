//! Multi-vendor GPU filter offload and VRAM boundary routing for lowered effects.
//!
//! Reuses `crate::gpu_accel::filters::compile_gpu_filter_chain` for core operations
//! and upgrades supported FFmpeg 9.1 filters to CUDA/Vulkan/QSV/VAAPI equivalents when
//! policy permits, falling back cleanly to CPU with an explicit reason otherwise.
use crate::gpu_accel::filters::{GpuFilterOp, compile_gpu_filter_chain};
use nw_domain::{
    avc_export::Rotation,
    gpu_accel::{GpuBackend, GpuPolicy, GpuTuningMode},
};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GpuRouteResult {
    pub filter_chain: String,
    pub gpu_backend: Option<GpuBackend>,
    pub gpu_accelerated: bool,
    pub fallback_reason: Option<String>,
}

/// Standard advertised filter profile used for deterministic planning when only a
/// `GpuPolicy` is provided (without a live `gpu.status` probe snapshot).
fn planning_filters_for(backend: GpuBackend) -> &'static [&'static str] {
    match backend {
        GpuBackend::Cuda => &[
            "hwupload_cuda",
            "hwdownload",
            "scale_cuda",
            "pad_cuda",
            "transpose_cuda",
            "bwdif_cuda",
            "yadif_cuda",
            "overlay_cuda",
            "colorspace_cuda",
            "thumbnail_cuda",
            "bilateral_cuda",
        ],
        GpuBackend::Vulkan => &[
            "hwupload",
            "hwdownload",
            "scale_vulkan",
            "transpose_vulkan",
            "hflip_vulkan",
            "vflip_vulkan",
            "gblur_vulkan",
            "avgblur_vulkan",
            "bwdif_vulkan",
            "overlay_vulkan",
            "chromaber_vulkan",
            "nlmeans_vulkan",
            "flip_vulkan",
            "scdet_vulkan",
            "libplacebo",
        ],
        GpuBackend::Qsv => &[
            "hwupload",
            "hwdownload",
            "scale_qsv",
            "deinterlace_qsv",
            "overlay_qsv",
            "vpp_qsv",
        ],
        GpuBackend::Vaapi => &[
            "hwupload",
            "hwdownload",
            "scale_vaapi",
            "transpose_vaapi",
            "deinterlace_vaapi",
            "overlay_vaapi",
            "denoise_vaapi",
            "sharpness_vaapi",
            "procamp_vaapi",
            "tonemap_vaapi",
        ],
        GpuBackend::Amf | GpuBackend::D3d11va => &[
            "hwupload",
            "hwdownload",
            "boxblur_opencl",
            "tonemap_opencl",
            "nlmeans_opencl",
            "unsharp_opencl",
            "overlay_opencl",
            "colorkey_opencl",
            "xfade_opencl",
            "libplacebo",
        ],
        GpuBackend::Auto | GpuBackend::CpuFallback => &[],
    }
}

/// Route a lowered filter chain using only the caller's `GpuPolicy`.
pub fn route_for_policy(
    chain: &str,
    is_audio: bool,
    policy: &GpuPolicy,
    notes: &mut Vec<String>,
) -> GpuRouteResult {
    if is_audio {
        return GpuRouteResult {
            filter_chain: chain.to_owned(),
            gpu_backend: Some(GpuBackend::CpuFallback),
            gpu_accelerated: false,
            fallback_reason: Some("Audio DSP executes on CPU".to_owned()),
        };
    }

    if !policy.gpu_enabled() {
        let reason = if policy.mode == GpuTuningMode::CpuOnly {
            "GPU acceleration disabled by cpu_only tuning mode"
        } else {
            "GPU acceleration disabled by preferred_backend=cpu_fallback"
        };
        return GpuRouteResult {
            filter_chain: chain.to_owned(),
            gpu_backend: Some(GpuBackend::CpuFallback),
            gpu_accelerated: false,
            fallback_reason: Some(reason.to_owned()),
        };
    }

    if !policy.filter_offload {
        return GpuRouteResult {
            filter_chain: chain.to_owned(),
            gpu_backend: Some(GpuBackend::CpuFallback),
            gpu_accelerated: false,
            fallback_reason: Some("GPU filter offload disabled by policy".to_owned()),
        };
    }

    let backend = if policy.preferred_backend.is_hardware() {
        policy.preferred_backend
    } else {
        notes.push(
            "Auto GPU policy selected CUDA as planning target; verify host support via gpu.status."
                .to_owned(),
        );
        GpuBackend::preference_order()[0]
    };

    let available: Vec<String> = planning_filters_for(backend)
        .iter()
        .map(|s| (*s).to_owned())
        .collect();
    route_with_filters(chain, false, policy, backend, &available, notes)
}

/// Route a lowered filter chain against a concrete backend and advertised filter list.
pub fn route_with_filters(
    chain: &str,
    is_audio: bool,
    policy: &GpuPolicy,
    backend: GpuBackend,
    available_filters: &[String],
    notes: &mut Vec<String>,
) -> GpuRouteResult {
    if is_audio || !policy.gpu_enabled() || !policy.filter_offload || !backend.is_hardware() {
        return GpuRouteResult {
            filter_chain: chain.to_owned(),
            gpu_backend: Some(GpuBackend::CpuFallback),
            gpu_accelerated: false,
            fallback_reason: Some(if is_audio {
                "Audio DSP executes on CPU".to_owned()
            } else {
                "No hardware GPU filter backend enabled; using CPU fallback".to_owned()
            }),
        };
    }

    // Fast path: reuse `compile_gpu_filter_chain` for single core ops it owns directly.
    if let Some(op) = try_parse_core_op(chain) {
        let compiled = compile_gpu_filter_chain(
            backend,
            available_filters,
            &[op],
            policy.zero_copy,
            policy.zero_copy,
        );
        if compiled.gpu_ops > 0 {
            if policy.zero_copy {
                notes.push(format!(
                    "Zero-copy VRAM filter offload planned on {}.",
                    backend.short_label()
                ));
            }
            return GpuRouteResult {
                filter_chain: compiled.filter_expr,
                gpu_backend: Some(backend),
                gpu_accelerated: true,
                fallback_reason: None,
            };
        }
    }

    // Secondary path: upgrade additional FFmpeg 9.1 filters with hardware equivalents.
    if let Some(upgraded) = upgrade_extended_filter(chain, backend, available_filters) {
        let wrapped = if policy.zero_copy {
            notes.push(format!(
                "Zero-copy VRAM filter offload planned on {}.",
                backend.short_label()
            ));
            upgraded
        } else {
            let upload =
                if backend == GpuBackend::Cuda && has_filter(available_filters, "hwupload_cuda") {
                    "format=nv12,hwupload_cuda"
                } else {
                    "format=nv12,hwupload"
                };
            format!("{upload},{upgraded},hwdownload,format=nv12")
        };
        return GpuRouteResult {
            filter_chain: wrapped,
            gpu_backend: Some(backend),
            gpu_accelerated: true,
            fallback_reason: None,
        };
    }

    GpuRouteResult {
        filter_chain: chain.to_owned(),
        gpu_backend: Some(GpuBackend::CpuFallback),
        gpu_accelerated: false,
        fallback_reason: Some(format!(
            "No GPU filter equivalent on {}; using CPU filter",
            backend.label()
        )),
    }
}

fn has_filter(available: &[String], name: &str) -> bool {
    available.iter().any(|item| item == name)
}

fn try_parse_core_op(chain: &str) -> Option<GpuFilterOp> {
    if chain == "hflip" {
        return Some(GpuFilterOp::FlipHorizontal);
    }
    if chain == "vflip" {
        return Some(GpuFilterOp::FlipVertical);
    }
    if chain == "bwdif" || chain.starts_with("bwdif=") || chain == "yadif" {
        return Some(GpuFilterOp::Deinterlace);
    }
    if chain == "transpose=clock" || chain == "transpose=1" {
        return Some(GpuFilterOp::Transpose(Rotation::Clockwise));
    }
    if chain == "transpose=cclock" || chain == "transpose=2" {
        return Some(GpuFilterOp::Transpose(Rotation::Counterclockwise));
    }
    if let Some(rest) = chain.strip_prefix("scale=") {
        let parts: Vec<&str> = rest.split(':').collect();
        if parts.len() == 2 {
            let w = parts[0].parse::<u32>().ok()?;
            let h = parts[1].parse::<u32>().ok()?;
            return Some(GpuFilterOp::Scale {
                width: w,
                height: h,
                keep_aspect: false,
            });
        }
    }
    if let Some(rest) = chain.strip_prefix("boxblur=") {
        let radius_str = rest.split(':').next()?;
        let radius = radius_str.parse::<u8>().ok()?;
        return Some(GpuFilterOp::BoxBlur { radius });
    }
    if let Some(rest) = chain.strip_prefix("gblur=sigma=") {
        let sigma_str = rest.split(':').next()?;
        let sigma = sigma_str.parse::<f64>().ok()?;
        let radius = sigma.round().clamp(1.0, 64.0) as u8;
        return Some(GpuFilterOp::BoxBlur { radius });
    }
    None
}

fn upgrade_extended_filter(
    chain: &str,
    backend: GpuBackend,
    available: &[String],
) -> Option<String> {
    match backend {
        GpuBackend::Cuda => {
            if let Some(rest) = chain.strip_prefix("bilateral=")
                && has_filter(available, "bilateral_cuda")
            {
                return Some(format!("bilateral_cuda={rest}"));
            }
            if let Some(rest) = chain.strip_prefix("scale=")
                && has_filter(available, "scale_cuda")
            {
                return Some(format!("scale_cuda={rest}"));
            }
            if let Some(rest) = chain.strip_prefix("pad=")
                && has_filter(available, "pad_cuda")
            {
                return Some(format!("pad_cuda={rest}"));
            }
            if chain.starts_with("colorspace=") && has_filter(available, "colorspace_cuda") {
                // `colorspace_cuda` in FFmpeg 9.1 only accepts `range=tv|mpeg|pc|jpeg`.
                let rest = chain.strip_prefix("colorspace=").unwrap_or("");
                let only_range = rest
                    .split(':')
                    .all(|kv| kv.is_empty() || kv.starts_with("range="));
                if only_range && !rest.is_empty() {
                    return Some(format!("colorspace_cuda={rest}"));
                }
                return None;
            }
            None
        }
        GpuBackend::Vulkan => {
            if let Some(rest) = chain.strip_prefix("avgblur=")
                && has_filter(available, "avgblur_vulkan")
            {
                return Some(format!("avgblur_vulkan={rest}"));
            }
            if let Some(rest) = chain.strip_prefix("nlmeans=")
                && has_filter(available, "nlmeans_vulkan")
            {
                return Some(format!("nlmeans_vulkan={rest}"));
            }
            if let Some(rest) = chain.strip_prefix("gblur=")
                && has_filter(available, "gblur_vulkan")
            {
                return Some(format!("gblur_vulkan={rest}"));
            }
            if chain.starts_with("tonemap=") && has_filter(available, "libplacebo") {
                return Some("libplacebo=tonemapping=hable".to_owned());
            }
            None
        }
        GpuBackend::Vaapi => {
            if let Some(rest) = chain.strip_prefix("eq=")
                && has_filter(available, "procamp_vaapi")
            {
                return upgrade_eq_to_procamp_vaapi(rest);
            }
            if chain.starts_with("hqdn3d") && has_filter(available, "denoise_vaapi") {
                return Some("denoise_vaapi=denoise=16".to_owned());
            }
            if chain.starts_with("unsharp") && has_filter(available, "sharpness_vaapi") {
                return Some("sharpness_vaapi=sharpness=16".to_owned());
            }
            if chain.starts_with("tonemap=") && has_filter(available, "tonemap_vaapi") {
                return Some("tonemap_vaapi=format=nv12".to_owned());
            }
            None
        }
        GpuBackend::Qsv => {
            if chain.starts_with("eq=") && has_filter(available, "vpp_qsv") {
                return Some("vpp_qsv=procamp=1".to_owned());
            }
            if chain.starts_with("scale=") && has_filter(available, "scale_qsv") {
                return Some(chain.replacen("scale=", "scale_qsv=", 1));
            }
            None
        }
        GpuBackend::Amf | GpuBackend::D3d11va => {
            if let Some(rest) = chain.strip_prefix("nlmeans=")
                && has_filter(available, "nlmeans_opencl")
            {
                return Some(format!("nlmeans_opencl={rest}"));
            }
            if let Some(rest) = chain.strip_prefix("unsharp=")
                && has_filter(available, "unsharp_opencl")
            {
                return Some(format!("unsharp_opencl={rest}"));
            }
            if let Some(rest) = chain.strip_prefix("colorkey=")
                && has_filter(available, "colorkey_opencl")
            {
                return Some(format!("colorkey_opencl={rest}"));
            }
            if let Some(rest) = chain.strip_prefix("xfade=")
                && has_filter(available, "xfade_opencl")
            {
                return Some(format!("xfade_opencl={rest}"));
            }
            None
        }
        GpuBackend::Auto | GpuBackend::CpuFallback => None,
    }
}

/// Convert CPU `eq=` options to `procamp_vaapi=` with proper brightness rescaling
/// (`eq` uses `-1.0..1.0`, `procamp_vaapi` uses `-100.0..100.0`). Returns `None`
/// when unsupported options such as `gamma` are present so CPU fallback handles them accurately.
fn upgrade_eq_to_procamp_vaapi(rest: &str) -> Option<String> {
    let mut out = Vec::new();
    for pair in rest.split(':') {
        if pair.is_empty() {
            continue;
        }
        let (key, val) = pair.split_once('=')?;
        let parsed: f64 = val.parse().ok()?;
        match key {
            "brightness" => out.push(format!(
                "brightness={:.2}",
                (parsed * 100.0).clamp(-100.0, 100.0)
            )),
            "contrast" => out.push(format!("contrast={:.3}", parsed.clamp(0.0, 10.0))),
            "saturation" => out.push(format!("saturation={:.3}", parsed.clamp(0.0, 10.0))),
            _ => return None,
        }
    }
    (!out.is_empty()).then(|| format!("procamp_vaapi={}", out.join(":")))
}
