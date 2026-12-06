use super::unavailable;
use crate::{Engine, ExecutionEvent, Observer, admission, blocking};
use nw_domain::{
    DomainError, Result,
    avc_export::H264Profile,
    execution::DeadlinePolicy,
    mux::StreamKind,
    records::{Asset, FileIdentity, MediaProbe, Plan},
    time::Rational,
};
use nw_platform::{
    files::{self, SourceStamp},
    process,
};
use serde_json::Value;
use std::path::Path;
use tokio_util::sync::CancellationToken;

pub(super) const SCOPE: &str = "Publish only six 192×128 H.264 High Matroska pictures at 25 fps, with square pixels, limited BT.709 and no audio. Verify the original presentation clock and independently mirrored decoded samples with MSE at most 40 per plane and frame, and sample error at most 54.";
pub(super) const REASON: &str = "Use CPU with balanced CRF 18 and verify the horizontal mirror of the selected original picture before publishing.";
pub(super) const COLOR: &str =
    "setparams=range=limited:color_primaries=bt709:color_trc=bt709:colorspace=bt709";
const WIDTH: usize = 192;
const HEIGHT: usize = 128;
const PTS: [i64; 6] = [0, 40, 80, 120, 160, 200];
const PLANES: [(usize, usize); 3] = [
    (WIDTH, HEIGHT),
    (WIDTH / 2, HEIGHT / 2),
    (WIDTH / 2, HEIGHT / 2),
];
const FRAME_BYTES: usize = WIDTH * HEIGHT * 3 / 2;
const PICTURE_BYTES: usize = FRAME_BYTES * PTS.len();
pub(crate) const MEDIA_BYTES: u64 = 1024 * 1024;

pub(crate) fn deadline(reviewed: DeadlinePolicy) -> DeadlinePolicy {
    DeadlinePolicy::Finite {
        seconds: match reviewed {
            DeadlinePolicy::Finite { seconds } => seconds.min(15),
            DeadlinePolicy::Disabled => 15,
        },
    }
}

pub(super) const OUTPUT_OPTIONS: [&str; 8] = [
    "-profile:v",
    "high",
    "-crf",
    "18",
    "-frames:v",
    "7",
    "-fs",
    "1048576",
];

pub(super) fn source_options(index: u32) -> Vec<String> {
    [
        "-filter_threads",
        "1",
        "-filter_buffered_frames",
        "8",
        "-xerror",
        "-max_pixels",
        "24576",
        "-hwaccel",
        "none",
    ]
    .map(str::to_owned)
    .into_iter()
    .chain([format!("-c:{index}"), "h264".into()])
    .collect()
}

fn signal(detail: &Value) -> bool {
    detail["width"] == WIDTH
        && detail["height"] == HEIGHT
        && detail["pix_fmt"] == "yuv420p"
        && detail["sample_aspect_ratio"] == "1:1"
        && detail["color_range"] == "tv"
        && detail["color_space"] == "bt709"
        && detail["color_transfer"] == "bt709"
        && detail["color_primaries"] == "bt709"
}

fn stream(detail: &Value) -> bool {
    signal(detail)
        && detail["codec_name"] == "h264"
        && H264Profile::from_probe(&detail["profile"]) == Some(H264Profile::High)
        && detail["field_order"] == "progressive"
        && detail["r_frame_rate"] == "25/1"
        && detail["time_base"] == "1/1000"
        && detail["has_b_frames"] == 0
}

fn clip(probe: &MediaProbe) -> bool {
    admission::frozen_demuxer(&probe.format).is_ok_and(|format| format == "matroska")
        && probe.container_duration == Rational::new(6, 25).ok()
}

pub(super) fn admit(source: &Asset, detail: &Value) -> Result<()> {
    let length = source.identity.bytes.parse::<u64>().ok();
    if !length.is_some_and(|length| (1..=MEDIA_BYTES).contains(&length))
        || !clip(&source.probe)
        || !stream(detail)
    {
        return Err(unavailable(
            "Verified CPU mirror needs a registered H.264 High Matroska clip of at most 1 MiB, with 192×128 square pixels, progressive limited BT.709, no B-frames and a 240 ms 25 fps clock",
        ));
    }
    Ok(())
}

pub(crate) fn verify_source_identity(
    stamp: &SourceStamp,
    expected: &FileIdentity,
    cancel: &CancellationToken,
) -> Result<()> {
    if stamp.identity_with_limit(cancel, MEDIA_BYTES)? != *expected {
        return Err(DomainError::new(
            "SOURCE_CHANGED",
            "The held Matroska clip differs from the reviewed CPU mirror source",
        ));
    }
    Ok(())
}

fn failed(message: &str) -> DomainError {
    DomainError::new("VERIFICATION_FAILED", message)
}

struct ClipReader<'a> {
    engine: &'a Engine,
    cancel: &'a CancellationToken,
    observer: &'a Observer,
    probe_deadline: DeadlinePolicy,
    decode_deadline: DeadlinePolicy,
}

impl ClipReader<'_> {
    async fn read_held(
        &self,
        stamp: &SourceStamp,
        arguments: &[String],
        tool: &FileIdentity,
        limit: usize,
        deadline: DeadlinePolicy,
    ) -> Result<Vec<u8>> {
        let mut announced = vec![tool.path.clone()];
        announced.extend_from_slice(arguments);
        (self.observer)(ExecutionEvent::Prepared(announced)).await?;
        let verified_tool = tool.clone();
        let token = self.cancel.clone();
        let file = stamp.try_clone_file()?;
        let admitted = blocking(move || {
            files::revalidate(&verified_tool, &token)?;
            admission::from_file(file, &token)
        })
        .await?;
        if admitted.demuxer != "matroska" || stamp.byte_len()? > MEDIA_BYTES {
            return Err(failed(
                "The verified CPU mirror needs a bounded held Matroska input",
            ));
        }
        let ticket = self.engine.process_budget.acquire(self.cancel).await?;
        let result = ticket.finish(
            process::run_readonly_with_policy(
                Path::new(&tool.path),
                arguments,
                deadline,
                limit,
                admitted.file,
                self.cancel.clone(),
            )
            .await,
        )?;
        stamp.revalidate()?;
        if result.diagnostic_bytes != 0 {
            return Err(failed(
                "Decoder reported diagnostics during verified CPU mirror",
            ));
        }
        Ok(result.stdout)
    }

    async fn clock(&self, stamp: &SourceStamp, index: u32) -> Result<()> {
        let mut args = [
            "-v",
            "error",
            "-max_alloc",
            "67108864",
            "-max_pixels",
            "24576",
            "-threads",
            "1",
            "-select_streams",
        ]
        .map(str::to_owned)
        .to_vec();
        args.push(index.to_string());
        args.extend([
            "-show_frames", "-show_packets", "-show_entries",
            "frame=stream_index,pts,best_effort_timestamp,duration,width,height,pix_fmt,sample_aspect_ratio,color_range,color_space,color_transfer,color_primaries,interlaced_frame,repeat_pict:packet=stream_index,pts,dts,duration",
            "-of", "json=compact=1:string_validation=fail",
        ].map(str::to_owned));
        args.extend(admission::options("matroska"));
        args.extend(["-i".into(), "fd:".into()]);
        let bytes = self
            .read_held(
                stamp,
                &args,
                &self.engine.ffprobe,
                16 * 1024,
                self.probe_deadline,
            )
            .await?;
        let decoded: Value = serde_json::from_slice(&bytes)
            .map_err(|_| failed("The verified CPU mirror clock report is incomplete"))?;
        let events = decoded["packets_and_frames"]
            .as_array()
            .ok_or_else(|| failed("The verified CPU mirror clock report has no events"))?;
        let mut clocks = [0, 0];
        for row in events {
            let slot = match row["type"].as_str() {
                Some("packet") if row["pts"] == row["dts"] => 0,
                Some("frame")
                    if signal(row)
                        && row["pts"] == row["best_effort_timestamp"]
                        && row["interlaced_frame"] == 0
                        && row["repeat_pict"] == 0 =>
                {
                    1
                }
                _ => {
                    return Err(failed(
                        "Clock, frame layout or SDR signaling differed from the verified CPU mirror",
                    ));
                }
            };
            let expected = PTS
                .get(clocks[slot])
                .copied()
                .ok_or_else(|| failed("Verified CPU mirror found extra pictures or packets"))?;
            if row["stream_index"] != index
                || row["duration"] != 40
                || row["pts"].as_i64() != Some(expected)
            {
                return Err(failed(
                    "Verified CPU mirror requires six original pictures at exact 40 ms intervals",
                ));
            }
            clocks[slot] += 1;
        }
        if clocks != [PTS.len(), PTS.len()] {
            return Err(failed(
                "Verified CPU mirror requires all six packets and decoded pictures",
            ));
        }
        Ok(())
    }

    async fn pixels(&self, stamp: &SourceStamp, index: u32) -> Result<Vec<u8>> {
        let mut args = [
            "-hide_banner",
            "-nostdin",
            "-v",
            "error",
            "-xerror",
            "-max_alloc",
            "67108864",
            "-max_pixels",
            "24576",
            "-noautorotate",
            "-threads",
            "1",
        ]
        .map(str::to_owned)
        .to_vec();
        args.extend(admission::options("matroska"));
        args.extend([
            "-i".into(),
            "fd:".into(),
            "-map".into(),
            format!("0:{index}"),
        ]);
        args.extend(
            [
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
            .map(str::to_owned),
        );
        let bytes = self
            .read_held(
                stamp,
                &args,
                &self.engine.ffmpeg,
                PICTURE_BYTES,
                self.decode_deadline,
            )
            .await?;
        if bytes.len() != PICTURE_BYTES {
            return Err(failed(
                "The verified CPU mirror readback did not contain six complete YUV pictures",
            ));
        }
        Ok(bytes)
    }
}

fn mirror_error(source: &[u8], output: &[u8]) -> Result<(u64, u8)> {
    if source.len() != PICTURE_BYTES || output.len() != PICTURE_BYTES {
        return Err(failed("The verified CPU mirror requires all six pictures"));
    }
    let mut largest_mse_milli = 0;
    let mut largest_sample = 0;
    for (original, rendered) in source
        .as_chunks::<FRAME_BYTES>()
        .0
        .iter()
        .zip(output.as_chunks::<FRAME_BYTES>().0)
    {
        let mut start = 0;
        for (width, height) in PLANES {
            let samples = width * height;
            let end = start + samples;
            let a = original[start..end].chunks_exact(width);
            let b = rendered[start..end].chunks_exact(width);
            let mut squared = 0;
            let mut largest = 0;
            for (row, rendered) in a.zip(b) {
                for (left, right) in row.iter().rev().zip(rendered) {
                    let error = left.abs_diff(*right);
                    squared += u64::from(error).pow(2);
                    largest = largest.max(error);
                }
            }
            if squared > 40 * samples as u64 || largest > 54 {
                return Err(failed(
                    "Decoded picture exceeded the verified CPU mirror error limits",
                ));
            }
            largest_mse_milli = largest_mse_milli.max((squared * 1000).div_ceil(samples as u64));
            largest_sample = largest_sample.max(largest);
            start = end;
        }
    }
    Ok((largest_mse_milli, largest_sample))
}

pub(crate) async fn verify(
    engine: &Engine,
    plan: &Plan,
    source: &SourceStamp,
    staged: &SourceStamp,
    observed: &MediaProbe,
    cancel: CancellationToken,
    observer: &Observer,
) -> Result<String> {
    let settings = plan
        .avc_export
        .as_ref()
        .expect("Reviewed verified CPU export");
    if !clip(observed)
        || !matches!(observed.streams.as_slice(), [video] if video.index == 0 && video.kind == StreamKind::Video)
        || !observed.chapters.as_array().is_some_and(Vec::is_empty)
        || !observed.stream_details.get(&0).is_some_and(stream)
    {
        return Err(failed(
            "Output differs from the reviewed video-only Matroska profile",
        ));
    }
    source.require_object(crate::registered_object(&plan.source)?)?;
    let limits = plan.execution_limits.clone().unwrap_or_default();
    let reader = ClipReader {
        engine,
        cancel: &cancel,
        observer,
        probe_deadline: deadline(limits.probe),
        decode_deadline: deadline(limits.operation),
    };
    reader.clock(source, settings.video_stream).await?;
    reader.clock(staged, 0).await?;
    let original = reader.pixels(source, settings.video_stream).await?;
    let output = reader.pixels(staged, 0).await?;
    let (mse, largest) = blocking(move || mirror_error(&original, &output)).await?;
    Ok(format!(
        "Verified six horizontally mirrored SDR pictures at their original presentation times. Worst plane MSE {}.{:03}, maximum sample error {largest}.",
        mse / 1000,
        mse % 1000,
    ))
}
