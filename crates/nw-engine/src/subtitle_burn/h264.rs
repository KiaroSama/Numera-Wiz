//! Fixed H.264 profiles for the same bounded CPU caption composition.
use super::{FILTER, lower_remux, unavailable};
use crate::{avc_export, output_profile::OutputProfile, preservation::stream_clock};
use nw_domain::{
    avc_export::{Audio, Container, Encode, H264Profile, Preset, VideoCodec},
    records::Plan,
    subtitle_burn::{Burn, Quality},
    time::Rational,
};
use serde_json::Value;

pub(super) const CPU_SCOPE: &str = "Libass renders registered SubRip on CPU before H.264 CRF 18 encoding. The original picture geometry, presentation sequence and limited BT.709 signaling are verified.";
pub(super) const NVIDIA_SCOPE: &str = "Libass renders registered SubRip on CPU. The admitted NVIDIA device encodes uploaded NV12 pictures as H.264 High at CQP 18. The original picture geometry, presentation sequence and limited BT.709 signaling are verified.";

pub(super) fn is_reviewed_output(row: &Value) -> bool {
    H264Profile::from_probe(&row["profile"]) == Some(H264Profile::High)
        && row["has_b_frames"] == 0
        && row["field_order"] == "progressive"
}

pub(super) fn invocation(
    plan: &Plan,
    profile: OutputProfile,
    burn: &Burn,
    original: &Value,
) -> nw_domain::Result<Vec<String>> {
    let even = |field: &str, max| {
        original[field]
            .as_u64()
            .is_some_and(|value| (64..=max).contains(&value) && value.is_multiple_of(2))
    };
    let clock = stream_clock(&plan.source.probe, burn.video_stream)?;
    if !even("width", 1920)
        || !even("height", 1080)
        || original["pix_fmt"] != "yuv420p"
        || original["field_order"] != "progressive"
        || original["sample_aspect_ratio"] != "1:1"
        || original["has_b_frames"] != 0
        || original["color_range"] != "tv"
        || ["color_space", "color_transfer", "color_primaries"]
            .into_iter()
            .any(|field| original[field] != "bt709")
        || clock.numerator() != 1
        || 1000 % clock.denominator() != 0
    {
        return Err(unavailable(
            "Use an even, square-pixel progressive H.264 Matroska picture without B frames, with limited BT.709 and an original millisecond-representable clock",
        ));
    }
    let mut arguments = match burn.quality {
        Quality::H264CpuCrf18 => cpu_invocation(plan, profile, clock, burn.video_stream),
        Quality::H264NvencCqp18 => {
            let settings = Encode {
                video_stream: burn.video_stream,
                codec: VideoCodec::H264,
                container: Container::Matroska,
                crf: None,
                quantizer: None,
                bitrate: None,
                preset: Preset::Balanced,
                audio: Audio::Drop {},
                picture: None,
                compute: burn.compute.clone(),
            };
            avc_export::caption_nvenc_invocation(plan, profile, &settings, clock, FILTER)
        }
        Quality::LosslessFfv1 => Err(unavailable(
            "The original FFV1 caption profile uses its existing renderer",
        )),
    }?;
    let output = arguments.len() - 3;
    arguments.splice(
        output..output,
        ["-noautoscale", "-metadata:s:0", "encoder="].map(str::to_owned),
    );
    Ok(arguments)
}

fn cpu_invocation(
    plan: &Plan,
    profile: OutputProfile,
    clock: Rational,
    stream: u32,
) -> nw_domain::Result<Vec<String>> {
    let mut args = lower_remux(&plan.source, &plan.resolution, profile)?;
    let input = args
        .iter()
        .position(|arg| arg == "-i")
        .expect("Shared held source");
    args.splice(
        input..input,
        [
            "-noautorotate".into(),
            "-threads".into(),
            "2".into(),
            "-xerror".into(),
            format!("-reinit_filter:{stream}"),
            "0".into(),
            format!("-drop_changed:{stream}"),
            "0".into(),
        ],
    );
    let mut video = [
        "-filter_threads",
        "1",
        "-c:v",
        "libx264",
        "-profile:v",
        "high",
        "-preset",
        "medium",
        "-crf",
        "18",
        "-bf",
        "0",
        "-pix_fmt",
        "yuv420p",
        "-color_range",
        "tv",
        "-colorspace",
        "bt709",
        "-color_trc",
        "bt709",
        "-color_primaries",
        "bt709",
        "-vf",
        FILTER,
    ]
    .map(str::to_owned)
    .to_vec();
    avc_export::append_output_clock(&mut video, clock);
    let output = args.len() - 3;
    args.splice(output..output, video);
    Ok(args)
}
