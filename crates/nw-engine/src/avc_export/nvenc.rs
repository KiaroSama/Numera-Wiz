//! Lower fixed reviewed CUDA/NVENC profiles without changing the admitted bit depth.
use super::{Raster, append_output_clock, lower_remux, picture_filter, raster, stream};
use crate::output_profile::OutputProfile;
use nw_domain::{
    DomainError, Result,
    avc_export::{
        Encode, H264Profile, HevcProfile, NativeNvencProfile, NvencProfile, unavailable_gpu_route,
    },
    preview::nvdec::Profile as NvdecProfile,
    records::Plan,
    time::Rational,
};
use serde_json::Value;

pub(crate) const MAX_NVENC_DECODE_PIXELS: u64 = 2_073_600;
const MAX_DECODER_WIDTH_ALIGNMENT: u64 = 64;

pub(super) fn review_reason(profile: NvencProfile) -> String {
    let (codec, surface) = match profile {
        NvencProfile::H264NvencCqp18 => ("H.264", "NV12"),
        NvencProfile::H264NvencCqp18CudaTranspose => {
            return "Decode the 192×128 picture on CPU, upload NV12, rotate clockwise to 128×192 on CUDA, encode H.264 with NVENC CQP 18, and mux on CPU".into();
        }
        NvencProfile::HevcMainNvencCqp18 => ("HEVC Main 8-bit", "NV12"),
        NvencProfile::HevcMain10NvencCqp18 => ("HEVC Main 10", "P010"),
        NvencProfile::Av1MainNvencCqp { qindex } => {
            return format!(
                "Decode and transform the SDR picture on CPU, upload NV12 to the selected NVIDIA device, encode AV1 Main 8-bit with requested qindex {qindex}, and mux on CPU"
            );
        }
        NvencProfile::Av1Main10NvencCqp { qindex } => {
            return format!(
                "Decode and transform the native 10-bit SDR picture on CPU, upload P010 to the selected NVIDIA device, encode AV1 Main 10-bit with requested qindex {qindex}, and mux on CPU"
            );
        }
    };
    format!(
        "Decode and transform the SDR picture on CPU, upload {surface} to the selected NVIDIA device, encode {codec} with NVENC CQP 18, and mux on CPU"
    )
}

pub(super) fn verify_output_profile(profile: Option<NvencProfile>, facts: &Value) -> Result<()> {
    let (matches, name) = match profile {
        Some(NvencProfile::H264NvencCqp18 | NvencProfile::H264NvencCqp18CudaTranspose) => (
            H264Profile::from_probe(&facts["profile"]) == Some(H264Profile::High),
            "H.264 High",
        ),
        Some(NvencProfile::HevcMainNvencCqp18) => (
            HevcProfile::from_probe(&facts["profile"]) == Some(HevcProfile::Main)
                && facts["pix_fmt"] == "yuv420p",
            "HEVC Main",
        ),
        Some(NvencProfile::HevcMain10NvencCqp18) => (
            HevcProfile::from_probe(&facts["profile"]) == Some(HevcProfile::Main10)
                && facts["pix_fmt"] == "yuv420p10le",
            "HEVC Main 10",
        ),
        Some(NvencProfile::Av1MainNvencCqp { .. }) => (
            av1_picture_matches(NvdecProfile::Av1MainMatroska, "yuv420p", facts),
            "AV1 Main 8-bit",
        ),
        Some(NvencProfile::Av1Main10NvencCqp { .. }) => (
            av1_picture_matches(NvdecProfile::Av1Main10Matroska, "yuv420p10le", facts),
            "AV1 Main 10-bit",
        ),
        None => return Ok(()),
    };
    if !matches {
        return Err(DomainError::new(
            "VERIFICATION_FAILED",
            format!("Encoded output does not use the reviewed {name} profile"),
        ));
    }
    Ok(())
}

#[cfg(test)]
pub(crate) fn exercise_h264_nvenc_readback() {
    let profile = Some(NvencProfile::H264NvencCqp18);
    for tag in ["High", "100"] {
        assert!(verify_output_profile(profile, &serde_json::json!({"profile":tag})).is_ok());
    }
    assert!(verify_output_profile(profile, &serde_json::json!({"profile":100})).is_ok());
    for tag in ["Main", "Constrained Baseline", "High 10", "unknown"] {
        let result = verify_output_profile(profile, &serde_json::json!({"profile":tag}));
        assert_eq!(result.unwrap_err().code, "VERIFICATION_FAILED");
    }
    assert!(verify_output_profile(profile, &serde_json::json!({})).is_err());
    assert!(verify_output_profile(None, &serde_json::json!({})).is_ok());

    let profile = Some(NvencProfile::HevcMainNvencCqp18);
    let hevc =
        |profile, pixel_format| serde_json::json!({"profile":profile,"pix_fmt":pixel_format});
    assert!(verify_output_profile(profile, &hevc("Main", "yuv420p")).is_ok());
    for wrong in [hevc("Main 10", "yuv420p"), hevc("Main", "yuv420p10le")] {
        assert_eq!(
            verify_output_profile(profile, &wrong).unwrap_err().code,
            "VERIFICATION_FAILED"
        );
    }
    let profile = Some(NvencProfile::HevcMain10NvencCqp18);
    assert!(verify_output_profile(profile, &hevc("Main 10", "yuv420p10le")).is_ok());
    assert!(verify_output_profile(profile, &hevc("Main 10", "yuv420p")).is_err());
    assert!(verify_output_profile(profile, &hevc("Main", "yuv420p10le")).is_err());

    let facts = |width, height| serde_json::json!({"width": width, "height": height});
    assert!(admit_decode_raster(&facts(1920, 1080)).is_ok());
    assert!(admit_decode_raster(&facts(1918, 1080)).is_ok());
    assert!(admit_decode_raster(&facts(2048, 864)).is_ok());
    for (width, height) in [(2560, 1440), (1080, 1920)] {
        assert_eq!(
            admit_decode_raster(&facts(width, height)).unwrap_err().code,
            "GPU_PROFILE_UNSUPPORTED"
        );
    }
}

fn av1_picture_matches(profile: NvdecProfile, planar: &str, facts: &Value) -> bool {
    profile.accepts_probe_details(facts)
        && facts["field_order"] == "progressive"
        && facts["pix_fmt"] == planar
}

#[derive(Clone, Copy)]
pub(crate) struct NvencFrameLayout {
    raster: Raster,
    pixel_format: &'static str,
}

impl NvencFrameLayout {
    pub(crate) fn from_reviewed(facts: &Value) -> Result<Self> {
        let pixel_format = match facts["pix_fmt"].as_str() {
            Some("yuv420p") => "yuv420p",
            Some("yuv420p10le") => "yuv420p10le",
            _ => {
                return Err(DomainError::new(
                    "VERIFICATION_FAILED",
                    "Missing reviewed NVIDIA planar format",
                ));
            }
        };
        Ok(Self {
            raster: raster(facts)?,
            pixel_format,
        })
    }

    pub(crate) fn matches(&self, frame: &Value) -> bool {
        raster(frame).is_ok_and(|actual| {
            actual.width == self.raster.width
                && actual.height == self.raster.height
                && actual.sar == self.raster.sar
        }) && frame["pix_fmt"] == self.pixel_format
            && frame["interlaced_frame"].as_u64() == Some(0)
            && frame["color_range"] == "tv"
            && ["color_space", "color_primaries", "color_transfer"]
                .into_iter()
                .all(|field| frame[field] == "bt709")
    }

    pub(crate) fn transpose_square_pixels(mut self) -> Self {
        std::mem::swap(&mut self.raster.width, &mut self.raster.height);
        self
    }
}

fn admit_decode_raster(original: &Value) -> Result<()> {
    let raster = raster(original)?;
    // FFmpeg ff_get_buffer checks aligned visible width and visible height.
    // Cropped H.264 can have a taller coded frame without increasing this cap.
    let aligned_width = raster.width.next_multiple_of(MAX_DECODER_WIDTH_ALIGNMENT);
    if aligned_width * raster.height > MAX_NVENC_DECODE_PIXELS {
        return Err(DomainError::new(
            "GPU_PROFILE_UNSUPPORTED",
            "The original picture exceeds the reviewed NVIDIA route's CPU decoder pixel limit",
        )
        .field("settings.compute.profile"));
    }
    Ok(())
}

fn admit_cuda_transpose(
    plan: &Plan,
    original: &Value,
    clock: Rational,
    caption_filter: Option<&str>,
) -> Result<()> {
    if caption_filter.is_some()
        || plan.source.probe.streams.len() != 1
        || crate::admission::frozen_demuxer(&plan.source.probe.format)? != "matroska"
        || H264Profile::from_probe(&original["profile"]) != Some(H264Profile::High)
        || original["width"] != 192
        || original["height"] != 128
        || original["pix_fmt"] != "yuv420p"
        || original["field_order"] != "progressive"
        || original["sample_aspect_ratio"] != "1:1"
        || original["r_frame_rate"] != "24/1"
        || clock != Rational::new(1, 1000)?
    {
        return Err(DomainError::new(
            "GPU_PROFILE_UNSUPPORTED",
            "CUDA transpose requires a single progressive 192×128 H.264 High Matroska picture at 24 fps with square pixels, yuv420p and a 1 ms source clock",
        )
        .field("settings.compute.profile"));
    }
    Ok(())
}

pub(super) fn invocation(
    plan: &Plan,
    output_profile: OutputProfile,
    settings: &Encode,
    clock: Rational,
    caption_filter: Option<&'static str>,
) -> Result<Vec<String>> {
    let profile = settings.nvenc_profile().ok_or_else(unavailable_gpu_route)?;
    let (encoder, output_codec_profile, upload) = match profile {
        NvencProfile::H264NvencCqp18 | NvencProfile::H264NvencCqp18CudaTranspose => {
            ("h264_nvenc", Some("high"), "format=nv12")
        }
        NvencProfile::HevcMainNvencCqp18 => ("hevc_nvenc", Some("main"), "format=nv12"),
        NvencProfile::HevcMain10NvencCqp18 => ("hevc_nvenc", Some("main10"), "format=p010le"),
        NvencProfile::Av1MainNvencCqp { .. } => ("av1_nvenc", None, "format=nv12"),
        NvencProfile::Av1Main10NvencCqp { .. } => ("av1_nvenc", None, "format=p010le"),
    };
    let original = stream(&plan.source.probe, settings.video_stream)?;
    let transpose = profile == NvencProfile::H264NvencCqp18CudaTranspose;
    if transpose {
        admit_cuda_transpose(plan, original, clock, caption_filter)?;
    }
    admit_decode_raster(original)?;
    let (raster, mut filters) = picture_filter(original, settings)?;
    let hevc_main8 = profile == NvencProfile::HevcMainNvencCqp18;
    let hevc_main10 = profile == NvencProfile::HevcMain10NvencCqp18;
    let av1 = match profile {
        NvencProfile::Av1MainNvencCqp { qindex } => Some((NvdecProfile::Av1MainMatroska, qindex)),
        NvencProfile::Av1Main10NvencCqp { qindex } => {
            Some((NvdecProfile::Av1Main10Matroska, qindex))
        }
        _ => None,
    };
    if original["codec_name"] != profile.source_codec()
        || !(64..=1920).contains(&raster.width)
        || !(64..=1080).contains(&raster.height)
        || original["color_range"] != "tv"
        || ["color_space", "color_primaries", "color_transfer"]
            .into_iter()
            .any(|field| original[field] != "bt709")
        || hevc_main8
            && (caption_filter.is_some()
                || original["field_order"] != "progressive"
                || original["sample_aspect_ratio"] != "1:1")
        || hevc_main10
            && (HevcProfile::from_probe(&original["profile"]) != Some(HevcProfile::Main10)
                || original["field_order"] != "progressive"
                || original["sample_aspect_ratio"] != "1:1"
                || original["pix_fmt"] != profile.source_pixel_format())
        || av1.is_some_and(|(expected, _)| {
            !av1_picture_matches(expected, profile.source_pixel_format(), original)
                || original["sample_aspect_ratio"] != "1:1"
        })
        || (hevc_main10 || av1.is_some())
            && crate::admission::frozen_demuxer(&plan.source.probe.format)? != "matroska"
    {
        return Err(DomainError::new(
            "GPU_PROFILE_UNSUPPORTED",
            match profile {
                NvencProfile::Av1Main10NvencCqp { .. } =>
                    "The reviewed AV1 NVIDIA encoder takes progressive, square-pixel AV1 Main 10-bit Matroska, limited-range BT.709, and a raster from 64×64 through 1920×1080",
                NvencProfile::Av1MainNvencCqp { .. } =>
                    "The reviewed AV1 NVIDIA encoder takes progressive, square-pixel AV1 Main 8-bit Matroska, limited-range BT.709, and a raster from 64×64 through 1920×1080",
                NvencProfile::HevcMainNvencCqp18 =>
                    "The reviewed HEVC Main NVIDIA encoder takes progressive, square-pixel, limited-range BT.709 H.264 from 64×64 through 1920×1080",
                NvencProfile::HevcMain10NvencCqp18 =>
                    "The reviewed Main 10 NVIDIA encoder takes progressive, square-pixel, native 10-bit HEVC Main 10 Matroska, limited-range BT.709, and a raster from 64×64 through 1920×1080",
                _ => "The reviewed NVIDIA encoder takes a limited-range BT.709 H.264 source from 64×64 through 1920×1080",
            },
        )
        .field("settings.compute.profile"));
    }
    filters.extend([upload.into(), "hwupload".into()]);

    let mut args = lower_remux(&plan.source, &plan.resolution, output_profile)?;
    if transpose {
        let level = args
            .windows(2)
            .position(|pair| pair == ["-v", "error"])
            .ok_or_else(unavailable_gpu_route)?;
        args[level + 1] = "repeat+level+info".into();
    }
    let input = args
        .iter()
        .position(|flag| flag == "-i")
        .expect("Reviewed held source");
    let max_decode_pixels = if transpose || settings.gpu_verified_quality() {
        192 * 128
    } else {
        MAX_NVENC_DECODE_PIXELS
    };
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
        &max_decode_pixels.to_string(),
        "-noautorotate",
        "-threads",
        "2",
    ]
    .map(str::to_owned)
    .to_vec();
    if transpose || caption_filter.is_some() {
        source_args.extend([
            format!("-reinit_filter:{}", settings.video_stream),
            if transpose { "1" } else { "0" }.into(),
        ]);
    }
    source_args.extend([
        format!("-drop_changed:{}", settings.video_stream),
        if transpose || caption_filter.is_some() {
            "0"
        } else {
            "1"
        }
        .into(),
        format!("-c:{}", settings.video_stream),
        if av1.is_some() {
            "libdav1d"
        } else {
            profile.source_codec()
        }
        .into(),
    ]);
    args.splice(input..input, source_args);

    let mut output_args = ["-c:v", encoder, "-pix_fmt", "cuda"]
        .map(str::to_owned)
        .to_vec();
    if let Some(output_codec_profile) = output_codec_profile {
        output_args.extend(["-profile:v", output_codec_profile].map(str::to_owned));
    }
    output_args.extend(["-preset", "p4", "-tune", "hq", "-rc", "constqp"].map(str::to_owned));
    if let Some((_, qindex)) = av1 {
        let qindex = qindex.to_string();
        output_args.extend(
            [
                "-b:v",
                "0",
                "-highbitdepth",
                "0",
                "-init_qpI",
                &qindex,
                "-init_qpP",
                &qindex,
                "-init_qpB",
                &qindex,
            ]
            .map(str::to_owned),
        );
    } else {
        output_args.extend(["-qp", "18"].map(str::to_owned));
    }
    output_args.extend(
        [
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
        .map(str::to_owned),
    );
    if settings.gpu_verified_quality() {
        output_args.extend(["-frames:v", "7", "-fs", "1048576"].map(str::to_owned));
    }
    append_output_clock(&mut output_args, clock);
    output_args.extend([
        "-filter:v".into(),
        if transpose {
            NativeNvencProfile::CUDA_TRANSPOSE_FILTER.into()
        } else {
            caption_filter.map_or_else(|| filters.join(","), str::to_owned)
        },
    ]);
    let end = args.len() - 3;
    args.splice(end..end, output_args);
    Ok(args)
}
