//! Candidate CPU proof for the fixed HEVC Main 8-bit horizontal reflection.

use super::{CASES, FRAMES, HEIGHT, PathKind, WIDTH, decode, identity, path_text};
use crate::{
    owner_case_inputs::{CPU_TICKS, hevc_main8_review},
    windows::{hash_bytes, run},
};
use anyhow::{Context, Result, ensure};
use nw_domain::avc_export::HevcProfile;
use serde_json::Value;
use std::{fs, path::Path};

async fn check_clock(ffprobe: &Path, input: &Path, decoder: &str) -> Result<()> {
    let args = [
        "-v", "error", "-threads", "1", "-c:v", decoder, "-show_streams", "-show_frames",
        "-show_entries",
        "stream=codec_name,codec_type,profile,time_base,field_order,sample_aspect_ratio,width,height,pix_fmt,color_range,color_space,color_transfer,color_primaries:frame=pts,interlaced_frame,width,height,pix_fmt,color_range,color_space,color_transfer,color_primaries",
        "-of", "json", "-i", path_text(input)?,
    ].map(str::to_owned);
    let probe: Value = serde_json::from_slice(&run(ffprobe, &args, 15, 16 * 1024).await?)?;
    let streams = probe["streams"]
        .as_array()
        .context("Missing HEVC CPU control stream inventory")?;
    let [stream] = streams.as_slice() else {
        anyhow::bail!("The HEVC CPU control must contain exactly one video stream");
    };
    let frames = probe["frames"]
        .as_array()
        .context("Missing independent HEVC CPU control frame clock")?;
    let layout_matches = |picture: &Value| {
        picture["width"] == WIDTH
            && picture["height"] == HEIGHT
            && picture["pix_fmt"] == "yuv420p"
            && picture["color_range"] == "tv"
            && ["color_space", "color_transfer", "color_primaries"]
                .into_iter()
                .all(|name| picture[name] == "bt709")
    };
    ensure!(
        stream["codec_name"] == decoder
            && stream["codec_type"] == "video"
            && stream["time_base"] == "1/1000"
            && stream["sample_aspect_ratio"] == "1:1"
            && stream["field_order"] == "progressive"
            && (decoder != "hevc"
                || HevcProfile::from_probe(&stream["profile"]) == Some(HevcProfile::Main))
            && layout_matches(stream)
            && frames.len() == FRAMES
            && frames.iter().zip(CPU_TICKS).all(|(frame, tick)| {
                frame["pts"].as_u64() == Some(tick)
                    && frame["interlaced_frame"] == 0
                    && layout_matches(frame)
            }),
        "The HEVC CPU control changed the admitted picture layout or exact presentation clock"
    );
    Ok(())
}

fn reflected_planar(reference: &[u8]) -> Result<Vec<u8>> {
    const LUMA_BYTES: usize = WIDTH * HEIGHT;
    const FRAME_BYTES: usize = LUMA_BYTES * 3 / 2;
    ensure!(
        reference.len() == FRAMES * FRAME_BYTES,
        "The HEVC CPU control requires the complete H.264 reference"
    );
    let mut reflected = Vec::with_capacity(reference.len());
    for frame in reference.chunks_exact(FRAME_BYTES) {
        let (luma, chroma) = frame.split_at(LUMA_BYTES);
        for row in luma
            .chunks_exact(WIDTH)
            .chain(chroma.chunks_exact(WIDTH / 2))
        {
            reflected.extend(row.iter().rev().copied());
        }
    }
    Ok(reflected)
}

pub(super) async fn prepare(
    ffmpeg: &Path,
    ffprobe: &Path,
    source: &Path,
    fixture: &Value,
    reference: &[u8],
    temporary_parent: &Path,
) -> Result<Value> {
    ensure!(
        identity(source)? == fixture["encoded"]
            && fixture["cpu_reference_sha256"] == hash_bytes(reference),
        "The H.264 source differs from the retained HEVC CPU control input"
    );
    check_clock(ffprobe, source, "h264").await?;
    let expected = reflected_planar(reference)?;
    ensure!(
        expected.as_slice() != reference,
        "The H.264 source cannot distinguish the mirror control"
    );
    let temporary = temporary_parent.join(".hevc-main8-cpu-control");
    fs::create_dir(&temporary)?;
    let output = temporary.join("output.mkv");
    let verified = async {
        let args = [
            "-hide_banner", "-nostdin", "-v", "error", "-xerror", "-n", "-filter_threads", "1",
            "-hwaccel", "none", "-threads", "2", "-c:v", "h264", "-i", path_text(source)?,
            "-map", "0:v:0", "-an", "-frames:v", "6", "-pix_fmt", "yuv420p", "-threads:v", "1",
            "-c:v", "libx265", "-profile:v", "main", "-preset", "ultrafast",
            "-vf", "hflip,setsar=1/1:max=65535,setparams=range=limited:color_primaries=bt709:color_trc=bt709:colorspace=bt709",
            "-color_range", "tv", "-colorspace", "bt709", "-color_trc", "bt709", "-color_primaries", "bt709",
            "-x265-params", "lossless=1:pools=none:frame-threads=1:bframes=0:colorprim=bt709:transfer=bt709:colormatrix=bt709:range=limited",
            "-fps_mode:v", "passthrough", "-enc_time_base:v", "1/1000", "-fs", "1048576",
            "-f", "matroska", path_text(&output)?,
        ].map(str::to_owned);
        run(ffmpeg, &args, 30, 8192).await?;
        let encoded = identity(&output)?;
        check_clock(ffprobe, &output, "hevc").await?;
        let decoded = decode(ffmpeg, &CASES[1], &output, PathKind::Cpu).await?;
        ensure!(
            decoded == expected && identity(source)? == fixture["encoded"]
                && identity(&output)? == encoded,
            "The independently decoded HEVC picture or fixture custody differs"
        );
        hevc_main8_review::cpu_control(fixture, &encoded, &hash_bytes(&expected), &hash_bytes(&decoded))
    }.await;
    if output.try_exists()? {
        fs::remove_file(&output)?;
    }
    fs::remove_dir(&temporary)?;
    verified
}
