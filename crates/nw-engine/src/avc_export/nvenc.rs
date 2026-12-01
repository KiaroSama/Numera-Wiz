//! Lower the reviewed H.264 CUDA/NVENC profile.
use super::{append_output_clock, lower_remux, picture_filter, stream};
use crate::output_profile::OutputProfile;
use nw_domain::{DomainError, Result, avc_export::Encode, records::Plan, time::Rational};

pub(super) fn invocation(
    plan: &Plan,
    output_profile: OutputProfile,
    settings: &Encode,
    clock: Rational,
) -> Result<Vec<String>> {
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
        "-hwaccel",
        "none",
        "-noautorotate",
        "-threads",
        "2",
    ]
    .map(str::to_owned)
    .to_vec();
    source_args.extend([format!("-c:{}", settings.video_stream), "h264".into()]);
    args.splice(input..input, source_args);

    let mut output_args = [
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
