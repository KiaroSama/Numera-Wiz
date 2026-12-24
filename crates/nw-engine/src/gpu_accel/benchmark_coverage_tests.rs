//! Deterministic unit tests covering `gpu_accel::benchmark` helpers and runtime paths.
use super::*;
use crate::Engine;
#[cfg(unix)]
use nw_domain::gpu_accel::{GpuBackend, GpuConfigureInput, GpuTuningMode};
use nw_domain::{
    avc_export::VideoCodec,
    gpu_accel::{GpuBenchmarkCodec, GpuBenchmarkInput},
    records::FileIdentity,
};
#[cfg(unix)]
use std::path::Path;
use std::time::Duration;
use tokio_util::sync::CancellationToken;

fn block_on<T>(future: impl std::future::Future<Output = T>) -> T {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap()
        .block_on(future)
}

#[test]
fn benchmark_pure_helpers_map_codecs_fps_and_source_args() {
    assert_eq!(
        benchmark::map_codec(GpuBenchmarkCodec::H264),
        VideoCodec::H264
    );
    assert_eq!(
        benchmark::map_codec(GpuBenchmarkCodec::Hevc),
        VideoCodec::Hevc
    );
    assert_eq!(
        benchmark::map_codec(GpuBenchmarkCodec::Av1),
        VideoCodec::Av1
    );

    assert_eq!(benchmark::fps_for(30, Duration::ZERO), 0.0);
    assert_eq!(benchmark::fps_for(30, Duration::from_secs(2)), 15.0);
    assert_eq!(benchmark::fps_for(10, Duration::from_secs(3)), 3.33);

    let args = benchmark::base_source_args(640, 360, 24);
    assert_eq!(
        args,
        vec![
            "-hide_banner",
            "-nostdin",
            "-v",
            "error",
            "-f",
            "lavfi",
            "-i",
            "testsrc2=size=640x360:rate=30",
            "-frames:v",
            "24",
        ]
    );
}

#[test]
fn benchmark_run_rejects_invalid_dimensions_before_launching() {
    let unused = FileIdentity {
        path: "/nonexistent/ffmpeg".into(),
        bytes: "1".into(),
        sha256: "aa".repeat(32),
    };
    let engine = Engine {
        ffmpeg: unused.clone(),
        ffprobe: unused,
        process_budget: Default::default(),
        component_capabilities: Default::default(),
        gpu: Default::default(),
    };
    let bad = GpuBenchmarkInput {
        codec: GpuBenchmarkCodec::H264,
        frames: 12,
        width: Some(64),
        height: Some(64),
    };
    assert!(block_on(benchmark::run(&engine, &bad, CancellationToken::new())).is_err());
}

#[cfg(unix)]
mod unix_stub_tests {
    use super::*;
    use nw_platform::files::SourceStamp;
    use std::os::unix::fs::PermissionsExt;

    fn write_stub_ffmpeg(
        dir: &Path,
        name: &str,
        hwaccels: &str,
        encoders: &str,
        decoders: &str,
        filters: &str,
        gpu_fail: bool,
    ) -> FileIdentity {
        let path = dir.join(name);
        let gpu_body = if gpu_fail {
            "echo 'simulated gpu encode failure' 1>&2\nexit 1"
        } else {
            "printf 'gpu-encoded-bytes'\nexit 0"
        };
        let script = format!(
            "#!/bin/sh\n\
args=\" $* \"\n\
case \"$args\" in\n\
  *\" -hwaccels \"*)\n\
    printf 'Hardware acceleration methods:\\n{hwaccels}\\n'\n\
    exit 0\n\
    ;;\n\
  *\" -encoders \"*)\n\
    printf 'Encoders:\\n{encoders}\\n'\n\
    exit 0\n\
    ;;\n\
  *\" -decoders \"*)\n\
    printf 'Decoders:\\n{decoders}\\n'\n\
    exit 0\n\
    ;;\n\
  *\" -filters \"*)\n\
    printf 'Filters:\\n{filters}\\n'\n\
    exit 0\n\
    ;;\n\
  *\" -frames:v 2 \"*)\n\
    exit 0\n\
    ;;\n\
  *\" h264_nvenc \"*|*\" h264_vaapi \"*|*\" h264_vulkan \"*|*\" hevc_nvenc \"*|*\" av1_nvenc \"*)\n\
    {gpu_body}\n\
    ;;\n\
  *\" libx264 \"*|*\" libx265 \"*|*\" libsvtav1 \"*)\n\
    printf 'cpu-encoded-bytes'\n\
    exit 0\n\
    ;;\n\
esac\n\
exit 0\n"
        );
        std::fs::write(&path, script).unwrap();
        let mut perms = std::fs::metadata(&path).unwrap().permissions();
        perms.set_mode(0o755);
        std::fs::set_permissions(&path, perms).unwrap();
        let resolved = path.canonicalize().unwrap();
        let stamp = SourceStamp::capture_resolved(&resolved).unwrap();
        let len = stamp.byte_len().unwrap();
        stamp
            .identity_with_limit(&CancellationToken::new(), len)
            .unwrap()
    }

    fn engine_with_stub(id: FileIdentity) -> Engine {
        Engine {
            ffmpeg: id.clone(),
            ffprobe: id,
            process_budget: Default::default(),
            component_capabilities: Default::default(),
            gpu: Default::default(),
        }
    }

    fn input(codec: GpuBenchmarkCodec) -> GpuBenchmarkInput {
        GpuBenchmarkInput {
            codec,
            frames: 12,
            width: Some(256),
            height: Some(144),
        }
    }

    #[test]
    fn benchmark_runs_cpu_only_and_av1_preset_with_stub_ffmpeg() {
        let dir = tempfile::tempdir().unwrap();
        let stub = write_stub_ffmpeg(dir.path(), "ffmpeg-cpu", "", "", "", "", false);
        let eng = engine_with_stub(stub);
        eng.set_gpu_policy(&GpuConfigureInput {
            mode: Some(GpuTuningMode::CpuOnly),
            ..Default::default()
        })
        .unwrap();

        let h264 = block_on(benchmark::run(
            &eng,
            &input(GpuBenchmarkCodec::H264),
            CancellationToken::new(),
        ))
        .unwrap();
        assert_eq!(h264.codec, GpuBenchmarkCodec::H264);
        assert_eq!(h264.width, 256);
        assert_eq!(h264.height, 144);
        assert_eq!(h264.frames, 12);
        assert_eq!(h264.cpu.path, "cpu");
        assert_eq!(h264.cpu.backend, GpuBackend::CpuFallback);
        assert_eq!(h264.cpu.encoder, "libx264");
        assert_eq!(h264.cpu.output_bytes, b"cpu-encoded-bytes".len() as u64);
        assert!(h264.gpu.is_none());
        assert!(h264.speedup_factor.is_none());
        assert!(h264.fallback_reason.is_some());

        let av1 =
            block_on(eng.gpu_benchmark(&input(GpuBenchmarkCodec::Av1), CancellationToken::new()))
                .unwrap();
        assert_eq!(av1.cpu.encoder, "libsvtav1");
        assert!(av1.gpu.is_none());
    }

    #[test]
    fn benchmark_covers_cuda_vaapi_and_vulkan_hardware_paths() {
        let dir = tempfile::tempdir().unwrap();
        for (name, hwaccel, encoder, expected_backend) in [
            ("ffmpeg-cuda", "cuda", "h264_nvenc", GpuBackend::Cuda),
            ("ffmpeg-vaapi", "vaapi", "h264_vaapi", GpuBackend::Vaapi),
            ("ffmpeg-vulkan", "vulkan", "h264_vulkan", GpuBackend::Vulkan),
        ] {
            let stub = write_stub_ffmpeg(
                dir.path(),
                name,
                hwaccel,
                &format!(" V..... {encoder}"),
                " V..... h264",
                " .. hwupload V->V",
                false,
            );
            let eng = engine_with_stub(stub);
            let report = block_on(benchmark::run(
                &eng,
                &input(GpuBenchmarkCodec::H264),
                CancellationToken::new(),
            ))
            .unwrap();
            let gpu = report.gpu.expect("hardware benchmark should run");
            assert_eq!(gpu.path, "gpu");
            assert_eq!(gpu.backend, expected_backend);
            assert_eq!(gpu.encoder, encoder);
            assert_eq!(gpu.frames, 12);
            assert_eq!(gpu.output_bytes, b"gpu-encoded-bytes".len() as u64);
            assert!(report.fallback_reason.is_none());
            if report.cpu.fps > 0.0 && gpu.fps > 0.0 {
                assert!(report.speedup_factor.is_some());
            }
        }
    }

    #[test]
    fn benchmark_reports_missing_gpu_encoder_and_gpu_encode_failure() {
        let dir = tempfile::tempdir().unwrap();
        // Hardware backend verified for H.264, but no AV1 encoder advertised.
        let stub = write_stub_ffmpeg(
            dir.path(),
            "ffmpeg-no-av1",
            "cuda",
            " V..... h264_nvenc",
            " V..... h264",
            " .. scale_cuda V->V",
            false,
        );
        let eng = engine_with_stub(stub);
        let missing = block_on(benchmark::run(
            &eng,
            &input(GpuBenchmarkCodec::Av1),
            CancellationToken::new(),
        ))
        .unwrap();
        assert!(missing.gpu.is_none());
        assert!(
            missing
                .fallback_reason
                .as_deref()
                .unwrap_or_default()
                .contains("No hardware encoder available")
        );

        // Live probe passes (-frames:v 2), but full benchmark encode fails.
        let fail_stub = write_stub_ffmpeg(
            dir.path(),
            "ffmpeg-gpu-fail",
            "cuda",
            " V..... h264_nvenc",
            " V..... h264",
            " .. scale_cuda V->V",
            true,
        );
        let fail_eng = engine_with_stub(fail_stub);
        let failed = block_on(benchmark::run(
            &fail_eng,
            &input(GpuBenchmarkCodec::H264),
            CancellationToken::new(),
        ))
        .unwrap();
        assert!(failed.gpu.is_none());
        assert!(
            failed
                .fallback_reason
                .as_deref()
                .unwrap_or_default()
                .contains("GPU benchmark failed on h264_nvenc")
        );

        // Also cover Hevc CPU encoder selection.
        let hevc = block_on(benchmark::run(
            &fail_eng,
            &input(GpuBenchmarkCodec::Hevc),
            CancellationToken::new(),
        ))
        .unwrap();
        assert_eq!(hevc.cpu.encoder, "libx265");
        assert!(hevc.gpu.is_none());
    }
}
