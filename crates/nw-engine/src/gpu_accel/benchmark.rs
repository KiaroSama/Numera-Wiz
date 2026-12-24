//! Bounded GPU-vs-CPU encode benchmark executed through the local verified FFmpeg build.
use super::encode::{gpu_encode_args, gpu_encoder_for_codec};
use crate::Engine;
use nw_domain::{
    Result,
    avc_export::{Preset, VideoCodec},
    gpu_accel::{
        GpuBackend, GpuBenchmarkCodec, GpuBenchmarkInput, GpuBenchmarkReport, GpuBenchmarkRun,
        GpuTuningMode,
    },
};
use nw_platform::process;
use std::{
    path::Path,
    time::{Duration, Instant},
};
use tokio_util::sync::CancellationToken;

const BENCHMARK_TIMEOUT: Duration = Duration::from_secs(30);

pub(super) fn map_codec(codec: GpuBenchmarkCodec) -> VideoCodec {
    match codec {
        GpuBenchmarkCodec::H264 => VideoCodec::H264,
        GpuBenchmarkCodec::Hevc => VideoCodec::Hevc,
        GpuBenchmarkCodec::Av1 => VideoCodec::Av1,
    }
}

pub(super) fn fps_for(frames: u16, elapsed: Duration) -> f64 {
    let secs = elapsed.as_secs_f64();
    if secs > 0.0 {
        ((f64::from(frames) / secs) * 100.0).round() / 100.0
    } else {
        0.0
    }
}

async fn run_timed_encode(
    engine: &Engine,
    args: &[String],
    cancel: &CancellationToken,
) -> Result<(u64, Duration)> {
    let ticket = engine.process_budget.acquire(cancel).await?;
    let started = Instant::now();
    let result = process::run_with_output_limits(
        Path::new(&engine.ffmpeg.path),
        args,
        BENCHMARK_TIMEOUT,
        16 * 1024,
        16 * 1024,
        cancel.clone(),
    )
    .await;
    let elapsed = started.elapsed();
    let output = ticket.finish(result)?;
    Ok((output.stdout.len() as u64, elapsed))
}

pub(super) fn base_source_args(width: u16, height: u16, frames: u16) -> Vec<String> {
    vec![
        "-hide_banner".into(),
        "-nostdin".into(),
        "-v".into(),
        "error".into(),
        "-f".into(),
        "lavfi".into(),
        "-i".into(),
        format!("testsrc2=size={width}x{height}:rate=30"),
        "-frames:v".into(),
        frames.to_string(),
    ]
}

pub(crate) async fn run(
    engine: &Engine,
    input: &GpuBenchmarkInput,
    cancel: CancellationToken,
) -> Result<GpuBenchmarkReport> {
    let (width, height) = input.resolved_dimensions()?;
    let frames = input.frames;
    let status = engine.gpu_status(true, cancel.clone()).await?;

    // CPU baseline
    let cpu_encoder = input.codec.cpu_encoder();
    let mut cpu_args = base_source_args(width, height, frames);
    cpu_args.extend(
        [
            "-pix_fmt",
            "yuv420p",
            "-c:v",
            cpu_encoder,
            "-preset",
            match input.codec {
                GpuBenchmarkCodec::Av1 => "10",
                _ => "veryfast",
            },
            "-f",
            "null",
            "-",
        ]
        .map(str::to_owned),
    );
    let (cpu_bytes, cpu_elapsed) = run_timed_encode(engine, &cpu_args, &cancel).await?;
    let cpu = GpuBenchmarkRun {
        path: "cpu".into(),
        backend: GpuBackend::CpuFallback,
        encoder: cpu_encoder.into(),
        zero_copy: false,
        frames,
        elapsed_ms: cpu_elapsed.as_millis() as u64,
        fps: fps_for(frames, cpu_elapsed),
        output_bytes: cpu_bytes,
    };

    // Active verified GPU run (if available)
    let mut gpu = None;
    let mut fallback_reason = status.fallback_reason.clone();
    if status.active_backend.is_hardware() {
        let backend = status.active_backend;
        let enc_list = status
            .backends
            .iter()
            .find(|item| item.backend == backend)
            .map(|item| item.encoders.as_slice())
            .unwrap_or(&[]);
        if let Some(encoder) = gpu_encoder_for_codec(backend, map_codec(input.codec), enc_list) {
            let mut gpu_args = base_source_args(width, height, frames);
            if matches!(backend, GpuBackend::Vaapi) {
                gpu_args.insert(4, "-vaapi_device".into());
                gpu_args.insert(5, "/dev/dri/renderD128".into());
                gpu_args.extend(["-vf", "format=nv12,hwupload"].map(str::to_owned));
            } else if matches!(backend, GpuBackend::Vulkan) {
                gpu_args.insert(4, "-init_hw_device".into());
                gpu_args.insert(5, "vulkan=vk".into());
                gpu_args.extend(["-vf", "format=nv12,hwupload"].map(str::to_owned));
            } else {
                gpu_args.extend(["-vf", "format=nv12"].map(str::to_owned));
            }
            gpu_args.extend(gpu_encode_args(
                backend,
                encoder,
                if status.policy.mode == GpuTuningMode::CpuOnly {
                    GpuTuningMode::Balanced
                } else {
                    status.policy.mode
                },
                Preset::Fast,
                Some(23),
                None,
                false,
            ));
            gpu_args.extend(["-f", "null", "-"].map(str::to_owned));
            match run_timed_encode(engine, &gpu_args, &cancel).await {
                Ok((gpu_bytes, gpu_elapsed)) => {
                    gpu = Some(GpuBenchmarkRun {
                        path: "gpu".into(),
                        backend,
                        encoder: encoder.into(),
                        zero_copy: status.zero_copy_active,
                        frames,
                        elapsed_ms: gpu_elapsed.as_millis() as u64,
                        fps: fps_for(frames, gpu_elapsed),
                        output_bytes: gpu_bytes,
                    });
                    fallback_reason = None;
                }
                Err(error) => {
                    fallback_reason = Some(format!(
                        "GPU benchmark failed on {encoder}: {}",
                        error.message
                    ));
                }
            }
        } else {
            fallback_reason = Some(format!(
                "No hardware encoder available on {} for {:?}",
                backend.label(),
                input.codec
            ));
        }
    }

    let speedup_factor = gpu.as_ref().and_then(|run| {
        if cpu.fps > 0.0 && run.fps > 0.0 {
            Some(((run.fps / cpu.fps) * 100.0).round() / 100.0)
        } else {
            None
        }
    });

    Ok(GpuBenchmarkReport {
        codec: input.codec,
        width,
        height,
        frames,
        gpu,
        cpu,
        speedup_factor,
        fallback_reason,
    })
}
