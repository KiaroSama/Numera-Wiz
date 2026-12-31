//! Coalesced VRAM-resident GPU filter-chain compiler with minimal PCIe transfers.
use nw_domain::{avc_export::Rotation, gpu_accel::GpuBackend};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum GpuFilterOp {
    Scale {
        width: u32,
        height: u32,
        keep_aspect: bool,
    },
    Pad {
        width: u32,
        height: u32,
    },
    Transpose(Rotation),
    FlipHorizontal,
    FlipVertical,
    BoxBlur {
        radius: u8,
    },
    Deinterlace,
    ToneMap,
    Denoise {
        strength: u8,
    },
    Overlay {
        x: u32,
        y: u32,
    },
    Thumbnail {
        batch: u32,
    },
    SceneDetect {
        threshold_milli: u32,
    },
    CpuFilter(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CompiledFilterChain {
    pub filter_expr: String,
    pub gpu_ops: usize,
    pub cpu_ops: usize,
    pub transfers: usize,
}

fn has_filter(available: &[String], name: &str) -> bool {
    available.iter().any(|item| item == name)
}

fn upload_filter(backend: GpuBackend, available: &[String]) -> Option<&'static str> {
    match backend {
        GpuBackend::Cuda if has_filter(available, "hwupload_cuda") => {
            Some("format=nv12,hwupload_cuda")
        }
        GpuBackend::Cuda | GpuBackend::Vulkan | GpuBackend::Vaapi | GpuBackend::Qsv
            if has_filter(available, "hwupload") =>
        {
            Some("format=nv12,hwupload")
        }
        _ => None,
    }
}

fn download_filter(backend: GpuBackend) -> &'static str {
    match backend {
        GpuBackend::Cuda | GpuBackend::Vulkan | GpuBackend::Vaapi | GpuBackend::Qsv => {
            "hwdownload,format=nv12"
        }
        _ => "hwdownload",
    }
}

fn lower_op(backend: GpuBackend, available: &[String], op: &GpuFilterOp) -> (bool, String) {
    match op {
        GpuFilterOp::Scale {
            width,
            height,
            keep_aspect,
        } => {
            let aspect = if *keep_aspect {
                ":force_original_aspect_ratio=decrease"
            } else {
                ""
            };
            match backend {
                GpuBackend::Cuda if has_filter(available, "scale_cuda") => {
                    (true, format!("scale_cuda=w={width}:h={height}{aspect}"))
                }
                GpuBackend::Vulkan if has_filter(available, "scale_vulkan") => {
                    (true, format!("scale_vulkan=w={width}:h={height}"))
                }
                GpuBackend::Vaapi if has_filter(available, "scale_vaapi") => {
                    (true, format!("scale_vaapi=w={width}:h={height}"))
                }
                GpuBackend::Qsv if has_filter(available, "scale_qsv") => {
                    (true, format!("scale_qsv=w={width}:h={height}"))
                }
                GpuBackend::D3d11va if has_filter(available, "scale_d3d11") => {
                    (true, format!("scale_d3d11=width={width}:height={height}"))
                }
                _ => (false, format!("scale={width}:{height}{aspect}")),
            }
        }
        GpuFilterOp::Pad { width, height } => {
            if backend == GpuBackend::Cuda && has_filter(available, "pad_cuda") {
                (
                    true,
                    format!("pad_cuda=w={width}:h={height}:x=-1:y=-1:color=black"),
                )
            } else {
                (
                    false,
                    format!("pad={width}:{height}:(ow-iw)/2:(oh-ih)/2:black"),
                )
            }
        }
        GpuFilterOp::Transpose(rotation) => {
            let dir = match rotation {
                Rotation::None => return (true, String::new()),
                Rotation::Clockwise => "clock",
                Rotation::Counterclockwise => "cclock",
                Rotation::HalfTurn => "2",
            };
            match backend {
                GpuBackend::Cuda if has_filter(available, "transpose_cuda") => {
                    (true, format!("transpose_cuda=dir={dir}"))
                }
                GpuBackend::Vulkan if has_filter(available, "transpose_vulkan") => {
                    (true, format!("transpose_vulkan=dir={dir}"))
                }
                GpuBackend::Vaapi if has_filter(available, "transpose_vaapi") => {
                    (true, format!("transpose_vaapi=dir={dir}"))
                }
                _ => (false, format!("transpose={dir}")),
            }
        }
        GpuFilterOp::FlipHorizontal => {
            if backend == GpuBackend::Vulkan && has_filter(available, "hflip_vulkan") {
                (true, "hflip_vulkan".into())
            } else {
                (false, "hflip".into())
            }
        }
        GpuFilterOp::FlipVertical => {
            if backend == GpuBackend::Vulkan && has_filter(available, "vflip_vulkan") {
                (true, "vflip_vulkan".into())
            } else {
                (false, "vflip".into())
            }
        }
        GpuFilterOp::BoxBlur { radius } => {
            if backend == GpuBackend::Vulkan && has_filter(available, "gblur_vulkan") {
                (true, format!("gblur_vulkan=sigma={radius}"))
            } else if backend == GpuBackend::Vulkan && has_filter(available, "avgblur_vulkan") {
                (true, format!("avgblur_vulkan=sizeX={radius}"))
            } else if has_filter(available, "boxblur_opencl") {
                (true, format!("boxblur_opencl=luma_radius={radius}"))
            } else {
                (false, format!("boxblur={radius}:1"))
            }
        }
        GpuFilterOp::Deinterlace => match backend {
            GpuBackend::Cuda if has_filter(available, "bwdif_cuda") => (true, "bwdif_cuda".into()),
            GpuBackend::Cuda if has_filter(available, "yadif_cuda") => (true, "yadif_cuda".into()),
            GpuBackend::Vulkan if has_filter(available, "bwdif_vulkan") => {
                (true, "bwdif_vulkan".into())
            }
            GpuBackend::Vaapi if has_filter(available, "deinterlace_vaapi") => {
                (true, "deinterlace_vaapi".into())
            }
            GpuBackend::Qsv if has_filter(available, "deinterlace_qsv") => {
                (true, "deinterlace_qsv".into())
            }
            _ => (false, "bwdif".into()),
        },
        GpuFilterOp::ToneMap => {
            if has_filter(available, "tonemap_opencl") {
                (true, "tonemap_opencl=tonemap=hable".into())
            } else if has_filter(available, "libplacebo") {
                (true, "libplacebo=tonemapping=hable".into())
            } else {
                (
                    false,
                    "zscale=t=linear:npl=100,tonemap=hable,zscale=t=bt709".into(),
                )
            }
        }
        GpuFilterOp::Denoise { strength } => match backend {
            GpuBackend::Cuda if has_filter(available, "bilateral_cuda") => {
                (true, format!("bilateral_cuda=window_size={strength}"))
            }
            GpuBackend::Vulkan if has_filter(available, "nlmeans_vulkan") => {
                (true, format!("nlmeans_vulkan=s={strength}"))
            }
            _ => (false, format!("hqdn3d={strength}")),
        },
        GpuFilterOp::Overlay { x, y } => match backend {
            GpuBackend::Cuda if has_filter(available, "overlay_cuda") => {
                (true, format!("overlay_cuda=x={x}:y={y}"))
            }
            GpuBackend::Vulkan if has_filter(available, "overlay_vulkan") => {
                (true, format!("overlay_vulkan=x={x}:y={y}"))
            }
            _ => (false, format!("overlay=x={x}:y={y}")),
        },
        GpuFilterOp::Thumbnail { batch } => match backend {
            GpuBackend::Cuda if has_filter(available, "thumbnail_cuda") => {
                (true, format!("thumbnail_cuda=n={batch}"))
            }
            _ => (false, format!("thumbnail=n={batch}")),
        },
        GpuFilterOp::SceneDetect { threshold_milli } => {
            let whole = threshold_milli / 1000;
            let frac = threshold_milli % 1000;
            if backend == GpuBackend::Vulkan && has_filter(available, "scdet_vulkan") {
                (true, format!("scdet_vulkan=threshold={whole}.{frac:03}"))
            } else {
                (false, format!("scdet=threshold={whole}.{frac:03}"))
            }
        }
        GpuFilterOp::CpuFilter(raw) => (false, raw.clone()),
    }
}

/// Compile ordered operations into a single filter expression, keeping consecutive
/// GPU ops resident in VRAM and inserting upload/download only at boundaries.
pub fn compile_gpu_filter_chain(
    backend: GpuBackend,
    available_filters: &[String],
    ops: &[GpuFilterOp],
    zero_copy_in: bool,
    zero_copy_out: bool,
) -> CompiledFilterChain {
    let mut stages = Vec::new();
    let mut on_gpu = zero_copy_in && backend.is_hardware();
    let mut gpu_ops = 0usize;
    let mut cpu_ops = 0usize;
    let mut transfers = 0usize;

    for op in ops {
        let (wants_gpu, expr) = lower_op(backend, available_filters, op);
        if expr.is_empty() {
            continue;
        }
        if wants_gpu && !on_gpu {
            if let Some(upload) = upload_filter(backend, available_filters) {
                stages.push(upload.to_owned());
                on_gpu = true;
                transfers += 1;
            }
        } else if !wants_gpu && on_gpu {
            stages.push(download_filter(backend).to_owned());
            on_gpu = false;
            transfers += 1;
        }
        if wants_gpu && on_gpu {
            gpu_ops += 1;
        } else {
            cpu_ops += 1;
        }
        stages.push(expr);
    }

    if zero_copy_out && !on_gpu && backend.is_hardware() {
        if let Some(upload) = upload_filter(backend, available_filters) {
            stages.push(upload.to_owned());
            transfers += 1;
        }
    } else if !zero_copy_out && on_gpu {
        stages.push(download_filter(backend).to_owned());
        transfers += 1;
    }

    CompiledFilterChain {
        filter_expr: stages.join(","),
        gpu_ops,
        cpu_ops,
        transfers,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn coalesces_consecutive_cuda_ops_with_zero_transfers() {
        let avail = vec![
            "scale_cuda".into(),
            "pad_cuda".into(),
            "bwdif_cuda".into(),
            "hwupload_cuda".into(),
        ];
        let chain = compile_gpu_filter_chain(
            GpuBackend::Cuda,
            &avail,
            &[
                GpuFilterOp::Deinterlace,
                GpuFilterOp::Scale {
                    width: 1280,
                    height: 720,
                    keep_aspect: true,
                },
                GpuFilterOp::Pad {
                    width: 1280,
                    height: 720,
                },
            ],
            true,
            true,
        );
        assert_eq!(chain.gpu_ops, 3);
        assert_eq!(chain.cpu_ops, 0);
        assert_eq!(chain.transfers, 0);
        assert!(chain.filter_expr.contains("bwdif_cuda"));
        assert!(chain.filter_expr.contains("scale_cuda"));
        assert!(chain.filter_expr.contains("pad_cuda"));
    }

    #[test]
    fn inserts_minimal_download_upload_at_cpu_boundary() {
        let avail = vec!["scale_cuda".into(), "hwupload_cuda".into()];
        let chain = compile_gpu_filter_chain(
            GpuBackend::Cuda,
            &avail,
            &[
                GpuFilterOp::Scale {
                    width: 1280,
                    height: 720,
                    keep_aspect: false,
                },
                GpuFilterOp::CpuFilter("eq=contrast=1.1".into()),
            ],
            true,
            true,
        );
        assert_eq!(chain.gpu_ops, 1);
        assert_eq!(chain.cpu_ops, 1);
        assert_eq!(chain.transfers, 2);
        assert!(chain.filter_expr.contains("hwdownload,format=nv12"));
        assert!(chain.filter_expr.contains("format=nv12,hwupload_cuda"));
    }

    #[test]
    fn d3d11_scale_uses_ffmpeg_91_width_height_option_names() {
        let avail = vec!["scale_d3d11".into(), "hwupload".into()];
        let chain = compile_gpu_filter_chain(
            GpuBackend::D3d11va,
            &avail,
            &[GpuFilterOp::Scale {
                width: 1920,
                height: 1080,
                keep_aspect: false,
            }],
            true,
            true,
        );
        assert_eq!(chain.gpu_ops, 1);
        assert!(
            chain
                .filter_expr
                .contains("scale_d3d11=width=1920:height=1080"),
            "unexpected expr: {}",
            chain.filter_expr
        );
    }
}
