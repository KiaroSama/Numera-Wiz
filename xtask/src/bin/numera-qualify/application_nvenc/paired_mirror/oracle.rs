//! Independently read all six clocks and compare every Y, Cb and Cr sample.
use crate::{compute::text, windows::hash_file};
use anyhow::{Context, Result, ensure};
use nw_domain::avc_export::H264Profile;
use serde_json::{Value, json};
use std::{fs, path::Path, time::Duration};
use tokio_util::sync::CancellationToken;

pub(super) const BYTES_LIMIT: u64 = 1024 * 1024;
pub(super) const CLOCK: [i64; 6] = [0, 40, 80, 120, 160, 200];
pub(super) const MAX_MSE: u64 = 40;
pub(super) const MAX_SAMPLE_ERROR: u8 = 54;
const WIDTH: usize = 192;
const HEIGHT: usize = 128;
const FRAME_BYTES: usize = WIDTH * HEIGHT * 3 / 2;
const PICTURE_BYTES: usize = FRAME_BYTES * CLOCK.len();

async fn read(program: &Path, args: &[String], bytes: usize) -> Result<Vec<u8>> {
    let captured = nw_platform::process::run(
        program,
        args,
        Duration::from_secs(15),
        bytes,
        CancellationToken::new(),
    )
    .await?;
    ensure!(
        captured.diagnostic_bytes == 0,
        "The paired mirror component reported diagnostics"
    );
    Ok(captured.stdout)
}

pub(super) async fn fixture(ffmpeg: &Path, path: &Path) -> Result<()> {
    let args = [
        "-hide_banner",
        "-nostdin",
        "-v",
        "error",
        "-xerror",
        "-n",
        "-filter_threads",
        "1",
        "-f",
        "lavfi",
        "-i",
        "testsrc2=size=192x128:rate=25:duration=0.24",
        "-vf",
        "setsar=1/1,setparams=range=limited:color_primaries=bt709:color_trc=bt709:colorspace=bt709",
        "-c:v",
        "libx264",
        "-profile:v",
        "high",
        "-crf",
        "13",
        "-bf",
        "0",
        "-threads:v",
        "2",
        "-fps_mode",
        "passthrough",
        "-enc_time_base:v",
        "1/1000",
        "-fs",
        "1048576",
        "-f",
        "matroska",
        text(path)?,
    ]
    .map(String::from);
    read(ffmpeg, &args, 4096).await?;
    Ok(())
}

pub(super) fn identity(path: &Path) -> Result<(u64, String)> {
    let metadata = fs::symlink_metadata(path)?;
    ensure!(
        metadata.is_file() && (1..=BYTES_LIMIT).contains(&metadata.len()),
        "The paired mirror file exceeds its size bound or is not a regular file"
    );
    let measured = hash_file(path)?;
    ensure!(
        measured.0 == metadata.len(),
        "The paired mirror file changed during identity capture"
    );
    Ok(measured)
}

fn layout(picture: &Value) -> bool {
    picture["width"] == WIDTH
        && picture["height"] == HEIGHT
        && picture["pix_fmt"] == "yuv420p"
        && picture["sample_aspect_ratio"] == "1:1"
        && picture["color_range"] == "tv"
        && ["color_space", "color_transfer", "color_primaries"]
            .into_iter()
            .all(|field| picture[field] == "bt709")
}

pub(super) async fn clock(ffprobe: &Path, path: &Path) -> Result<Value> {
    let args = [
        "-v", "error", "-max_alloc", "67108864", "-max_pixels", "24576",
        "-threads", "1", "-show_streams", "-show_frames", "-show_packets",
        "-show_format", "-show_entries",
        "format=format_name:stream=index,codec_type,codec_name,profile,time_base,field_order,sample_aspect_ratio,width,height,pix_fmt,r_frame_rate,has_b_frames,color_range,color_space,color_transfer,color_primaries:frame=stream_index,pts,best_effort_timestamp,duration,sample_aspect_ratio,interlaced_frame,repeat_pict,width,height,pix_fmt,color_range,color_space,color_transfer,color_primaries:packet=stream_index,pts,dts,duration",
        "-of", "json=compact=1:string_validation=fail", "-i", text(path)?,
    ].map(String::from);
    let data = read(ffprobe, &args, 16 * 1024).await?;
    let probe = nw_domain::commands::decode_json(&data)?;
    let streams = probe["streams"]
        .as_array()
        .context("The paired mirror stream inventory is missing")?;
    let [stream] = streams.as_slice() else {
        anyhow::bail!("The paired mirror requires one video stream");
    };
    ensure!(
        probe["format"]["format_name"]
            .as_str()
            .is_some_and(|names| names.split(',').any(|name| name == "matroska"))
            && stream["index"] == 0
            && stream["codec_type"] == "video"
            && stream["codec_name"] == "h264"
            && H264Profile::from_probe(&stream["profile"]) == Some(H264Profile::High)
            && stream["field_order"] == "progressive"
            && stream["time_base"] == "1/1000"
            && stream["r_frame_rate"] == "25/1"
            && stream["has_b_frames"] == 0
            && layout(stream),
        "The paired mirror stream differs from the fixed H.264 High SDR profile"
    );
    let events = probe["packets_and_frames"]
        .as_array()
        .context("The paired mirror presentation events are missing")?;
    let mut seen = [0; 2];
    for event in events {
        let slot = match event["type"].as_str() {
            Some("packet") if event["pts"] == event["dts"] => 0,
            Some("frame")
                if event["pts"] == event["best_effort_timestamp"]
                    && event["interlaced_frame"] == 0
                    && event["repeat_pict"] == 0
                    && layout(event) =>
            {
                1
            }
            _ => anyhow::bail!("The paired mirror decoded event differs from the bounded layout"),
        };
        ensure!(
            seen[slot] < CLOCK.len()
                && CLOCK.get(seen[slot]).copied() == event["pts"].as_i64()
                && event["duration"] == 40
                && event["stream_index"] == 0,
            "The paired mirror presentation clock changed"
        );
        seen[slot] += 1;
    }
    ensure!(
        seen == [CLOCK.len(); 2],
        "The paired mirror requires six packets and six decoded pictures"
    );
    Ok(stream.clone())
}

pub(super) async fn pixels(ffmpeg: &Path, path: &Path) -> Result<Vec<u8>> {
    let args = [
        "-hide_banner",
        "-nostdin",
        "-v",
        "error",
        "-xerror",
        "-max_alloc",
        "67108864",
        "-max_pixels",
        "24576",
        "-hwaccel",
        "none",
        "-threads",
        "1",
        "-c:v",
        "h264",
        "-i",
        text(path)?,
        "-map",
        "0:v:0",
        "-frames:v",
        "7",
        "-c:v",
        "rawvideo",
        "-threads:v",
        "1",
        "-pix_fmt",
        "+yuv420p",
        "-fps_mode",
        "passthrough",
        "-f",
        "rawvideo",
        "pipe:1",
    ]
    .map(String::from);
    let raw = read(ffmpeg, &args, PICTURE_BYTES).await?;
    ensure!(
        raw.len() == PICTURE_BYTES,
        "The paired mirror requires all six complete decoded I420 pictures"
    );
    Ok(raw)
}

pub(super) fn compare(original: &[u8], actual: &[u8]) -> Result<Value> {
    ensure!(
        original.len() == PICTURE_BYTES && actual.len() == PICTURE_BYTES,
        "The paired mirror sample count differs"
    );
    let mut report = Vec::with_capacity(CLOCK.len());
    for (source, output) in original
        .as_chunks::<FRAME_BYTES>()
        .0
        .iter()
        .zip(actual.as_chunks::<FRAME_BYTES>().0.iter())
    {
        let mut planes = Vec::with_capacity(3);
        let mut offset = 0;
        for (plane, width, height) in [
            ("y", WIDTH, HEIGHT),
            ("cb", WIDTH / 2, HEIGHT / 2),
            ("cr", WIDTH / 2, HEIGHT / 2),
        ] {
            let samples = width * height;
            let end = offset + samples;
            let (sum, peak) = source[offset..end]
                .chunks_exact(width)
                .zip(output[offset..end].chunks_exact(width))
                .flat_map(|(source, output)| source.iter().rev().zip(output))
                .map(|(left, right)| left.abs_diff(*right))
                .fold((0u64, 0u8), |(sum, peak), error| {
                    (sum + u64::from(error).pow(2), peak.max(error))
                });
            ensure!(
                sum <= MAX_MSE * samples as u64 && peak <= MAX_SAMPLE_ERROR,
                "A paired mirror decoded plane exceeds the reviewed error bounds"
            );
            planes.push(json!({"plane":plane,"samples":samples,"squared_error":sum,"peak":peak}));
            offset = end;
        }
        report.push(planes);
    }
    Ok(json!(report))
}
