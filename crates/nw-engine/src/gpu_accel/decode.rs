//! Hardware-accelerated FFmpeg decode option builders with zero-copy VRAM residency.
use nw_domain::gpu_accel::{GpuBackend, GpuPolicy};

/// Return true when a codec is commonly decodable by hardware engines.
pub fn supports_hw_decode(backend: GpuBackend, codec: &str) -> bool {
    match backend {
        GpuBackend::Vulkan => matches!(
            codec,
            "h264" | "hevc" | "av1" | "vp9" | "vp8" | "mpeg2video" | "mjpeg" | "ffv1"
        ),
        GpuBackend::Cuda
        | GpuBackend::Amf
        | GpuBackend::Qsv
        | GpuBackend::Vaapi
        | GpuBackend::D3d11va => {
            matches!(
                codec,
                "h264" | "hevc" | "av1" | "vp9" | "vp8" | "mpeg2video" | "mjpeg"
            )
        }
        GpuBackend::Auto | GpuBackend::CpuFallback => false,
    }
}

/// Build FFmpeg input-side hardware decode arguments placed before `-i`.
pub fn hwaccel_decode_prefix(
    backend: GpuBackend,
    codec: &str,
    policy: &GpuPolicy,
    keep_in_vram: bool,
) -> Vec<String> {
    if !policy.gpu_enabled() || !policy.decode_hwaccel || !supports_hw_decode(backend, codec) {
        return Vec::new();
    }
    let frames = policy.extra_hw_frames.to_string();
    let zero_copy = keep_in_vram && policy.zero_copy;
    let mut args = Vec::new();
    match backend {
        GpuBackend::Cuda => {
            args.extend(["-hwaccel", "cuda", "-extra_hw_frames"].map(str::to_owned));
            args.push(frames);
            if zero_copy {
                args.extend(["-hwaccel_output_format", "cuda"].map(str::to_owned));
            }
        }
        GpuBackend::Vulkan => {
            args.extend(
                [
                    "-init_hw_device",
                    "vulkan=vk",
                    "-hwaccel",
                    "vulkan",
                    "-hwaccel_device",
                    "vk",
                    "-extra_hw_frames",
                ]
                .map(str::to_owned),
            );
            args.push(frames);
            if zero_copy {
                args.extend(["-hwaccel_output_format", "vulkan"].map(str::to_owned));
            }
        }
        GpuBackend::Amf | GpuBackend::D3d11va => {
            args.extend(["-hwaccel", "d3d11va", "-extra_hw_frames"].map(str::to_owned));
            args.push(frames);
            if zero_copy {
                args.extend(["-hwaccel_output_format", "d3d11"].map(str::to_owned));
            }
        }
        GpuBackend::Qsv => {
            args.extend(["-hwaccel", "qsv", "-extra_hw_frames"].map(str::to_owned));
            args.push(frames);
            if zero_copy {
                args.extend(["-hwaccel_output_format", "qsv"].map(str::to_owned));
            }
        }
        GpuBackend::Vaapi => {
            args.extend(
                [
                    "-hwaccel",
                    "vaapi",
                    "-vaapi_device",
                    "/dev/dri/renderD128",
                    "-extra_hw_frames",
                ]
                .map(str::to_owned),
            );
            args.push(frames);
            if zero_copy {
                args.extend(["-hwaccel_output_format", "vaapi"].map(str::to_owned));
            }
        }
        GpuBackend::Auto | GpuBackend::CpuFallback => {}
    }
    args
}

/// Optimal FFmpeg `-threads` count for non-deterministic accelerated paths.
pub const fn decode_threads(gpu_active: bool) -> &'static str {
    if gpu_active { "0" } else { "2" }
}

/// Insert hardware decode options directly before `-i` inside an existing FFmpeg argv.
/// Returns `true` when hardware decode options were applied.
pub fn splice_hwaccel_before_input(
    args: &mut Vec<String>,
    backend: GpuBackend,
    codec: &str,
    policy: &GpuPolicy,
    keep_in_vram: bool,
) -> bool {
    let prefix = hwaccel_decode_prefix(backend, codec, policy, keep_in_vram);
    if prefix.is_empty() {
        return false;
    }
    if let Some(pos) = args.iter().position(|arg| arg == "-i") {
        args.splice(pos..pos, prefix);
        true
    } else {
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cuda_zero_copy_prefix_sets_output_format_and_extra_frames() {
        let policy = GpuPolicy {
            extra_hw_frames: 24,
            ..Default::default()
        };
        let args = hwaccel_decode_prefix(GpuBackend::Cuda, "h264", &policy, true);
        assert_eq!(
            args,
            vec![
                "-hwaccel",
                "cuda",
                "-extra_hw_frames",
                "24",
                "-hwaccel_output_format",
                "cuda"
            ]
        );
    }

    #[test]
    fn vulkan_supports_ffv1_and_respects_cpu_fallback_and_zero_copy_off() {
        let policy = GpuPolicy {
            zero_copy: false,
            ..Default::default()
        };
        let args = hwaccel_decode_prefix(GpuBackend::Vulkan, "ffv1", &policy, true);
        assert!(args.contains(&"vulkan".to_owned()));
        assert!(!args.contains(&"-hwaccel_output_format".to_owned()));
        assert!(hwaccel_decode_prefix(GpuBackend::Cuda, "ffv1", &policy, true).is_empty());
        assert!(hwaccel_decode_prefix(GpuBackend::CpuFallback, "h264", &policy, true).is_empty());
    }
}
