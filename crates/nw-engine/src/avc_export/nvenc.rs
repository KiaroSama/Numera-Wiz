//! Lower reviewed 8-bit CUDA/NVENC profiles from the same bounded H.264 source.
use super::{Raster, append_output_clock, lower_remux, picture_filter, raster, stream};
use crate::output_profile::OutputProfile;
use nw_domain::{
    DomainError, Result,
    avc_export::{Encode, HevcProfile, NvencProfile, unavailable_gpu_route},
    records::Plan,
    time::Rational,
};
use serde_json::Value;

pub(crate) const MAX_NVENC_DECODE_PIXELS: &str = "2073600";

pub(super) fn review_reason(profile: NvencProfile) -> String {
    let codec = match profile {
        NvencProfile::H264NvencCqp18 => "H.264",
        NvencProfile::HevcMainNvencCqp18 => "HEVC Main 8-bit",
    };
    format!(
        "Decode and transform the SDR picture on CPU, upload NV12 to the selected NVIDIA device, encode {codec} with NVENC CQP 18, and mux on CPU"
    )
}

pub(super) fn verify_output_profile(profile: Option<NvencProfile>, facts: &Value) -> Result<()> {
    if profile == Some(NvencProfile::HevcMainNvencCqp18)
        && HevcProfile::from_probe(&facts["profile"]) != Some(HevcProfile::Main)
    {
        return Err(DomainError::new(
            "VERIFICATION_FAILED",
            "Encoded output does not use the reviewed HEVC Main profile",
        ));
    }
    Ok(())
}

#[derive(Clone, Copy)]
pub(crate) struct NvencFrameLayout(Raster);

impl NvencFrameLayout {
    pub(crate) fn from_reviewed(facts: &Value) -> Result<Self> {
        Ok(Self(raster(facts)?))
    }

    pub(crate) fn matches(&self, frame: &Value) -> bool {
        raster(frame).is_ok_and(|actual| {
            actual.width == self.0.width
                && actual.height == self.0.height
                && actual.sar == self.0.sar
        }) && frame["pix_fmt"] == "yuv420p"
            && frame["interlaced_frame"].as_u64() == Some(0)
            && frame["color_range"] == "tv"
            && ["color_space", "color_primaries", "color_transfer"]
                .into_iter()
                .all(|field| frame[field] == "bt709")
    }
}

pub(super) fn invocation(
    plan: &Plan,
    output_profile: OutputProfile,
    settings: &Encode,
    clock: Rational,
) -> Result<Vec<String>> {
    let (encoder, output_codec_profile) =
        match settings.nvenc_profile().ok_or_else(unavailable_gpu_route)? {
            NvencProfile::H264NvencCqp18 => ("h264_nvenc", "high"),
            NvencProfile::HevcMainNvencCqp18 => ("hevc_nvenc", "main"),
        };
    let original = stream(&plan.source.probe, settings.video_stream)?;
    let (raster, mut filters) = picture_filter(original, settings)?;
    if original["codec_name"] != "h264"
        || !(64..=1920).contains(&raster.width)
        || !(64..=1080).contains(&raster.height)
        || original["color_range"] != "tv"
        || ["color_space", "color_primaries", "color_transfer"]
            .into_iter()
            .any(|field| original[field] != "bt709")
    {
        return Err(DomainError::new(
            "GPU_PROFILE_UNSUPPORTED",
            "The reviewed NVIDIA encoder takes a limited-range BT.709 H.264 source from 64×64 through 1920×1080",
        )
        .field("settings.compute.profile"));
    }
    filters.extend(["format=nv12".into(), "hwupload".into()]);

    let mut args = lower_remux(&plan.source, &plan.resolution, output_profile)?;
    let input = args
        .iter()
        .position(|flag| flag == "-i")
        .expect("Reviewed held source");
    let mut source_args = [
        "-init_hw_device",
        "cuda=qualified:0",
        "-filter_hw_device",
        "qualified",
        "-filter_threads",
        "1",
        "-filter_buffered_frames",
        "8",
        "-xerror",
        "-hwaccel",
        "none",
        "-max_pixels",
        MAX_NVENC_DECODE_PIXELS,
        "-noautorotate",
        "-threads",
        "2",
    ]
    .map(str::to_owned)
    .to_vec();
    source_args.extend([
        format!("-drop_changed:{}", settings.video_stream),
        "1".into(),
        format!("-c:{}", settings.video_stream),
        "h264".into(),
    ]);
    args.splice(input..input, source_args);

    let mut output_args = [
        "-c:v",
        encoder,
        "-pix_fmt",
        "cuda",
        "-profile:v",
        output_codec_profile,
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
        "-rc-lookahead",
        "0",
        "-surfaces",
        "4",
        "-delay",
        "3",
        "-color_range",
        "tv",
        "-colorspace",
        "bt709",
        "-color_trc",
        "bt709",
        "-color_primaries",
        "bt709",
    ]
    .map(str::to_owned)
    .to_vec();
    append_output_clock(&mut output_args, clock);
    output_args.extend(["-filter:v".into(), filters.join(",")]);
    let end = args.len() - 3;
    args.splice(end..end, output_args);
    Ok(args)
}
