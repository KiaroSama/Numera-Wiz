//! Unit tests covering GPU policy selection, probing, decode, filters, encode, and benchmark checks.
use super::*;
use crate::Engine;
use nw_domain::{
    avc_export::{
        Audio, Bitrate, ComputePolicy, Container, Encode, Preset, RateMode, Rotation, VideoCodec,
    },
    execution::DeadlinePolicy,
    gpu_accel::{
        GpuBackend as B, GpuBackendProbe, GpuBenchmarkCodec, GpuBenchmarkInput, GpuConfigureInput,
        GpuPolicy, GpuTuningMode as M,
    },
    mux::{CleanAction, CleanResolution, Stream, StreamKind},
    records::{Asset, FileIdentity, MediaProbe, Plan},
};
use std::sync::Arc;
use tokio_util::sync::CancellationToken;

fn fid(label: &str, byte: &str) -> FileIdentity {
    FileIdentity {
        path: format!("/nonexistent/{label}"),
        bytes: "1".into(),
        sha256: byte.repeat(32),
    }
}

fn engine(sha: &str) -> Engine {
    Engine {
        ffmpeg: fid("ffmpeg", sha),
        ffprobe: fid("ffprobe", "cc"),
        process_budget: Default::default(),
        component_capabilities: Default::default(),
        gpu: Default::default(),
    }
}

fn probe_entry(
    b: B,
    avail: bool,
    enc: bool,
    dec: bool,
    zc: bool,
    r: Option<&str>,
) -> GpuBackendProbe {
    let name = match b {
        B::Cuda => "h264_nvenc",
        B::Vulkan => "h264_vulkan",
        B::Amf => "h264_amf",
        B::Qsv => "h264_qsv",
        B::Vaapi => "h264_vaapi",
        _ => "h264_test",
    };
    GpuBackendProbe {
        backend: b,
        available: avail,
        verified_encode: enc,
        verified_decode: dec,
        encoders: if enc { vec![name.into()] } else { vec![] },
        decoders: if dec { vec!["h264".into()] } else { vec![] },
        filters: vec![],
        zero_copy_supported: zc,
        reason: r.map(str::to_owned),
    }
}

fn words(s: &str) -> Vec<String> {
    s.split_whitespace().map(str::to_owned).collect()
}

fn block_on<T>(f: impl std::future::Future<Output = T>) -> T {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap()
        .block_on(f)
}

fn cache_verified(eng: &Engine, b: B, enc: bool, dec: bool) {
    eng.gpu.store_cached(
        eng.ffmpeg.sha256.clone(),
        GpuStatusReport {
            policy: GpuPolicy::default(),
            active_backend: b,
            zero_copy_active: true,
            ui_renderer: ui_renderer_label(),
            hardware_accelerators: vec![b.hwaccel_name().unwrap_or_default().into()],
            backends: vec![probe_entry(b, true, enc, dec, true, None)],
            gpu_filters: words("hwupload scale_cuda"),
            fallback_reason: None,
        },
    );
}

fn sample_plan(codec: VideoCodec, compute: Option<ComputePolicy>) -> Plan {
    let stream = Stream {
        index: 0,
        kind: StreamKind::Video,
        codec: "h264".into(),
        tags: Default::default(),
        dispositions: Default::default(),
    };
    let probe = MediaProbe {
        probe_timeout: None,
        streams: vec![stream],
        stream_details: Default::default(),
        format: "matroska".into(),
        container_duration: None,
        global_tags: Default::default(),
        chapters: serde_json::json!([]),
        verification_scope: "unit".into(),
    };
    let source = Asset {
        source_object: None,
        display_name: "src.mkv".into(),
        id: "a1".into(),
        creator: "test".into(),
        identity: fid("src.mkv", "aa"),
        probe,
    };
    let resolution = CleanResolution {
        action: CleanAction::Remux,
        streams: vec![],
        outcomes: vec![],
        reasons: vec![],
        warnings: vec![],
        metadata_patch: None,
        chapter_import: None,
        preservation: Default::default(),
    };
    Plan {
        schema_version: 2,
        required_rights: None,
        creation_audit: None,
        id: "p1".into(),
        hash: "00".repeat(32),
        creator: "test".into(),
        source,
        output: "/out.mkv".into(),
        ffmpeg: fid("ffmpeg", "bb"),
        ffprobe: fid("ffprobe", "cc"),
        resolution,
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
        avc_export: Some(Encode {
            video_stream: 0,
            container: Container::Matroska,
            codec,
            crf: (codec != VideoCodec::Mpeg4).then_some(20),
            quantizer: (codec == VideoCodec::Mpeg4).then_some(4),
            bitrate: None,
            preset: Preset::Balanced,
            audio: Audio::Drop {},
            picture: None,
            compute,
        }),
        nvidia_binding: None,
        video_signaling: None,
        video_sample_aspect_ratio: None,
        cover_add: None,
        cover_edit: None,
    }
}

#[test]
fn select_active_backend_covers_preferred_unverified_and_fallback_paths() {
    let pref_cpu = GpuPolicy {
        preferred_backend: B::CpuFallback,
        ..Default::default()
    };
    let (b, zc) = (
        select_active_backend(&pref_cpu, &[]).0,
        select_active_backend(&pref_cpu, &[]).1,
    );
    assert_eq!((b, zc), (B::CpuFallback, false));
    assert!(
        select_active_backend(&pref_cpu, &[])
            .2
            .unwrap()
            .contains("preferred_backend=cpu_fallback")
    );

    let list = [
        probe_entry(B::Vulkan, true, true, true, true, None),
        probe_entry(B::Cuda, true, false, true, false, None),
    ];
    let p_cu = GpuPolicy {
        preferred_backend: B::Cuda,
        ..Default::default()
    };
    assert_eq!(select_active_backend(&p_cu, &list), (B::Cuda, false, None));

    let p_qsv = GpuPolicy {
        preferred_backend: B::Qsv,
        allow_cpu_fallback: false,
        ..Default::default()
    };
    let (b, _, r) = select_active_backend(&p_qsv, &list);
    assert!(b == B::CpuFallback && r.unwrap().contains("not verified"));

    let amf_down = [probe_entry(B::Amf, true, false, false, false, Some("drv"))];
    let p_amf = GpuPolicy {
        preferred_backend: B::Amf,
        allow_cpu_fallback: false,
        ..Default::default()
    };
    assert_eq!(
        select_active_backend(&p_amf, &amf_down),
        (B::CpuFallback, false, Some("drv".into()))
    );

    let mixed = [
        probe_entry(B::Amf, true, false, false, false, Some("no enc")),
        probe_entry(B::Vaapi, true, false, true, true, None),
    ];
    let fb_amf = GpuPolicy {
        preferred_backend: B::Amf,
        allow_cpu_fallback: true,
        ..Default::default()
    };
    assert_eq!(
        select_active_backend(&fb_amf, &mixed),
        (B::Vaapi, true, None)
    );
    assert!(!ui_renderer_label().is_empty());
}

#[test]
fn engine_gpu_accessors_cache_and_policy_gates() {
    let eng = engine("bb");
    assert!(eng.cached_gpu_status().is_none() && eng.gpu.cached_for("x").is_none());
    assert!(eng.active_gpu_for_playback().is_none() && eng.active_gpu_for_decode().is_none());
    assert!(eng.active_gpu_for_encode().is_none() && eng.active_gpu_for_render().is_none());

    cache_verified(&eng, B::Cuda, true, true);
    assert_eq!(eng.active_gpu_for_playback().unwrap().0, B::Cuda);
    assert_eq!(eng.active_gpu_for_decode().unwrap().0, B::Cuda);
    assert_eq!(eng.active_gpu_for_encode().unwrap().0, B::Cuda);
    assert_eq!(eng.active_gpu_for_render().unwrap().0, B::Cuda);
    assert_eq!(
        block_on(eng.gpu_status(false, CancellationToken::new()))
            .unwrap()
            .active_backend,
        B::Cuda
    );

    cache_verified(&eng, B::D3d11va, false, true);
    assert!(eng.active_gpu_for_decode().is_some() && eng.active_gpu_for_encode().is_none());

    let off = GpuConfigureInput {
        playback_hwaccel: Some(false),
        decode_hwaccel: Some(false),
        encode_hwaccel: Some(false),
        render_hwaccel: Some(false),
        ..Default::default()
    };
    eng.set_gpu_policy(&off).unwrap();
    assert!(eng.active_gpu_for_playback().is_none() && eng.active_gpu_for_decode().is_none());
    assert!(eng.active_gpu_for_encode().is_none() && eng.active_gpu_for_render().is_none());

    let cpu_only = GpuConfigureInput {
        mode: Some(M::CpuOnly),
        ..Default::default()
    };
    eng.set_gpu_policy(&cpu_only).unwrap();
    let app = apply_policy_to_report(&eng.gpu_policy(), &eng.cached_gpu_status().unwrap());
    assert_eq!(
        (app.active_backend, app.zero_copy_active),
        (B::CpuFallback, false)
    );

    let bad = GpuConfigureInput {
        extra_hw_frames: Some(128),
        ..Default::default()
    };
    assert_eq!(
        eng.set_gpu_policy(&bad).unwrap_err().code,
        "VALIDATION_ERROR"
    );

    let adv = block_on(eng.gpu_status_from_advertised(
        &words("cuda"),
        &words("h264_nvenc"),
        &words("h264_cuvid"),
        &words("scale_cuda"),
    ));
    assert_eq!(
        (adv.backends.len(), adv.active_backend),
        (6, B::CpuFallback)
    );
}

#[test]
fn probe_from_advertised_covers_all_six_backends_and_reasons() {
    let rep = probe::from_advertised(
        &GpuPolicy::default(),
        &words("cuda vulkan d3d11va qsv vaapi"),
        &words("h264_nvenc hevc_vulkan av1_amf h264_qsv vp9_vaapi"),
        &words("h264_cuvid ffv1 h264_qsv vp8 mpeg2video"),
        &words(
            "hwupload_cuda scale_vulkan tonemap_opencl scale_qsv scale_vaapi libplacebo hwdownload hwupload scale",
        ),
    );
    let get = |b| rep.backends.iter().find(|p| p.backend == b).unwrap();
    assert!(get(B::Cuda).available && get(B::Amf).available && get(B::D3d11va).zero_copy_supported);
    assert!(get(B::Vulkan).decoders.contains(&"ffv1".into()));
    assert!(get(B::Qsv).encoders.contains(&"h264_qsv".into()));
    assert!(get(B::Vaapi).filters.contains(&"scale_vaapi".into()));
    assert_eq!(rep.gpu_filters.len(), 8);

    let empty = probe::from_advertised(&GpuPolicy::default(), &words("d3d11va"), &[], &[], &[]);
    let d3d = empty
        .backends
        .iter()
        .find(|p| p.backend == B::D3d11va)
        .unwrap();
    let cu = empty
        .backends
        .iter()
        .find(|p| p.backend == B::Cuda)
        .unwrap();
    assert!(!d3d.available && !d3d.zero_copy_supported);
    assert!(d3d.reason.as_deref().unwrap().contains("No matching"));
    assert!(cu.reason.as_deref().unwrap().contains("does not advertise"));
}

#[test]
fn decode_helpers_cover_all_backends_and_splice() {
    use decode::{
        decode_threads, hwaccel_decode_prefix as pfx, splice_hwaccel_before_input as sp,
        supports_hw_decode as sup,
    };
    assert_eq!((decode_threads(true), decode_threads(false)), ("0", "2"));
    assert!(!sup(B::Auto, "h264") && !sup(B::CpuFallback, "h264") && sup(B::Vulkan, "ffv1"));
    assert!(!sup(B::Amf, "ffv1") && !sup(B::Qsv, "rawvideo"));

    let pol = GpuPolicy {
        extra_hw_frames: 20,
        zero_copy: true,
        ..Default::default()
    };
    for (b, hw, fmt) in [
        (B::Cuda, "cuda", "cuda"),
        (B::Vulkan, "vulkan", "vulkan"),
        (B::Amf, "d3d11va", "d3d11"),
        (B::D3d11va, "d3d11va", "d3d11"),
        (B::Qsv, "qsv", "qsv"),
        (B::Vaapi, "vaapi", "vaapi"),
    ] {
        let zc = pfx(b, "h264", &pol, true);
        assert!(zc.contains(&hw.into()) && zc.contains(&fmt.into()) && zc.contains(&"20".into()));
        assert!(!pfx(b, "h264", &pol, false).contains(&"-hwaccel_output_format".into()));
    }
    let off = GpuPolicy {
        decode_hwaccel: false,
        ..Default::default()
    };
    assert!(pfx(B::Cuda, "h264", &off, true).is_empty());

    let mut args = words("-hide_banner -i in.mkv");
    assert!(sp(&mut args, B::Vaapi, "hevc", &pol, true) && args[1] == "-hwaccel");
    assert!(args.contains(&"/dev/dri/renderD128".into()));
    assert!(!sp(&mut words("-hide_banner"), B::Cuda, "h264", &pol, true));
    assert!(!sp(&mut args, B::CpuFallback, "h264", &pol, true));
}

#[test]
fn filters_compiler_covers_all_ops_backends_and_boundaries() {
    use filters::{GpuFilterOp as Op, compile_gpu_filter_chain as cmp};
    let sc = |w, h, keep_aspect| Op::Scale {
        width: w,
        height: h,
        keep_aspect,
    };
    let vk_ops = [
        sc(640, 360, true),
        Op::Transpose(Rotation::None),
        Op::Transpose(Rotation::Clockwise),
        Op::FlipHorizontal,
        Op::FlipVertical,
        Op::BoxBlur { radius: 4 },
        Op::Deinterlace,
        Op::ToneMap,
        Op::SceneDetect {
            threshold_milli: 1234,
        },
    ];
    let vk_f = words(
        "hwupload scale_vulkan transpose_vulkan hflip_vulkan vflip_vulkan gblur_vulkan bwdif_vulkan libplacebo scdet_vulkan",
    );
    let vk = cmp(B::Vulkan, &vk_f, &vk_ops, false, false);
    assert_eq!((vk.gpu_ops, vk.cpu_ops, vk.transfers), (8, 0, 2));
    assert!(vk.filter_expr.contains("scdet_vulkan=threshold=1.234"));
    assert!(vk.filter_expr.starts_with("format=nv12,hwupload,"));
    assert!(vk.filter_expr.ends_with(",hwdownload,format=nv12"));

    let alt = cmp(
        B::Vulkan,
        &words("avgblur_vulkan boxblur_opencl tonemap_opencl"),
        &[Op::BoxBlur { radius: 2 }, Op::ToneMap],
        true,
        true,
    );
    assert!(alt.filter_expr.contains("avgblur_vulkan=sizeX=2"));
    assert!(alt.filter_expr.contains("tonemap_opencl=tonemap=hable"));

    let cu = cmp(
        B::Cuda,
        &words("transpose_cuda yadif_cuda boxblur_opencl hwupload_cuda"),
        &[
            Op::Transpose(Rotation::Counterclockwise),
            Op::Deinterlace,
            Op::BoxBlur { radius: 3 },
        ],
        true,
        true,
    );
    assert!(
        cu.filter_expr.contains("transpose_cuda=dir=cclock")
            && cu.filter_expr.contains("yadif_cuda")
    );
    assert!(cu.filter_expr.contains("boxblur_opencl=luma_radius=3"));

    let va = cmp(
        B::Vaapi,
        &words("scale_vaapi transpose_vaapi deinterlace_vaapi"),
        &[
            sc(320, 180, false),
            Op::Transpose(Rotation::HalfTurn),
            Op::Deinterlace,
        ],
        true,
        true,
    );
    assert!(
        va.filter_expr.contains("scale_vaapi=w=320:h=180")
            && va.filter_expr.contains("deinterlace_vaapi")
    );

    let qsv = cmp(
        B::Qsv,
        &words("scale_qsv deinterlace_qsv"),
        &[sc(1280, 720, false), Op::Deinterlace],
        true,
        true,
    );
    assert!(
        qsv.filter_expr.contains("scale_qsv=w=1280:h=720")
            && qsv.filter_expr.contains("deinterlace_qsv")
    );

    let cpu_ops = [
        sc(640, 360, true),
        Op::Pad {
            width: 640,
            height: 360,
        },
        Op::Transpose(Rotation::Clockwise),
        Op::FlipHorizontal,
        Op::FlipVertical,
        Op::BoxBlur { radius: 5 },
        Op::Deinterlace,
        Op::ToneMap,
        Op::SceneDetect {
            threshold_milli: 500,
        },
    ];
    let cpu = cmp(B::CpuFallback, &[], &cpu_ops, false, false);
    assert_eq!((cpu.gpu_ops, cpu.cpu_ops, cpu.transfers), (0, 9, 0));
    assert!(cpu.filter_expr.contains("scdet=threshold=0.500"));

    let d3d = cmp(
        B::D3d11va,
        &[],
        &[Op::CpuFilter("eq=brightness=0.1".into())],
        true,
        false,
    );
    assert!(d3d.filter_expr.starts_with("hwdownload,") && d3d.transfers == 1);
}

#[test]
fn encode_args_and_overrides_cover_all_backends() {
    use encode::{
        append_browser_gpu_output, build_gpu_export_override as ov, gpu_encode_args as ea,
    };
    let br = Bitrate {
        average_kbps: 4000,
        mode: RateMode::QualityVbr,
    };
    let strict = Bitrate {
        average_kbps: 2500,
        mode: RateMode::StrictSize,
    };
    let cases = [
        (
            B::Cuda,
            "h264_nvenc",
            M::Balanced,
            Preset::Balanced,
            None,
            Some(br),
            false,
            "8000k",
        ),
        (
            B::Cuda,
            "h264_nvenc",
            M::MaxThroughput,
            Preset::Slow,
            Some(0),
            None,
            false,
            "ll",
        ),
        (
            B::Amf,
            "hevc_amf",
            M::MaxQuality,
            Preset::Slow,
            Some(22),
            None,
            false,
            "cqp",
        ),
        (
            B::Amf,
            "h264_amf",
            M::MaxThroughput,
            Preset::Fast,
            None,
            Some(strict),
            true,
            "vbr_peak",
        ),
        (
            B::Qsv,
            "h264_qsv",
            M::Balanced,
            Preset::Balanced,
            Some(21),
            None,
            false,
            "-look_ahead",
        ),
        (
            B::Qsv,
            "av1_qsv",
            M::MaxThroughput,
            Preset::Fast,
            None,
            Some(br),
            true,
            "veryfast",
        ),
        (
            B::Qsv,
            "hevc_qsv",
            M::MaxQuality,
            Preset::Slow,
            Some(19),
            None,
            false,
            "veryslow",
        ),
        (
            B::Vaapi,
            "h264_vaapi",
            M::Balanced,
            Preset::Balanced,
            None,
            Some(br),
            false,
            "4000k",
        ),
        (
            B::Vaapi,
            "h264_vaapi",
            M::Balanced,
            Preset::Balanced,
            Some(24),
            None,
            false,
            "-qp",
        ),
        (
            B::Vulkan,
            "h264_vulkan",
            M::MaxThroughput,
            Preset::Fast,
            None,
            Some(br),
            true,
            "ull",
        ),
        (
            B::Vulkan,
            "hevc_vulkan",
            M::Balanced,
            Preset::Balanced,
            Some(20),
            None,
            false,
            "hq",
        ),
    ];
    for (b, enc, m, p, crf, rate, ll, needle) in cases {
        assert!(
            ea(b, enc, m, p, crf, rate, ll).iter().any(|a| a == needle),
            "{needle}"
        );
    }

    let mut out = Vec::new();
    append_browser_gpu_output(&mut out, B::Cuda, "h264_nvenc", M::Balanced);
    assert!(out.contains(&"-movflags".into()) && out.contains(&"pipe:1".into()));

    let (encs, flts, pol) = (
        words("h264_vaapi hevc_vulkan"),
        words("hwupload"),
        GpuPolicy::default(),
    );
    let plan = sample_plan(VideoCodec::H264, None);
    let cpu_vf = words("-i fd: -filter:v scale=640:360 -c:v libx264 -crf 20 -f matroska out.mkv");
    assert!(
        ov(B::Vaapi, &encs, &flts, &pol, &plan, &cpu_vf)
            .unwrap()
            .0
            .contains(&"scale=640:360,format=nv12,hwupload".into())
    );

    let cpu_no_vf = words("-i fd: -c:v libx264 -f matroska out.mkv");
    let no_zc = GpuPolicy {
        zero_copy: false,
        ..Default::default()
    };
    assert!(
        ov(B::Vaapi, &encs, &flts, &no_zc, &plan, &cpu_no_vf)
            .unwrap()
            .0
            .contains(&"format=nv12,hwupload".into())
    );

    let mismatch = sample_plan(
        VideoCodec::H264,
        Some(ComputePolicy::GpuAuto {
            backend: B::Vulkan,
            tuning: M::Balanced,
            zero_copy: true,
            allow_cpu_fallback: true,
        }),
    );
    assert!(ov(B::Cuda, &encs, &flts, &pol, &mismatch, &cpu_no_vf).is_none());
    let cpu_pol = GpuPolicy {
        mode: M::CpuOnly,
        ..Default::default()
    };
    assert!(ov(B::Vaapi, &encs, &flts, &cpu_pol, &plan, &cpu_no_vf).is_none());
    assert!(ov(B::Vaapi, &encs, &flts, &pol, &plan, &words("-i fd:")).is_none());
    let mut no_enc = plan;
    no_enc.avc_export = None;
    assert!(ov(B::Vaapi, &encs, &flts, &pol, &no_enc, &cpu_no_vf).is_none());
}

#[test]
fn benchmark_and_export_fallback_fail_cleanly_without_ffmpeg() {
    let eng = engine("bb");
    let cancel = CancellationToken::new();
    let bench_errs = [
        GpuBenchmarkInput {
            codec: GpuBenchmarkCodec::H264,
            frames: 5,
            width: None,
            height: None,
        },
        GpuBenchmarkInput {
            codec: GpuBenchmarkCodec::Hevc,
            frames: 12,
            width: Some(641),
            height: Some(360),
        },
    ];
    for bad in bench_errs {
        assert_eq!(
            block_on(benchmark::run(&eng, &bad, cancel.clone()))
                .unwrap_err()
                .code,
            "VALIDATION_ERROR"
        );
    }
    let miss = GpuBenchmarkInput {
        codec: GpuBenchmarkCodec::Av1,
        frames: 12,
        width: Some(640),
        height: Some(360),
    };
    assert!(block_on(eng.gpu_benchmark(&miss, cancel.clone())).is_err());

    let (src, dst) = (tempfile::tempfile().unwrap(), tempfile::tempfile().unwrap());
    let plan = sample_plan(VideoCodec::H264, Some(ComputePolicy::Auto {}));
    let observer: crate::Observer = Arc::new(|_| Box::pin(async { Ok(()) }));
    let args = words("-i fd: -c:v libx264 -f matroska out.mkv");
    cache_verified(&eng, B::Cuda, true, true);
    let call = encode::ExportFallbackCall {
        plan: &plan,
        cpu_args: &args,
        deadline: DeadlinePolicy::Finite { seconds: 2 },
        staging: &dst,
        cancel: &cancel,
        observer: &observer,
    };
    assert!(block_on(encode::run_export_with_gpu_fallback(&eng, src, call)).is_err());
}
