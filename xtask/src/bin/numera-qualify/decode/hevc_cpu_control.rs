//! Candidate CPU proofs for the fixed HEVC horizontal reflections.

use super::{CASES, Case, FRAMES, HEIGHT, PathKind, WIDTH, decode, identity, path_text};
use crate::{
    owner_case_inputs::{CPU_TICKS, hevc_main8_review, hevc_main10_review},
    windows::{hash_bytes, run},
};
use anyhow::{Context, Result, ensure};
use nw_domain::avc_export::HevcProfile;
use serde_json::Value;
use std::{fs, path::Path};

#[derive(Clone, Copy)]
pub(super) enum Control {
    Main8,
    Main10,
}

pub(super) async fn check_clock(
    ffprobe: &Path,
    input: &Path,
    case: &Case,
    expected_profile: HevcProfile,
) -> Result<Value> {
    let decoder = case.cpu_decoder;
    let args = [
        "-v", "error", "-threads", "1", "-c:v", decoder, "-show_streams", "-show_frames", "-show_format",
        "-show_entries",
        "format=format_name:stream=codec_name,codec_type,profile,time_base,field_order,sample_aspect_ratio,width,height,pix_fmt,color_range,color_space,color_transfer,color_primaries:frame=pts,interlaced_frame,width,height,pix_fmt,color_range,color_space,color_transfer,color_primaries",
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
            && picture["pix_fmt"] == case.planar()
            && picture["color_range"] == "tv"
            && ["color_space", "color_transfer", "color_primaries"]
                .into_iter()
                .all(|name| picture[name] == "bt709")
    };
    ensure!(
        probe["format"]["format_name"]
            .as_str()
            .is_some_and(|formats| formats.split(',').any(|name| name == "matroska"))
            && stream["codec_name"] == decoder
            && stream["codec_type"] == "video"
            && stream["time_base"] == "1/1000"
            && stream["sample_aspect_ratio"] == "1:1"
            && stream["field_order"] == "progressive"
            && (decoder != "hevc"
                || HevcProfile::from_probe(&stream["profile"]) == Some(expected_profile))
            && layout_matches(stream)
            && frames.len() == FRAMES
            && frames.iter().zip(CPU_TICKS).all(|(frame, tick)| {
                frame["pts"].as_u64() == Some(tick)
                    && frame["interlaced_frame"] == 0
                    && layout_matches(frame)
            }),
        "The HEVC CPU control changed the admitted picture layout or exact presentation clock"
    );
    Ok(stream.clone())
}

pub(super) fn reflected_planar(reference: &[u8], case: &Case) -> Result<Vec<u8>> {
    let bytes_per_sample = case.depth.div_ceil(8);
    let luma_bytes = WIDTH * HEIGHT * bytes_per_sample;
    let frame_bytes = luma_bytes * 3 / 2;
    ensure!(
        reference.len() == case.byte_count(),
        "The CPU mirror requires all decoded source samples"
    );
    let mut reflected = Vec::with_capacity(reference.len());
    let row_bytes = WIDTH * bytes_per_sample;
    for frame in reference.chunks_exact(frame_bytes) {
        let (luma, chroma) = frame.split_at(luma_bytes);
        for row in luma
            .chunks_exact(row_bytes)
            .chain(chroma.chunks_exact(row_bytes / 2))
        {
            for sample in row.rchunks_exact(bytes_per_sample) {
                reflected.extend_from_slice(sample);
            }
        }
    }
    Ok(reflected)
}

pub(super) async fn prepare(
    control: Control,
    ffmpeg: &Path,
    ffprobe: &Path,
    source: &Path,
    fixture: &Value,
    reference: &[u8],
    temporary_parent: &Path,
) -> Result<Value> {
    let (source_case, output_case, profile, profile_argument, directory) = match control {
        Control::Main8 => (
            &CASES[0],
            &CASES[1],
            HevcProfile::Main,
            "main",
            ".hevc-main8-cpu-control",
        ),
        Control::Main10 => (
            &CASES[2],
            &CASES[2],
            HevcProfile::Main10,
            "main10",
            ".hevc-main10-cpu-control",
        ),
    };
    ensure!(
        identity(source)? == fixture["encoded"]
            && fixture["cpu_reference_sha256"] == hash_bytes(reference),
        "The source differs from the retained HEVC CPU control input"
    );
    check_clock(ffprobe, source, source_case, profile).await?;
    let expected = reflected_planar(reference, source_case)?;
    ensure!(
        expected.as_slice() != reference,
        "The source cannot distinguish the mirror control"
    );
    if matches!(control, Control::Main10) {
        let (samples, _) = reference.as_chunks::<2>();
        ensure!(
            samples.iter().any(|sample| sample[0] & 3 != 0),
            "The HEVC Main10 source cannot distinguish an eight-bit conversion"
        );
    }
    let temporary = temporary_parent.join(directory);
    fs::create_dir(&temporary)?;
    let output = temporary.join("output.mkv");
    let verified = async {
        let args = [
            "-hide_banner", "-nostdin", "-v", "error", "-xerror", "-n", "-filter_threads", "1",
            "-hwaccel", "none", "-threads", "2", "-c:v", source_case.cpu_decoder, "-i", path_text(source)?,
            "-map", "0:v:0", "-an", "-frames:v", "6", "-pix_fmt", output_case.planar(), "-threads:v", "1",
            "-c:v", "libx265", "-profile:v", profile_argument, "-preset", "ultrafast",
            "-vf", "hflip,setsar=1/1:max=65535,setparams=range=limited:color_primaries=bt709:color_trc=bt709:colorspace=bt709",
            "-color_range", "tv", "-colorspace", "bt709", "-color_trc", "bt709", "-color_primaries", "bt709",
            "-x265-params", "lossless=1:pools=none:frame-threads=1:bframes=0:colorprim=bt709:transfer=bt709:colormatrix=bt709:range=limited",
            "-fps_mode:v", "passthrough", "-enc_time_base:v", "1/1000", "-fs", "1048576",
            "-f", "matroska", path_text(&output)?,
        ].map(str::to_owned);
        run(ffmpeg, &args, 30, 8192).await?;
        let encoded = identity(&output)?;
        check_clock(ffprobe, &output, output_case, profile).await?;
        let decoded = decode(ffmpeg, output_case, &output, PathKind::Cpu).await?;
        ensure!(
            decoded == expected && identity(source)? == fixture["encoded"]
                && identity(&output)? == encoded,
            "The independently decoded HEVC picture or fixture custody differs"
        );
        let expected = hash_bytes(&expected);
        let decoded = hash_bytes(&decoded);
        match control {
            Control::Main8 => hevc_main8_review::cpu_control(fixture, &encoded, &expected, &decoded),
            Control::Main10 => hevc_main10_review::cpu_control(fixture, &encoded, &expected, &decoded),
        }
    }.await;
    if output.try_exists()? {
        fs::remove_file(&output)?;
    }
    fs::remove_dir(&temporary)?;
    verified
}
