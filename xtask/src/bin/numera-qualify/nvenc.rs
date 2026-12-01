//! A fixed CPU-filter/CUDA-transfer/NVENC profile for owner qualification.
use crate::{
    decode::{HEIGHT, WIDTH, h264_fixture, h264_pixels, h264_stream},
    windows::{hash_bytes, hash_file, run},
};
use anyhow::{Context, Result, ensure};
use serde_json::{Value, json};
use std::{
    path::Path,
    time::{Duration, Instant},
};
use tokio_util::sync::CancellationToken;

// Sample-domain oracle for this one CQP profile. A passing frame is at least
// 32.1 dB PSNR over all YUV samples, with independent per-sample error bounded.
const MAX_FRAME_MSE: u64 = 40;
const MAX_SAMPLE_ERROR: u8 = 54;
const LUMA: usize = WIDTH * HEIGHT;
const CHROMA: usize = LUMA / 4;
const FRAME_BYTES: usize = LUMA + CHROMA * 2;

fn args(input: &Path, output: &Path, cuda: &str) -> Result<Vec<String>> {
    let input = input.to_str().context("NVENC input path must use UTF-8")?;
    let output = output
        .to_str()
        .context("NVENC output path must use UTF-8")?;
    let sequence = [
        "-hide_banner",
        "-nostdin",
        "-v",
        "error",
        "-xerror",
        "-n",
        "-init_hw_device",
        cuda,
        "-filter_hw_device",
        "qualified",
        "-hwaccel",
        "none",
        "-c:v",
        "h264",
        "-threads",
        "2",
        "-i",
        input,
        "-map",
        "0:v:0",
        "-an",
        "-filter_threads",
        "1",
        "-vf",
        "hflip,format=nv12,hwupload",
        "-frames:v",
        "6",
        "-fps_mode",
        "passthrough",
        "-c:v",
        "h264_nvenc",
        "-pix_fmt",
        "cuda",
        "-profile:v",
        "high",
        "-preset",
        "p4",
        "-tune",
        "hq",
        "-rc",
        "constqp",
        "-qp",
        "18",
        "-g",
        "12",
        "-bf",
        "0",
        "-colorspace",
        "bt709",
        "-color_trc",
        "bt709",
        "-color_primaries",
        "bt709",
        "-color_range",
        "tv",
        "-f",
        "matroska",
        output,
    ];
    Ok(sequence.into_iter().map(String::from).collect())
}

fn measure_mirror(source: &[u8], actual: &[u8]) -> Result<Value> {
    ensure!(
        source.len() == actual.len() && source.len() == FRAME_BYTES * 6,
        "NVENC verification requires the complete six decoded 4:2:0 frames"
    );
    let mut frame_errors = Vec::with_capacity(6);
    for (source, actual) in source
        .chunks_exact(FRAME_BYTES)
        .zip(actual.chunks_exact(FRAME_BYTES))
    {
        let mut sum = 0u64;
        let mut max = 0u8;
        for (offset, count, stride) in [
            (0, LUMA, WIDTH),
            (LUMA, CHROMA, WIDTH / 2),
            (LUMA + CHROMA, CHROMA, WIDTH / 2),
        ] {
            let plane = offset..offset + count;
            let original = source[plane.clone()].chunks_exact(stride);
            let observed = actual[plane].chunks_exact(stride);
            for (original, observed) in original.zip(observed) {
                for (&expected, &value) in original.iter().rev().zip(observed) {
                    let error = expected.abs_diff(value);
                    max = max.max(error);
                    sum += u64::from(error).pow(2);
                }
            }
        }
        ensure!(
            sum <= FRAME_BYTES as u64 * MAX_FRAME_MSE && max <= MAX_SAMPLE_ERROR,
            "GPU encode failed the reflected fixture fidelity bound (squared sum {sum}, largest sample error {max})"
        );
        frame_errors
            .push(json!({"squared_error":sum, "max_sample_error":max, "samples":FRAME_BYTES}));
    }
    Ok(json!(frame_errors))
}

async fn reject_missing_device(ffmpeg: &Path, input: &Path, output: &Path) -> Result<()> {
    let command = args(input, output, "cuda=qualified:1")?;
    let refused = nw_platform::process::run(
        ffmpeg,
        &command,
        Duration::from_secs(15),
        8192,
        CancellationToken::new(),
    )
    .await
    .err()
    .context("Absent CUDA ordinal unexpectedly initialized")?;
    ensure!(
        refused.code == "PROCESS_FAILED"
            && (refused.message.contains("CUDA_ERROR_INVALID_DEVICE")
                || refused.message.contains("invalid device ordinal"))
            && !output.try_exists()?,
        "The strict missing-device case did not end at the CUDA device boundary"
    );
    Ok(())
}

pub(super) async fn exercise(
    ffmpeg: &Path,
    ffprobe: &Path,
    root: &Path,
    output: &Path,
) -> Result<Value> {
    let started = Instant::now();
    let fixture = h264_fixture(root);
    let emitted = output.join("h264-cpu-mirror-nvenc.mkv");
    let absent = output.join("h264-absent-cuda-device.mkv");
    let reference = h264_pixels(ffmpeg, &fixture).await?;
    let command = args(&fixture, &emitted, "cuda=qualified:0")?;
    run(ffmpeg, &command, 45, 8192).await?;
    let observed = h264_stream(ffprobe, &emitted).await?;
    let pixels = h264_pixels(ffmpeg, &emitted).await?;
    let errors = measure_mirror(&reference, &pixels)?;
    reject_missing_device(ffmpeg, &fixture, &absent).await?;
    let plan = args(
        Path::new("<verified-fixture>"),
        Path::new("<new-output>"),
        "cuda=qualified:0",
    )?;
    let (bytes, digest) = hash_file(&emitted)?;
    let (_, fixture_digest) = hash_file(&fixture)?;
    Ok(json!({
        "id":"component_h264_cpu_filter_cuda_nvenc_cqp18",
        "status":"supported_and_passed",
        "scope":"embedded_ffmpeg_component",
        "fixture_sha256":fixture_digest,
        "command_plan_sha256":hash_bytes(&serde_json::to_vec(&plan)?),
        "compute_stages":["cpu_h264_decode","cpu_hflip","cuda_nv12_upload","h264_nvenc_constqp","matroska_mux"],
        "output":{"bytes":bytes,"sha256":digest,"decoded_sha256":hash_bytes(&pixels),"stream":observed},
        "independent_mirror_oracle":{"max_frame_mse":MAX_FRAME_MSE,"max_sample_error":MAX_SAMPLE_ERROR,"frames":errors},
        "missing_cuda_device_rejected":true,
        "elapsed_ms":started.elapsed().as_millis(),
    }))
}
