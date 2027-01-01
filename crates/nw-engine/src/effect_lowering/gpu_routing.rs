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
        GpuBackend::Amf => &[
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
        GpuBackend::D3d11va => &[
            "hwupload",
            "hwdownload",
            "scale_d3d11",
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

    let available = planning_filters_for(backend);
    route_with_filter_names(chain, false, policy, backend, available, notes)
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
    route_with_filter_names(chain, is_audio, policy, backend, available_filters, notes)
}

fn route_with_filter_names<S: AsRef<str>>(
    chain: &str,
    is_audio: bool,
    policy: &GpuPolicy,
    backend: GpuBackend,
    available_filters: &[S],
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
        let owned_filters: Vec<String> = available_filters
            .iter()
            .map(|s| s.as_ref().to_owned())
            .collect();
        let compiled = compile_gpu_filter_chain(
            backend,
            &owned_filters,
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

fn has_filter<S: AsRef<str>>(available: &[S], name: &str) -> bool {
    available.iter().any(|item| item.as_ref() == name)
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
    // Box radius and Gaussian sigma are different parameters and kernels.
    // Preserve the original CPU filter unless the extended path has a compatible GPU filter.
    None
}

fn upgrade_extended_filter<S: AsRef<str>>(
    chain: &str,
    backend: GpuBackend,
    available: &[S],
) -> Option<String> {
    match backend {
        GpuBackend::Cuda => {
            if let Some(rest) = chain.strip_prefix("bilateral=")
                && has_filter(available, "bilateral_cuda")
            {
                return upgrade_bilateral_cuda(rest);
            }
            if let Some(rest) = chain.strip_prefix("scale=")
                && has_filter(available, "scale_cuda")
            {
                return upgrade_scale_cuda(rest);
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
                return filter_whitelisted_kv(
                    "avgblur_vulkan",
                    rest,
                    &["sizeX", "sizeY", "planes"],
                );
            }
            if let Some(rest) = chain.strip_prefix("nlmeans=")
                && has_filter(available, "nlmeans_vulkan")
            {
                return filter_whitelisted_kv(
                    "nlmeans_vulkan",
                    rest,
                    &[
                        "s", "p", "r", "t", "s1", "s2", "s3", "s4", "p1", "p2", "p3", "p4",
                    ],
                );
            }
            if let Some(rest) = chain.strip_prefix("gblur=")
                && has_filter(available, "gblur_vulkan")
            {
                return filter_whitelisted_kv(
                    "gblur_vulkan",
                    rest,
                    &["sigma", "sigmaV", "planes", "size", "sizeV"],
                );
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
                return upgrade_eq_to_procamp("procamp_vaapi", rest, false);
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
            if let Some(rest) = chain.strip_prefix("eq=")
                && has_filter(available, "vpp_qsv")
            {
                return upgrade_eq_to_procamp("vpp_qsv", rest, true);
            }
            if let Some(rest) = chain.strip_prefix("scale=")
                && has_filter(available, "scale_qsv")
            {
                return upgrade_scale_qsv(rest);
            }
            None
        }
        GpuBackend::Amf | GpuBackend::D3d11va => {
            if backend == GpuBackend::D3d11va
                && let Some(rest) = chain.strip_prefix("scale=")
                && has_filter(available, "scale_d3d11")
            {
                return upgrade_scale_d3d11(rest);
            }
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
                return upgrade_xfade_opencl(rest);
            }
            None
        }
        GpuBackend::Auto | GpuBackend::CpuFallback => None,
    }
}

/// Remap CPU `scale=` options to FFmpeg 9.1 `scale_cuda` syntax (`flags=` -> `interp_algo=`).
fn upgrade_scale_cuda(rest: &str) -> Option<String> {
    let mut out = Vec::new();
    for (idx, part) in rest.split(':').enumerate() {
        if part.is_empty() {
            continue;
        }
        if let Some((k, v)) = part.split_once('=') {
            match k {
                "w"
                | "h"
                | "format"
                | "passthrough"
                | "force_original_aspect_ratio"
                | "force_divisible_by"
                | "reset_sar"
                | "out_range"
                | "interp_algo" => {
                    out.push(format!("{k}={v}"));
                }
                "flags" => {
                    let mapped = match v {
                        "neighbor" | "nearest" => "nearest",
                        "bilinear" | "fast_bilinear" => "bilinear",
                        "bicubic" => "bicubic",
                        "lanczos" => "lanczos",
                        _ => return None,
                    };
                    out.push(format!("interp_algo={mapped}"));
                }
                _ => return None,
            }
        } else if idx == 0 {
            out.push(format!("w={part}"));
        } else if idx == 1 {
            out.push(format!("h={part}"));
        } else {
            return None;
        }
    }
    (!out.is_empty()).then(|| format!("scale_cuda={}", out.join(":")))
}

/// Whitelist FFmpeg 9.1 `bilateral_cuda` options (`sigmaS`, `sigmaR`, `window_size`).
fn upgrade_bilateral_cuda(rest: &str) -> Option<String> {
    filter_whitelisted_kv("bilateral_cuda", rest, &["sigmaS", "sigmaR", "window_size"])
}

/// Remap CPU `scale=` options to FFmpeg 9.1 `scale_qsv` (`w`, `h`, `format` only).
fn upgrade_scale_qsv(rest: &str) -> Option<String> {
    let mut out = Vec::new();
    for (idx, part) in rest.split(':').enumerate() {
        if part.is_empty() {
            continue;
        }
        if let Some((k, v)) = part.split_once('=') {
            match k {
                "w" | "h" | "format" | "mode" => out.push(format!("{k}={v}")),
                "flags" => {
                    // `scale_qsv` uses `mode=hq|low_power`, never `flags=`.
                    if matches!(v, "lanczos" | "bicubic") {
                        out.push("mode=hq".to_owned());
                    }
                }
                _ => return None,
            }
        } else if idx == 0 {
            out.push(format!("w={part}"));
        } else if idx == 1 {
            out.push(format!("h={part}"));
        } else {
            return None;
        }
    }
    (!out.is_empty()).then(|| format!("scale_qsv={}", out.join(":")))
}

/// Remap CPU `scale=` options to FFmpeg 9.1 `scale_d3d11` (`width`, `height`, `format`).
fn upgrade_scale_d3d11(rest: &str) -> Option<String> {
    let mut out = Vec::new();
    for (idx, part) in rest.split(':').enumerate() {
        if part.is_empty() {
            continue;
        }
        if let Some((k, v)) = part.split_once('=') {
            match k {
                "w" | "width" => out.push(format!("width={v}")),
                "h" | "height" => out.push(format!("height={v}")),
                "format" => out.push(format!("format={v}")),
                _ => return None,
            }
        } else if idx == 0 {
            out.push(format!("width={part}"));
        } else if idx == 1 {
            out.push(format!("height={part}"));
        } else {
            return None;
        }
    }
    (!out.is_empty()).then(|| format!("scale_d3d11={}", out.join(":")))
}

/// Whitelist `xfade_opencl` transitions supported natively by FFmpeg 9.1 OpenCL.
fn upgrade_xfade_opencl(rest: &str) -> Option<String> {
    const ALLOWED_TRANSITIONS: &[&str] = &[
        "fade",
        "wipeleft",
        "wiperight",
        "wipeup",
        "wipedown",
        "slideleft",
        "slideright",
        "slideup",
        "slidedown",
    ];
    let mut out = Vec::new();
    for part in rest.split(':') {
        if part.is_empty() {
            continue;
        }
        let (k, v) = part.split_once('=')?;
        match k {
            "transition" => {
                if !ALLOWED_TRANSITIONS.contains(&v) {
                    return None;
                }
                out.push(format!("transition={v}"));
            }
            "duration" | "offset" => out.push(format!("{k}={v}")),
            _ => return None,
        }
    }
    (!out.is_empty()).then(|| format!("xfade_opencl={}", out.join(":")))
}

fn filter_whitelisted_kv(name: &str, rest: &str, allowed: &[&str]) -> Option<String> {
    let mut out = Vec::new();
    for part in rest.split(':') {
        if part.is_empty() {
            continue;
        }
        let (k, v) = part.split_once('=')?;
        if !allowed.contains(&k) {
            return None;
        }
        out.push(format!("{k}={v}"));
    }
    (!out.is_empty()).then(|| format!("{name}={}", out.join(":")))
}

/// Convert CPU `eq=` options to `procamp_vaapi=` or `vpp_qsv=procamp=1:...` with proper
/// brightness rescaling (`eq` uses `-1.0..1.0`, ProcAmp uses `-100.0..100.0`). Returns `None`
/// when unsupported options such as `gamma` are present so CPU fallback handles them accurately.
fn upgrade_eq_to_procamp(filter: &str, rest: &str, include_enable: bool) -> Option<String> {
    let mut out = Vec::new();
    if include_enable {
        out.push("procamp=1".to_owned());
    }
    let mut mapped_any = false;
    for pair in rest.split(':') {
        if pair.is_empty() {
            continue;
        }
        let (key, val) = pair.split_once('=')?;
        let parsed: f64 = val.parse().ok()?;
        match key {
            "brightness" => {
                out.push(format!(
                    "brightness={:.2}",
                    (parsed * 100.0).clamp(-100.0, 100.0)
                ));
                mapped_any = true;
            }
            "contrast" => {
                out.push(format!("contrast={:.3}", parsed.clamp(0.0, 10.0)));
                mapped_any = true;
            }
            "saturation" => {
                out.push(format!("saturation={:.3}", parsed.clamp(0.0, 10.0)));
                mapped_any = true;
            }
            "hue" => {
                out.push(format!("hue={:.2}", parsed.clamp(-180.0, 180.0)));
                mapped_any = true;
            }
            _ => return None,
        }
    }
    mapped_any.then(|| format!("{filter}={}", out.join(":")))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn zero_copy_policy(backend: GpuBackend) -> GpuPolicy {
        GpuPolicy {
            preferred_backend: backend,
            filter_offload: true,
            zero_copy: true,
            ..GpuPolicy::default()
        }
    }

    #[test]
    fn blur_routing_preserves_kernel_and_fractional_sigma() {
        let mut notes = Vec::new();
        let policy = zero_copy_policy(GpuBackend::Vulkan);
        let gaussian = route_for_policy("gblur=sigma=0.2", false, &policy, &mut notes);
        assert!(gaussian.gpu_accelerated);
        assert_eq!(gaussian.filter_chain, "gblur_vulkan=sigma=0.2");

        let boxed = route_for_policy("boxblur=3:1", false, &policy, &mut notes);
        assert!(!boxed.gpu_accelerated);
        assert_eq!(boxed.filter_chain, "boxblur=3:1");

        let available = ["hwupload".to_owned(), "avgblur_vulkan".to_owned()];
        let fallback = route_with_filters(
            "gblur=sigma=0.2",
            false,
            &policy,
            GpuBackend::Vulkan,
            &available,
            &mut notes,
        );
        assert!(!fallback.gpu_accelerated);
        assert_eq!(fallback.filter_chain, "gblur=sigma=0.2");
    }

    #[test]
    fn scale_cuda_remaps_flags_and_rejects_unknown_keys() {
        let mut notes = Vec::new();
        let res = route_for_policy(
            "scale=w=1280:h=720:flags=lanczos",
            false,
            &zero_copy_policy(GpuBackend::Cuda),
            &mut notes,
        );
        assert!(res.gpu_accelerated);
        assert_eq!(
            res.filter_chain,
            "scale_cuda=w=1280:h=720:interp_algo=lanczos"
        );

        let fallback = route_for_policy(
            "scale=w=1280:h=720:sws_dither=bayer",
            false,
            &zero_copy_policy(GpuBackend::Cuda),
            &mut notes,
        );
        assert!(!fallback.gpu_accelerated);
    }

    #[test]
    fn bilateral_cuda_whitelists_options() {
        let mut notes = Vec::new();
        let ok = route_for_policy(
            "bilateral=sigmaS=2:sigmaR=0.1:window_size=5",
            false,
            &zero_copy_policy(GpuBackend::Cuda),
            &mut notes,
        );
        assert!(ok.gpu_accelerated);
        assert_eq!(
            ok.filter_chain,
            "bilateral_cuda=sigmaS=2:sigmaR=0.1:window_size=5"
        );

        let bad = route_for_policy(
            "bilateral=sigmaS=2:planes=1",
            false,
            &zero_copy_policy(GpuBackend::Cuda),
            &mut notes,
        );
        assert!(!bad.gpu_accelerated);
    }

    #[test]
    fn qsv_procamp_and_scale_qsv_translate_accurately() {
        let mut notes = Vec::new();
        let eq = route_for_policy(
            "eq=brightness=0.2:contrast=1.1:saturation=1.2",
            false,
            &zero_copy_policy(GpuBackend::Qsv),
            &mut notes,
        );
        assert!(eq.gpu_accelerated);
        assert_eq!(
            eq.filter_chain,
            "vpp_qsv=procamp=1:brightness=20.00:contrast=1.100:saturation=1.200"
        );

        let gamma = route_for_policy(
            "eq=gamma=1.3",
            false,
            &zero_copy_policy(GpuBackend::Qsv),
            &mut notes,
        );
        assert!(!gamma.gpu_accelerated);

        let sc = route_for_policy(
            "scale=1920:1080:flags=lanczos",
            false,
            &zero_copy_policy(GpuBackend::Qsv),
            &mut notes,
        );
        assert!(sc.gpu_accelerated);
        assert_eq!(sc.filter_chain, "scale_qsv=w=1920:h=1080:mode=hq");
    }

    #[test]
    fn d3d11va_vulkan_and_xfade_opencl_whitelists() {
        let mut notes = Vec::new();
        let d3d = route_for_policy(
            "scale=w=1280:h=720:format=nv12",
            false,
            &zero_copy_policy(GpuBackend::D3d11va),
            &mut notes,
        );
        assert!(d3d.gpu_accelerated);
        assert_eq!(
            d3d.filter_chain,
            "scale_d3d11=width=1280:height=720:format=nv12"
        );

        let nl = route_for_policy(
            "nlmeans=s=2:p=7:r=15",
            false,
            &zero_copy_policy(GpuBackend::Vulkan),
            &mut notes,
        );
        assert!(nl.gpu_accelerated);
        assert_eq!(nl.filter_chain, "nlmeans_vulkan=s=2:p=7:r=15");

        let nl_bad = route_for_policy(
            "nlmeans=s=2:pc=5",
            false,
            &zero_copy_policy(GpuBackend::Vulkan),
            &mut notes,
        );
        assert!(!nl_bad.gpu_accelerated);

        let gb_bad = route_for_policy(
            "gblur=sigma=3:steps=2",
            false,
            &zero_copy_policy(GpuBackend::Vulkan),
            &mut notes,
        );
        assert!(!gb_bad.gpu_accelerated);

        let xf_ok = route_for_policy(
            "xfade=transition=fade:duration=0.5:offset=1",
            false,
            &zero_copy_policy(GpuBackend::Amf),
            &mut notes,
        );
        assert!(xf_ok.gpu_accelerated);
        assert_eq!(
            xf_ok.filter_chain,
            "xfade_opencl=transition=fade:duration=0.5:offset=1"
        );

        let xf_bad = route_for_policy(
            "xfade=transition=pixelize:duration=0.5:offset=1",
            false,
            &zero_copy_policy(GpuBackend::Amf),
            &mut notes,
        );
        assert!(!xf_bad.gpu_accelerated);
    }
}
