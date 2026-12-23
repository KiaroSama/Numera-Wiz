//! Verify the candidate AV1 sources and their exact software mirrors.

use super::{Case, FRAMES, HEIGHT, PathKind, WIDTH, decode_args, identity, path_text};
use crate::{
    owner_case_inputs::{
        CPU_TICKS,
        av1_review::{self, Control},
    },
    windows::{hash_bytes, run},
};
use anyhow::{Context, Result, ensure};
use serde_json::Value;
use std::path::Path;

pub(super) async fn check_clock(
    control: Control,
    ffprobe: &Path,
    source: &Path,
    case: &Case,
) -> Result<Value> {
    let args = [
        "-v", "error", "-threads", "1", "-c:v", case.cpu_decoder, "-show_streams", "-show_frames",
        "-show_entries",
        "stream=codec_name,codec_type,profile,mime_codec_string,time_base,field_order,sample_aspect_ratio,width,height,pix_fmt,color_range,color_space,color_transfer,color_primaries:frame=pts,interlaced_frame,width,height,pix_fmt,color_range,color_space,color_transfer,color_primaries",
        "-of", "json", "-i", path_text(source)?,
    ].map(str::to_owned);
    let probe: Value = serde_json::from_slice(&run(ffprobe, &args, 15, 16 * 1024).await?)?;
    let streams = probe["streams"]
        .as_array()
        .context("Missing AV1 CPU control streams")?;
    let [stream] = streams.as_slice() else {
        anyhow::bail!("The AV1 CPU control requires one video stream");
    };
    let frames = probe["frames"]
        .as_array()
        .context("Missing AV1 CPU control frames")?;
    let layout = |picture: &Value| {
        picture["width"] == WIDTH
            && picture["height"] == HEIGHT
            && picture["pix_fmt"] == case.planar()
            && picture["color_range"] == "tv"
            && ["color_space", "color_transfer", "color_primaries"]
                .into_iter()
                .all(|name| picture[name] == "bt709")
    };
    ensure!(
        stream["codec_name"] == "av1"
            && stream["codec_type"] == "video"
            && stream["time_base"] == "1/1000"
            && stream["sample_aspect_ratio"] == "1:1"
            && stream["field_order"] == "progressive"
            && control.preview_profile.accepts_probe_details(stream)
            && layout(stream)
            && frames.len() == FRAMES
            && frames.iter().zip(CPU_TICKS).all(|(frame, tick)| {
                frame["pts"].as_u64() == Some(tick)
                    && frame["interlaced_frame"] == 0
                    && layout(frame)
            }),
        "The AV1 CPU control differs from the reviewed layout or six-frame clock"
    );
    Ok(stream.clone())
}

pub(super) async fn prepare(
    control: Control,
    ffmpeg: &Path,
    ffprobe: &Path,
    case: &Case,
    source: &Path,
    fixture: &Value,
    reference: &[u8],
) -> Result<Value> {
    ensure!(
        identity(source)? == fixture["encoded"]
            && fixture["cpu_reference_sha256"] == hash_bytes(reference),
        "The source differs from the retained AV1 CPU reference"
    );
    check_clock(control, ffprobe, source, case).await?;
    let independent = super::hevc_cpu_control::reflected_planar(reference, case)?;
    let mut args = decode_args(case, source, PathKind::Cpu)?;
    let pipe = args.pop().context("Missing AV1 CPU mirror output")?;
    ensure!(pipe == "pipe:1", "Expected bounded raw AV1 CPU output");
    args.extend(["-vf".into(), "hflip,setsar=1/1:max=65535".into(), pipe]);
    let measured = run(ffmpeg, &args, 30, case.byte_count()).await?;
    ensure!(
        measured == independent
            && measured.as_slice() != reference
            && identity(source)? == fixture["encoded"],
        "The AV1 CPU filter differs from the independent mirror or held source"
    );
    av1_review::cpu_control(
        control,
        fixture,
        &hash_bytes(&independent),
        &hash_bytes(&measured),
    )
}
