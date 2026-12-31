//! Multi-vendor hardware encoder selection and tuned FFmpeg flags for max GPU throughput & quality.
use nw_domain::{
    avc_export::{Bitrate, Preset, VideoCodec},
    gpu_accel::{GpuBackend, GpuPolicy, GpuTuningMode},
};

pub fn gpu_encoder_for_codec(
    backend: GpuBackend,
    codec: VideoCodec,
    available_encoders: &[String],
) -> Option<&'static str> {
    let candidate = match (backend, codec) {
        (GpuBackend::Cuda, VideoCodec::H264) => "h264_nvenc",
        (GpuBackend::Cuda, VideoCodec::Hevc) => "hevc_nvenc",
        (GpuBackend::Cuda, VideoCodec::Av1) => "av1_nvenc",
        (GpuBackend::Amf, VideoCodec::H264) => "h264_amf",
        (GpuBackend::Amf, VideoCodec::Hevc) => "hevc_amf",
        (GpuBackend::Amf, VideoCodec::Av1) => "av1_amf",
        (GpuBackend::Qsv, VideoCodec::H264) => "h264_qsv",
        (GpuBackend::Qsv, VideoCodec::Hevc) => "hevc_qsv",
        (GpuBackend::Qsv, VideoCodec::Av1) => "av1_qsv",
        (GpuBackend::Qsv, VideoCodec::Vp9) => "vp9_qsv",
        (GpuBackend::Vaapi, VideoCodec::H264) => "h264_vaapi",
        (GpuBackend::Vaapi, VideoCodec::Hevc) => "hevc_vaapi",
        (GpuBackend::Vaapi, VideoCodec::Av1) => "av1_vaapi",
        (GpuBackend::Vaapi, VideoCodec::Vp9) => "vp9_vaapi",
        (GpuBackend::Vulkan, VideoCodec::H264) => "h264_vulkan",
        (GpuBackend::Vulkan, VideoCodec::Hevc) => "hevc_vulkan",
        (GpuBackend::Vulkan, VideoCodec::Av1) => "av1_vulkan",
        _ => return None,
    };
    available_encoders
        .iter()
        .any(|enc| enc == candidate)
        .then_some(candidate)
}

pub fn gpu_encode_args(
    backend: GpuBackend,
    encoder: &str,
    tuning: GpuTuningMode,
    preset: Preset,
    crf: Option<u8>,
    bitrate: Option<Bitrate>,
    low_latency: bool,
) -> Vec<String> {
    let mut args = vec!["-c:v".into(), encoder.into()];
    let max_cq = if encoder == "av1_nvenc" { 63 } else { 51 };
    let quality = crf.unwrap_or(18).clamp(1, max_cq).to_string();
    let max_speed = low_latency || tuning == GpuTuningMode::MaxThroughput;
    let max_quality = !low_latency && tuning == GpuTuningMode::MaxQuality;

    match backend {
        GpuBackend::Cuda => {
            let nv_preset = match (max_speed, max_quality, preset) {
                (true, _, _) | (_, _, Preset::Fast) => "p2",
                (_, true, _) | (_, _, Preset::Slow) => "p7",
                _ => "p5",
            };
            args.extend(["-preset", nv_preset].map(str::to_owned));
            if low_latency {
                args.extend(["-tune", "ull", "-bf", "0", "-surfaces", "8"].map(str::to_owned));
            } else if max_speed {
                args.extend(["-tune", "ll", "-surfaces", "16"].map(str::to_owned));
            } else {
                // FFmpeg 9.1 exposes `-tune uhq` on hevc_nvenc and av1_nvenc for MaxQuality.
                let nv_tune = if max_quality && matches!(encoder, "hevc_nvenc" | "av1_nvenc") {
                    "uhq"
                } else {
                    "hq"
                };
                args.extend(
                    [
                        "-tune",
                        nv_tune,
                        "-spatial-aq",
                        "1",
                        "-temporal-aq",
                        "1",
                        "-surfaces",
                        "24",
                        "-rc-lookahead",
                        if max_quality { "32" } else { "20" },
                        "-multipass",
                        if max_quality { "fullres" } else { "qres" },
                    ]
                    .map(str::to_owned),
                );
            }
            if let Some(br) = bitrate {
                let (peak, bufsize) = br.limits();
                args.extend([
                    "-rc".into(),
                    "vbr".into(),
                    "-b:v".into(),
                    format!("{}k", br.average_kbps),
                    "-maxrate:v".into(),
                    format!("{peak}k"),
                    "-bufsize:v".into(),
                    format!("{bufsize}k"),
                ]);
            } else {
                args.extend(["-rc", "vbr", "-cq"].map(str::to_owned));
                args.push(quality);
            }
        }
        GpuBackend::Amf => {
            args.extend(
                [
                    "-usage",
                    if low_latency {
                        "ultralowlatency"
                    } else {
                        "transcoding"
                    },
                    "-quality",
                    if max_speed {
                        "speed"
                    } else if max_quality {
                        "quality"
                    } else {
                        "balanced"
                    },
                    "-async_depth",
                    "16",
                ]
                .map(str::to_owned),
            );
            if let Some(br) = bitrate {
                args.extend([
                    "-rc".into(),
                    "vbr_peak".into(),
                    "-b:v".into(),
                    format!("{}k", br.average_kbps),
                ]);
            } else {
                args.extend(
                    ["-rc", "cqp", "-qp_i", &quality, "-qp_p", &quality].map(str::to_owned),
                );
            }
        }
        GpuBackend::Qsv => {
            let qsv_preset = if max_speed {
                "veryfast"
            } else if max_quality {
                "veryslow"
            } else {
                "medium"
            };
            args.extend(
                [
                    "-preset",
                    qsv_preset,
                    "-async_depth",
                    if max_speed { "16" } else { "8" },
                ]
                .map(str::to_owned),
            );
            // FFmpeg 9.1 only exposes `-look_ahead` on `h264_qsv` (HEVC/AV1 use `look_ahead_depth` with extbrc).
            if !low_latency && !max_speed && encoder == "h264_qsv" {
                args.extend(["-look_ahead", "1"].map(str::to_owned));
            }
            if let Some(br) = bitrate {
                args.extend(["-b:v".into(), format!("{}k", br.average_kbps)]);
            } else {
                args.extend(["-global_quality".into(), quality]);
            }
        }
        GpuBackend::Vaapi => {
            args.extend(["-async_depth", "8"].map(str::to_owned));
            if let Some(br) = bitrate {
                args.extend(["-b:v".into(), format!("{}k", br.average_kbps)]);
            } else {
                args.extend(["-qp".into(), quality]);
            }
        }
        GpuBackend::Vulkan => {
            args.extend(
                [
                    "-async_depth",
                    if max_speed { "16" } else { "8" },
                    "-tune",
                    if low_latency { "ull" } else { "hq" },
                ]
                .map(str::to_owned),
            );
            if let Some(br) = bitrate {
                args.extend(["-b:v".into(), format!("{}k", br.average_kbps)]);
            } else {
                args.extend(["-qp".into(), quality]);
            }
        }
        GpuBackend::Auto | GpuBackend::CpuFallback | GpuBackend::D3d11va => {}
    }
    args
}

/// Append hardware-accelerated ultra-low-latency fragmented MP4 output options for browser playback.
pub fn append_browser_gpu_output(
    args: &mut Vec<String>,
    backend: GpuBackend,
    encoder: &str,
    tuning: GpuTuningMode,
) {
    args.extend(["-map_metadata", "-1", "-map_chapters", "-1"].map(str::to_owned));
    args.extend(gpu_encode_args(
        backend,
        encoder,
        tuning,
        Preset::Fast,
        Some(23),
        None,
        true,
    ));
    args.extend(
        [
            "-bf",
            "0",
            "-force_key_frames",
            "expr:gte(t,n_forced*0.5)",
            "-fps_mode:v",
            "passthrough",
            "-enc_time_base:v",
            "filter",
            "-avoid_negative_ts",
            "disabled",
            "-use_editlist",
            "1",
            "-movflags",
            "+frag_keyframe+delay_moov+default_base_moof+skip_trailer",
            "-f",
            "mp4",
            "pipe:1",
        ]
        .map(str::to_owned),
    );
}

/// Build a runtime GPU-accelerated override argv for `Auto` / `GpuAuto` exports.
/// Never modifies deterministic `plan.argv_template`, `plan.hash`, or strict pinned policies.
pub fn build_gpu_export_override(
    backend: GpuBackend,
    encoders: &[String],
    filters: &[String],
    policy: &GpuPolicy,
    plan: &nw_domain::records::Plan,
    cpu_args: &[String],
) -> Option<(Vec<String>, bool)> {
    use nw_domain::avc_export::ComputePolicy;

    let encode = plan.avc_export.as_ref()?;
    if encode.codec == VideoCodec::Mpeg4 || !backend.is_hardware() {
        return None;
    }
    let (tuning, zero_copy, allow_cpu_fallback) = match &encode.compute {
        None | Some(ComputePolicy::Auto {}) => {
            (policy.mode, policy.zero_copy, policy.allow_cpu_fallback)
        }
        Some(ComputePolicy::GpuAuto {
            backend: req_backend,
            tuning,
            zero_copy,
            allow_cpu_fallback,
        }) => {
            if req_backend.is_hardware() && *req_backend != backend {
                return None;
            }
            (*tuning, *zero_copy, *allow_cpu_fallback)
        }
        Some(
            ComputePolicy::CpuOnly {}
            | ComputePolicy::CpuVerified { .. }
            | ComputePolicy::GpuVerified { .. }
            | ComputePolicy::GpuRequired { .. },
        ) => return None,
    };
    if tuning == GpuTuningMode::CpuOnly {
        return None;
    }
    let gpu_encoder = gpu_encoder_for_codec(backend, encode.codec, encoders)?;
    let cv_pos = cpu_args.iter().position(|flag| flag == "-c:v")?;
    let mut effective_policy = policy.clone();
    effective_policy.mode = tuning;
    effective_policy.zero_copy = zero_copy;

    // Strip CPU-only video encoder and rate-control flags while preserving
    // output clock, -filter:v, audio (-c:a/-b:a), MP4 tags, and staging path.
    let mut gpu_args = Vec::with_capacity(cpu_args.len() + 16);
    let mut i = 0;
    while i < cpu_args.len() {
        if i == cv_pos {
            gpu_args.extend(gpu_encode_args(
                backend,
                gpu_encoder,
                tuning,
                encode.preset,
                encode.crf,
                encode.bitrate,
                false,
            ));
            i += 2;
            continue;
        }
        let flag = cpu_args[i].as_str();
        if matches!(
            flag,
            "-preset"
                | "-deadline"
                | "-cpu-used"
                | "-lag-in-frames"
                | "-auto-alt-ref"
                | "-mbd"
                | "-pix_fmt"
                | "-bf"
                | "-x265-params"
                | "-svtav1-params"
                | "-crf"
                | "-q:v"
                | "-b:v"
                | "-maxrate:v"
                | "-bufsize:v"
                | "-minrate:v"
        ) {
            i += 2;
            continue;
        }
        gpu_args.push(cpu_args[i].clone());
        i += 1;
    }

    let needs_hw_surface = matches!(backend, GpuBackend::Vaapi | GpuBackend::Vulkan);
    let has_filter = gpu_args.iter().any(|arg| arg == "-filter:v");
    let source_codec = plan
        .source
        .probe
        .streams
        .iter()
        .find(|s| s.index == encode.video_stream)
        .map(|s| s.codec.as_str())
        .unwrap_or_default();

    let keep_in_vram = zero_copy && !has_filter && needs_hw_surface;
    super::decode::splice_hwaccel_before_input(
        &mut gpu_args,
        backend,
        source_codec,
        &effective_policy,
        keep_in_vram,
    );

    if needs_hw_surface && !keep_in_vram {
        let upload = if backend == GpuBackend::Cuda && filters.iter().any(|f| f == "hwupload_cuda")
        {
            "format=nv12,hwupload_cuda"
        } else {
            "format=nv12,hwupload"
        };
        if let Some(vf_idx) = gpu_args.iter().position(|arg| arg == "-filter:v")
            && vf_idx + 1 < gpu_args.len()
        {
            gpu_args[vf_idx + 1] = format!("{},{upload}", gpu_args[vf_idx + 1]);
        } else {
            let insert_at = gpu_args.len().saturating_sub(3);
            gpu_args.splice(
                insert_at..insert_at,
                ["-filter:v".to_owned(), upload.to_owned()],
            );
        }
    }

    Some((gpu_args, allow_cpu_fallback))
}

/// Borrowed inputs for executing an export with optional verified GPU acceleration.
pub(crate) struct ExportFallbackCall<'a> {
    pub(crate) plan: &'a nw_domain::records::Plan,
    pub(crate) cpu_args: &'a [String],
    pub(crate) deadline: nw_domain::execution::DeadlinePolicy,
    pub(crate) staging: &'a std::fs::File,
    pub(crate) cancel: &'a tokio_util::sync::CancellationToken,
    pub(crate) observer: &'a crate::Observer,
}

/// Run an export using a verified GPU override when eligible, falling back
/// cleanly to the exact reviewed CPU command on a settled GPU error.
pub(crate) async fn run_export_with_gpu_fallback(
    engine: &crate::Engine,
    input: std::fs::File,
    call: ExportFallbackCall<'_>,
) -> nw_domain::Result<nw_platform::process::RunOutput> {
    let gpu_override = engine
        .active_gpu_for_encode()
        .and_then(|(backend, policy, probe)| {
            let status = engine.cached_gpu_status()?;
            build_gpu_export_override(
                backend,
                &probe.encoders,
                &status.gpu_filters,
                &policy,
                call.plan,
                call.cpu_args,
            )
        });
    let Some((gpu_args, allow_fallback)) = gpu_override else {
        return crate::progress::run(
            std::path::Path::new(&engine.ffmpeg.path),
            call.cpu_args,
            call.deadline,
            input,
            call.cancel.clone(),
            call.observer,
        )
        .await;
    };
    let retry_in = allow_fallback.then(|| input.try_clone().ok()).flatten();
    let gpu_res = crate::progress::run(
        std::path::Path::new(&engine.ffmpeg.path),
        &gpu_args,
        call.deadline,
        input,
        call.cancel.clone(),
        call.observer,
    )
    .await;
    match (gpu_res, retry_in) {
        (Ok(ok), _) => Ok(ok),
        (Err(err), Some(mut cpu_in)) if !nw_domain::execution::process_lifetime_uncertain(&err) => {
            let _ = std::io::Seek::rewind(&mut cpu_in);
            let _ = call.staging.set_len(0);
            let _ = std::io::Seek::rewind(&mut &*call.staging);
            tracing::debug!(code = %err.code, "GPU export failed; retrying reviewed CPU args");
            crate::progress::run(
                std::path::Path::new(&engine.ffmpeg.path),
                call.cpu_args,
                call.deadline,
                cpu_in,
                call.cancel.clone(),
                call.observer,
            )
            .await
        }
        (Err(err), _) => Err(err),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_plan(
        codec: VideoCodec,
        compute: Option<nw_domain::avc_export::ComputePolicy>,
    ) -> nw_domain::records::Plan {
        let asset = nw_domain::records::Asset {
            source_object: None,
            display_name: "src.mkv".into(),
            id: "a1".into(),
            creator: "test".into(),
            identity: nw_domain::records::FileIdentity {
                path: "/src.mkv".into(),
                bytes: "100".into(),
                sha256: "aa".repeat(32),
            },
            probe: nw_domain::records::MediaProbe {
                probe_timeout: None,
                streams: vec![nw_domain::mux::Stream {
                    index: 0,
                    kind: nw_domain::mux::StreamKind::Video,
                    codec: "h264".into(),
                    tags: Default::default(),
                    dispositions: Default::default(),
                }],
                stream_details: Default::default(),
                format: "matroska".into(),
                container_duration: None,
                global_tags: Default::default(),
                chapters: serde_json::json!([]),
                verification_scope: "unit".into(),
            },
        };
        let encode = nw_domain::avc_export::Encode {
            video_stream: 0,
            container: nw_domain::avc_export::Container::Matroska,
            codec,
            crf: if codec == VideoCodec::Mpeg4 {
                None
            } else {
                Some(20)
            },
            quantizer: (codec == VideoCodec::Mpeg4).then_some(4),
            bitrate: None,
            preset: Preset::Balanced,
            audio: nw_domain::avc_export::Audio::Drop {},
            picture: None,
            compute,
        };
        nw_domain::records::Plan {
            schema_version: 2,
            required_rights: None,
            creation_audit: None,
            id: "p1".into(),
            hash: "00".repeat(32),
            creator: "test".into(),
            source: asset,
            output: "/out.mkv".into(),
            ffmpeg: nw_domain::records::FileIdentity {
                path: "ffmpeg".into(),
                bytes: "1".into(),
                sha256: "bb".repeat(32),
            },
            ffprobe: nw_domain::records::FileIdentity {
                path: "ffprobe".into(),
                bytes: "1".into(),
                sha256: "cc".repeat(32),
            },
            resolution: nw_domain::mux::CleanResolution {
                action: nw_domain::mux::CleanAction::Remux,
                streams: vec![],
                outcomes: vec![],
                reasons: vec![],
                warnings: vec![],
                metadata_patch: None,
                chapter_import: None,
                preservation: Default::default(),
            },
            argv_template: vec![],
            created_at: "1".into(),
            expires_at: "2".into(),
            verification_scope: "unit".into(),
            execution_limits: None,
            file_times: None,
            packet_cut: None,
            added_tracks: vec![],
            audio_normalization: vec![],
            subtitle_burn: None,
            audio_edit: None,
            media_join: None,
            video_retime: None,
            avc_export: Some(encode),
            nvidia_binding: None,
            video_signaling: None,
            video_sample_aspect_ratio: None,
            cover_add: None,
            cover_edit: None,
        }
    }

    #[test]
    fn gpu_export_override_rewrites_auto_and_gpu_auto_and_respects_exclusions() {
        use nw_domain::avc_export::ComputePolicy;

        let encoders = vec![
            "h264_nvenc".into(),
            "hevc_vulkan".into(),
            "av1_amf".into(),
            "h264_qsv".into(),
            "h264_vaapi".into(),
        ];
        let filters = vec!["hwupload_cuda".into(), "hwupload".into()];
        let policy = GpuPolicy::default();
        let cpu_args = [
            "-hide_banner",
            "-i",
            "fd:",
            "-c:v",
            "libx264",
            "-preset",
            "medium",
            "-pix_fmt",
            "yuv420p",
            "-bf",
            "0",
            "-threads:v",
            "2",
            "-crf",
            "20",
            "-c:a",
            "aac",
            "-b:a",
            "128k",
            "-f",
            "matroska",
            "out.mkv",
        ]
        .map(str::to_owned);

        // Auto rewrites to NVENC and preserves audio/output.
        let plan_auto = sample_plan(VideoCodec::H264, Some(ComputePolicy::Auto {}));
        let (rewritten, fallback) = build_gpu_export_override(
            GpuBackend::Cuda,
            &encoders,
            &filters,
            &policy,
            &plan_auto,
            &cpu_args,
        )
        .unwrap();
        assert!(fallback);
        assert!(rewritten.contains(&"h264_nvenc".to_owned()));
        assert!(!rewritten.contains(&"libx264".to_owned()));
        assert!(rewritten.contains(&"-hwaccel".to_owned()));
        assert!(rewritten.contains(&"-c:a".to_owned()));
        assert!(rewritten.contains(&"128k".to_owned()));

        // GpuAuto with Vulkan + HEVC uses hevc_vulkan and keeps zero-copy surfaces.
        let plan_vk = sample_plan(
            VideoCodec::Hevc,
            Some(ComputePolicy::GpuAuto {
                backend: GpuBackend::Auto,
                tuning: GpuTuningMode::MaxQuality,
                zero_copy: true,
                allow_cpu_fallback: false,
            }),
        );
        let (vk_args, vk_fallback) = build_gpu_export_override(
            GpuBackend::Vulkan,
            &encoders,
            &filters,
            &policy,
            &plan_vk,
            &cpu_args,
        )
        .unwrap();
        assert!(!vk_fallback);
        assert!(vk_args.contains(&"hevc_vulkan".to_owned()));
        assert!(vk_args.contains(&"-hwaccel_output_format".to_owned()));

        // CpuOnly and Mpeg4 stay untouched.
        let plan_cpu = sample_plan(VideoCodec::H264, Some(ComputePolicy::CpuOnly {}));
        assert!(
            build_gpu_export_override(
                GpuBackend::Cuda,
                &encoders,
                &filters,
                &policy,
                &plan_cpu,
                &cpu_args
            )
            .is_none()
        );
        let plan_mp4 = sample_plan(VideoCodec::Mpeg4, Some(ComputePolicy::Auto {}));
        assert!(
            build_gpu_export_override(
                GpuBackend::Cuda,
                &encoders,
                &filters,
                &policy,
                &plan_mp4,
                &cpu_args
            )
            .is_none()
        );
    }

    #[test]
    fn maps_encoders_across_all_hardware_vendors() {
        let encs = vec![
            "h264_nvenc".into(),
            "hevc_amf".into(),
            "av1_qsv".into(),
            "vp9_vaapi".into(),
            "hevc_vulkan".into(),
        ];
        assert_eq!(
            gpu_encoder_for_codec(GpuBackend::Cuda, VideoCodec::H264, &encs),
            Some("h264_nvenc")
        );
        assert_eq!(
            gpu_encoder_for_codec(GpuBackend::Amf, VideoCodec::Hevc, &encs),
            Some("hevc_amf")
        );
        assert_eq!(
            gpu_encoder_for_codec(GpuBackend::Qsv, VideoCodec::Av1, &encs),
            Some("av1_qsv")
        );
        assert_eq!(
            gpu_encoder_for_codec(GpuBackend::Vaapi, VideoCodec::Vp9, &encs),
            Some("vp9_vaapi")
        );
        assert_eq!(
            gpu_encoder_for_codec(GpuBackend::Vulkan, VideoCodec::Hevc, &encs),
            Some("hevc_vulkan")
        );
        assert_eq!(
            gpu_encoder_for_codec(GpuBackend::Cuda, VideoCodec::Mpeg4, &encs),
            None
        );
    }

    #[test]
    fn nvenc_quality_and_low_latency_flags_are_distinct() {
        let hq = gpu_encode_args(
            GpuBackend::Cuda,
            "h264_nvenc",
            GpuTuningMode::MaxQuality,
            Preset::Slow,
            Some(18),
            None,
            false,
        );
        assert!(hq.contains(&"p7".to_owned()));
        assert!(hq.contains(&"-spatial-aq".to_owned()));
        assert!(hq.contains(&"-temporal-aq".to_owned()));
        assert!(hq.contains(&"fullres".to_owned()));

        let ull = gpu_encode_args(
            GpuBackend::Cuda,
            "h264_nvenc",
            GpuTuningMode::MaxThroughput,
            Preset::Fast,
            Some(23),
            None,
            true,
        );
        assert!(ull.contains(&"p2".to_owned()));
        assert!(ull.contains(&"ull".to_owned()));
        assert!(ull.contains(&"-bf".to_owned()));

        let av1_uhq = gpu_encode_args(
            GpuBackend::Cuda,
            "av1_nvenc",
            GpuTuningMode::MaxQuality,
            Preset::Slow,
            Some(63),
            None,
            false,
        );
        assert!(av1_uhq.contains(&"uhq".to_owned()));
        assert!(av1_uhq.contains(&"63".to_owned()));
    }
}
