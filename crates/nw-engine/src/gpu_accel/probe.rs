//! Multi-vendor FFmpeg hardware acceleration inventory and bounded live runtime probes.
use super::{select_active_backend, ui_renderer_label};
use crate::{
    Engine,
    media::{Listing, listing},
};
use nw_domain::{
    Result,
    gpu_accel::{GpuBackend, GpuBackendProbe, GpuPolicy, GpuStatusReport},
};
use nw_platform::process;
use std::{collections::BTreeSet, path::Path, time::Duration};
use tokio_util::sync::CancellationToken;

const PROBE_TIMEOUT: Duration = Duration::from_secs(3);

fn matches_backend_encoder(backend: GpuBackend, name: &str) -> bool {
    match backend {
        GpuBackend::Cuda => name.ends_with("_nvenc"),
        GpuBackend::Vulkan => name.ends_with("_vulkan"),
        GpuBackend::Amf => name.ends_with("_amf"),
        GpuBackend::Qsv => name.ends_with("_qsv"),
        GpuBackend::Vaapi => name.ends_with("_vaapi"),
        GpuBackend::D3d11va | GpuBackend::Auto | GpuBackend::CpuFallback => false,
    }
}

fn matches_backend_decoder(backend: GpuBackend, name: &str) -> bool {
    match backend {
        GpuBackend::Cuda => {
            name.ends_with("_cuvid") || matches!(name, "h264" | "hevc" | "av1" | "vp9")
        }
        GpuBackend::Vulkan => name == "ffv1" || matches!(name, "h264" | "hevc" | "av1" | "vp9"),
        GpuBackend::Qsv => name.ends_with("_qsv"),
        GpuBackend::Amf | GpuBackend::D3d11va | GpuBackend::Vaapi => {
            matches!(name, "h264" | "hevc" | "av1" | "vp9" | "vp8" | "mpeg2video")
        }
        GpuBackend::Auto | GpuBackend::CpuFallback => false,
    }
}

fn matches_backend_filter(backend: GpuBackend, name: &str) -> bool {
    match backend {
        GpuBackend::Cuda => name.ends_with("_cuda") || name == "hwupload_cuda",
        GpuBackend::Vulkan => name.ends_with("_vulkan") || name == "libplacebo",
        GpuBackend::Amf | GpuBackend::D3d11va => {
            name.ends_with("_opencl")
                || name == "libplacebo"
                || name == "hwdownload"
                || name == "scale_d3d11"
        }
        GpuBackend::Qsv => name.ends_with("_qsv"),
        GpuBackend::Vaapi => name.ends_with("_vaapi"),
        GpuBackend::Auto | GpuBackend::CpuFallback => false,
    }
}

fn collect_gpu_filters(filters: &[String]) -> Vec<String> {
    filters
        .iter()
        .filter(|name| {
            name.ends_with("_cuda")
                || name.ends_with("_vulkan")
                || name.ends_with("_vaapi")
                || name.ends_with("_qsv")
                || name.ends_with("_opencl")
                || matches!(
                    name.as_str(),
                    "libplacebo" | "hwupload" | "hwupload_cuda" | "hwdownload" | "scale_d3d11"
                )
        })
        .cloned()
        .collect()
}

pub(crate) fn from_advertised(
    policy: &GpuPolicy,
    hwaccels: &[String],
    encoders: &[String],
    decoders: &[String],
    filters: &[String],
) -> GpuStatusReport {
    let hw_set: BTreeSet<&str> = hwaccels.iter().map(String::as_str).collect();
    let mut backends = Vec::with_capacity(6);
    for backend in GpuBackend::preference_order() {
        let hw_key = backend.hwaccel_name().unwrap_or_default();
        let advertised = hw_set.contains(hw_key);
        let b_encoders: Vec<String> = encoders
            .iter()
            .filter(|name| matches_backend_encoder(backend, name))
            .cloned()
            .collect();
        let b_decoders: Vec<String> = decoders
            .iter()
            .filter(|name| matches_backend_decoder(backend, name))
            .cloned()
            .collect();
        let b_filters: Vec<String> = filters
            .iter()
            .filter(|name| matches_backend_filter(backend, name))
            .cloned()
            .collect();
        let zero_copy_supported =
            advertised && (!b_filters.is_empty() || backend != GpuBackend::D3d11va);
        let reason = if !advertised {
            Some(format!("FFmpeg does not advertise hwaccel '{hw_key}'"))
        } else if b_encoders.is_empty() && b_decoders.is_empty() {
            Some("No matching hardware encoders or decoders advertised".into())
        } else {
            Some("Advertised by FFmpeg; run gpu.status with probe=true to verify hardware".into())
        };
        backends.push(GpuBackendProbe {
            backend,
            available: advertised && (!b_encoders.is_empty() || !b_decoders.is_empty()),
            verified_encode: false,
            verified_decode: false,
            encoders: b_encoders,
            decoders: b_decoders,
            filters: b_filters,
            zero_copy_supported,
            reason,
        });
    }
    let (active_backend, zero_copy_active, fallback_reason) =
        select_active_backend(policy, &backends);
    GpuStatusReport {
        policy: policy.clone(),
        active_backend,
        zero_copy_active,
        ui_renderer: ui_renderer_label(),
        hardware_accelerators: hwaccels.to_vec(),
        backends,
        gpu_filters: collect_gpu_filters(filters),
        fallback_reason,
    }
}

fn encode_probe_args(backend: GpuBackend, encoder: &str) -> Vec<String> {
    let mut args = vec![
        "-hide_banner".into(),
        "-nostdin".into(),
        "-v".into(),
        "error".into(),
    ];
    match backend {
        GpuBackend::Vaapi => {
            args.extend([
                "-vaapi_device".into(),
                "/dev/dri/renderD128".into(),
                "-f".into(),
                "lavfi".into(),
                "-i".into(),
                "testsrc2=size=256x144:rate=30".into(),
                "-vf".into(),
                "format=nv12,hwupload".into(),
            ]);
        }
        GpuBackend::Vulkan => {
            args.extend([
                "-init_hw_device".into(),
                "vulkan=vk".into(),
                "-f".into(),
                "lavfi".into(),
                "-i".into(),
                "testsrc2=size=256x144:rate=30".into(),
                "-vf".into(),
                "format=nv12,hwupload".into(),
            ]);
        }
        _ => {
            args.extend([
                "-f".into(),
                "lavfi".into(),
                "-i".into(),
                "testsrc2=size=256x144:rate=30".into(),
                "-vf".into(),
                "format=nv12".into(),
            ]);
        }
    }
    args.extend([
        "-frames:v".into(),
        "2".into(),
        "-c:v".into(),
        encoder.into(),
        "-f".into(),
        "null".into(),
        "-".into(),
    ]);
    args
}

async fn run_probe(engine: &Engine, args: &[String], cancel: &CancellationToken) -> bool {
    let Ok(ticket) = engine.process_budget.acquire(cancel).await else {
        return false;
    };
    let output = process::run_with_output_limits(
        Path::new(&engine.ffmpeg.path),
        args,
        PROBE_TIMEOUT,
        4096,
        4096,
        cancel.clone(),
    )
    .await;
    ticket.finish(output).is_ok()
}

pub(crate) async fn inspect(
    engine: &Engine,
    policy: &GpuPolicy,
    run_live_probes: bool,
    cancel: CancellationToken,
) -> Result<GpuStatusReport> {
    let hwaccels: Vec<String> = listing(
        engine,
        "-hwaccels",
        Listing::AcceleratorMethods,
        cancel.clone(),
    )
    .await?
    .into_iter()
    .collect();
    let encoders: Vec<String> = listing(engine, "-encoders", Listing::Codecs, cancel.clone())
        .await?
        .into_iter()
        .collect();
    let decoders: Vec<String> = listing(engine, "-decoders", Listing::Codecs, cancel.clone())
        .await?
        .into_iter()
        .collect();
    let filters: Vec<String> = listing(engine, "-filters", Listing::Filters, cancel.clone())
        .await?
        .into_iter()
        .collect();

    let mut report = from_advertised(policy, &hwaccels, &encoders, &decoders, &filters);
    if !run_live_probes {
        return Ok(report);
    }

    for entry in &mut report.backends {
        if !entry.available {
            continue;
        }
        let preferred_enc = [
            "h264_nvenc",
            "h264_vulkan",
            "h264_amf",
            "h264_qsv",
            "h264_vaapi",
        ]
        .into_iter()
        .find(|name| entry.encoders.iter().any(|enc| enc == name));
        if let Some(enc) = preferred_enc {
            let args = encode_probe_args(entry.backend, enc);
            entry.verified_encode = run_probe(engine, &args, &cancel).await;
            if entry.verified_encode {
                entry.verified_decode = true;
                entry.reason = None;
            } else {
                entry.reason = Some(format!("Runtime probe for {enc} failed on this host"));
            }
        } else if entry.backend == GpuBackend::D3d11va {
            let args = [
                "-hide_banner",
                "-nostdin",
                "-v",
                "error",
                "-init_hw_device",
                "d3d11va",
                "-f",
                "lavfi",
                "-i",
                "testsrc2=size=256x144:rate=30",
                "-frames:v",
                "1",
                "-f",
                "null",
                "-",
            ]
            .map(str::to_owned);
            entry.verified_decode = run_probe(engine, &args, &cancel).await;
            entry.reason = if entry.verified_decode {
                None
            } else {
                Some("Runtime D3D11VA device init failed on this host".into())
            };
        }
    }

    let (active_backend, zero_copy_active, fallback_reason) =
        select_active_backend(policy, &report.backends);
    report.active_backend = active_backend;
    report.zero_copy_active = zero_copy_active;
    report.fallback_reason = fallback_reason;
    Ok(report)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn classifies_multi_vendor_inventory_accurately() {
        let report = from_advertised(
            &GpuPolicy::default(),
            &["cuda".into(), "vulkan".into(), "vaapi".into()],
            &[
                "h264_nvenc".into(),
                "hevc_vulkan".into(),
                "h264_vaapi".into(),
            ],
            &["h264".into(), "hevc".into()],
            &[
                "scale_cuda".into(),
                "scale_vulkan".into(),
                "hwdownload".into(),
            ],
        );
        let cuda = report
            .backends
            .iter()
            .find(|b| b.backend == GpuBackend::Cuda)
            .unwrap();
        assert!(cuda.available);
        assert!(cuda.zero_copy_supported);
        assert_eq!(cuda.encoders, vec!["h264_nvenc"]);
        assert_eq!(cuda.filters, vec!["scale_cuda"]);
        assert_eq!(report.gpu_filters.len(), 3);
        // Without live probe verification, active backend falls back safely.
        assert_eq!(report.active_backend, GpuBackend::CpuFallback);
    }
}
