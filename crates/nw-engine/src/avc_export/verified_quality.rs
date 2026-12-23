#[cfg(all(windows, target_arch = "x86_64"))]
mod windows_snapshot;
use super::unavailable;
use crate::{
    Engine, ExecutionEvent, Observer, admission, blocking, intake::metadata_probe_arguments,
};
#[cfg(all(windows, target_arch = "x86_64"))]
use nw_domain::avc_export::{ComputePolicy, NvencProfile, VerifiedQualityObjective};
use nw_domain::{
    DomainError, Result,
    avc_export::H264Profile,
    capabilities::{H264_MIRROR_MEDIA_BYTES, H264MirrorMeasurement},
    execution::DeadlinePolicy,
    mux::StreamKind,
    records::{Asset, FileIdentity, MediaProbe, Plan},
    time::Rational,
};
#[cfg(all(windows, target_arch = "x86_64"))]
use nw_platform::files::PinnedMediaSource;
use nw_platform::{
    files::{self, SourceStamp},
    process,
};
use serde_json::Value;
use std::{fs::File, path::Path};
use tokio_util::sync::CancellationToken;
#[cfg(all(windows, target_arch = "x86_64"))]
use {std::sync::Arc, windows_snapshot::Snapshot};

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
pub(crate) const MEDIA_BYTES: u64 = H264_MIRROR_MEDIA_BYTES;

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
            "Verified mirror needs a registered H.264 High Matroska clip of at most 1 MiB, with 192×128 square pixels, progressive limited BT.709, no B-frames and a 240 ms 25 fps clock",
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

#[derive(Clone, Copy)]
enum Readback<'a> {
    Held(&'a SourceStamp),
    #[cfg(all(windows, target_arch = "x86_64"))]
    Snapshot(&'a Arc<Snapshot>),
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
        input: Readback<'_>,
        arguments: &[String],
        tool: &FileIdentity,
        limit: usize,
        deadline: DeadlinePolicy,
    ) -> Result<Vec<u8>> {
        let mut announced = vec![tool.path.clone()];
        announced.extend_from_slice(arguments);
        (self.observer)(ExecutionEvent::Prepared(announced)).await?;
        #[cfg_attr(
            not(all(windows, target_arch = "x86_64")),
            expect(clippy::infallible_destructuring_match)
        )]
        let stamp = match input {
            Readback::Held(stamp) => stamp,
            #[cfg(all(windows, target_arch = "x86_64"))]
            Readback::Snapshot(snapshot) => {
                return snapshot
                    .run(self.engine, tool, arguments, limit, deadline, self.cancel)
                    .await;
            }
        };
        let token = self.cancel.clone();
        let file = stamp.try_clone_file()?;
        let admitted = blocking(move || admission::from_file(file, &token)).await?;
        if admitted.demuxer != "matroska" || stamp.byte_len()? > MEDIA_BYTES {
            return Err(failed(
                "The verified mirror needs a bounded held Matroska input",
            ));
        }
        let ticket = self.engine.process_budget.acquire(self.cancel).await?;
        let result = ticket.finish(
            process::run_verified_readonly_with_policy(
                tool,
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
                "Decoder reported diagnostics during verified mirror",
            ));
        }
        Ok(result.stdout)
    }

    async fn clock(&self, input: Readback<'_>, index: u32) -> Result<()> {
        let args = clock_arguments(index);
        let bytes = self
            .read_held(
                input,
                &args,
                &self.engine.ffprobe,
                16 * 1024,
                self.probe_deadline,
            )
            .await?;
        let decoded: Value = serde_json::from_slice(&bytes)
            .map_err(|_| failed("The verified mirror clock report is incomplete"))?;
        let events = decoded["packets_and_frames"]
            .as_array()
            .ok_or_else(|| failed("The verified mirror clock report has no events"))?;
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
                        "Clock, frame layout or SDR signaling differed from the verified mirror",
                    ));
                }
            };
            let expected = PTS
                .get(clocks[slot])
                .copied()
                .ok_or_else(|| failed("Verified mirror found extra pictures or packets"))?;
            if row["stream_index"] != index
                || row["duration"] != 40
                || row["pts"].as_i64() != Some(expected)
            {
                return Err(failed(
                    "Verified mirror requires six original pictures at exact 40 ms intervals",
                ));
            }
            clocks[slot] += 1;
        }
        if clocks != [PTS.len(), PTS.len()] {
            return Err(failed(
                "Verified mirror requires all six packets and decoded pictures",
            ));
        }
        Ok(())
    }

    async fn pixels(&self, input: Readback<'_>, index: u32) -> Result<Vec<u8>> {
        let args = pixels_arguments(index);
        let bytes = self
            .read_held(
                input,
                &args,
                &self.engine.ffmpeg,
                PICTURE_BYTES,
                self.decode_deadline,
            )
            .await?;
        if bytes.len() != PICTURE_BYTES {
            return Err(failed(
                "The verified mirror readback did not contain six complete YUV pictures",
            ));
        }
        Ok(bytes)
    }
}

fn clock_arguments(index: u32) -> Vec<String> {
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
    args
}

fn pixels_arguments(index: u32) -> Vec<String> {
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
    args
}

/// The four trusted readbacks for this exact typed plan, in durable event order.
pub fn expected_verified_gpu_mirror_stages(plan: &Plan) -> Result<[Vec<String>; 4]> {
    let settings = plan
        .avc_export
        .as_ref()
        .filter(|settings| settings.gpu_verified_quality())
        .ok_or_else(|| failed("Verified NVIDIA mirror stages require the reviewed objective"))?;
    let command = |tool: &FileIdentity, arguments: Vec<String>| {
        std::iter::once(tool.path.clone())
            .chain(arguments)
            .collect()
    };
    Ok([
        command(&plan.ffprobe, clock_arguments(settings.video_stream)),
        command(&plan.ffprobe, clock_arguments(0)),
        command(&plan.ffmpeg, pixels_arguments(settings.video_stream)),
        command(&plan.ffmpeg, pixels_arguments(0)),
    ])
}

fn mirror_error(source: &[u8], output: &[u8]) -> Result<(u64, u8)> {
    if source.len() != PICTURE_BYTES || output.len() != PICTURE_BYTES {
        return Err(failed("The verified mirror requires all six pictures"));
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
                    "Decoded picture exceeded the verified mirror error limits",
                ));
            }
            largest_mse_milli = largest_mse_milli.max((squared * 1000).div_ceil(samples as u64));
            largest_sample = largest_sample.max(largest);
            start = end;
        }
    }
    Ok((largest_mse_milli, largest_sample))
}

pub(crate) struct StagedMirror {
    stamp: SourceStamp,
    #[cfg(all(windows, target_arch = "x86_64"))]
    snapshot: Option<Arc<Snapshot>>,
}

async fn probe_held_mirror(
    engine: &Engine,
    input: admission::Input,
    deadline: DeadlinePolicy,
    cancel: CancellationToken,
) -> Result<MediaProbe> {
    if input.demuxer != "matroska" {
        return Err(failed("The verified mirror requires a held Matroska input"));
    }
    let args = metadata_probe_arguments(input.demuxer);
    let ticket = engine.process_budget.acquire(&cancel).await?;
    let result = ticket.finish(
        process::run_verified_readonly_with_policy(
            &engine.ffprobe,
            &args,
            deadline,
            4 * 1024 * 1024,
            input.file,
            cancel,
        )
        .await,
    )?;
    let value = serde_json::from_slice(&result.stdout)
        .map_err(|_| failed("Verified mirror metadata report is incomplete"))?;
    let mut probe = crate::parse_probe(value)?;
    probe.probe_timeout = Some(deadline);
    Ok(probe)
}

pub(crate) async fn probe_staging(
    engine: &Engine,
    plan: &Plan,
    file: &File,
    path: &Path,
    cancel: &CancellationToken,
) -> Result<(MediaProbe, StagedMirror)> {
    let staged_path = path.to_owned();
    let held = file.try_clone().map_err(files::io_error)?;
    let stamp = blocking(move || SourceStamp::capture_open_resolved(&staged_path, held)).await?;
    if stamp.byte_len()? > MEDIA_BYTES {
        return Err(failed("Verified mirror exceeded the staging byte limit"));
    }
    let deadline = deadline(plan.execution_limits.clone().unwrap_or_default().probe);
    #[cfg(all(windows, target_arch = "x86_64"))]
    if plan
        .avc_export
        .as_ref()
        .is_some_and(nw_domain::avc_export::Encode::gpu_verified_quality)
    {
        let workspace = path
            .parent()
            .ok_or_else(|| failed("Verified mirror staging directory missing"))?
            .to_owned();
        let held = stamp.try_clone_file()?;
        let token = cancel.clone();
        let snapshot =
            Arc::new(blocking(move || Snapshot::capture(held, &workspace, &token)).await?);
        stamp.revalidate()?;
        let probe = snapshot.probe(engine, deadline, cancel).await?;
        return Ok((
            probe,
            StagedMirror {
                stamp,
                snapshot: Some(snapshot),
            },
        ));
    }
    let held = stamp.try_clone_file()?;
    let token = cancel.clone();
    let input = blocking(move || admission::from_file(held, &token)).await?;
    let probe = probe_held_mirror(engine, input, deadline, cancel.clone()).await?;
    Ok((
        probe,
        StagedMirror {
            stamp,
            #[cfg(all(windows, target_arch = "x86_64"))]
            snapshot: None,
        },
    ))
}

pub(crate) async fn verify(
    engine: &Engine,
    plan: &Plan,
    source: &SourceStamp,
    staged: &StagedMirror,
    observed: &MediaProbe,
    cancel: CancellationToken,
    observer: &Observer,
) -> Result<(String, Option<String>)> {
    let readback = Readback::Held(&staged.stamp);
    #[cfg(all(windows, target_arch = "x86_64"))]
    let readback = staged
        .snapshot
        .as_ref()
        .map_or(readback, Readback::Snapshot);
    let measured = measure(engine, plan, source, readback, observed, &cancel, observer).await?;
    #[cfg(all(windows, target_arch = "x86_64"))]
    let snapshot_sha256 = staged
        .snapshot
        .as_ref()
        .map(|snapshot| snapshot.digest().to_owned());
    #[cfg(not(all(windows, target_arch = "x86_64")))]
    let snapshot_sha256 = None;
    let mse = measured.worst_plane_mse_milli;
    Ok((
        format!(
            "Verified six horizontally mirrored SDR pictures at their original presentation times. Worst plane MSE {}.{:03}, maximum sample error {}.",
            mse / 1000,
            mse % 1000,
            measured.maximum_sample_error,
        ),
        snapshot_sha256,
    ))
}

async fn measure(
    engine: &Engine,
    plan: &Plan,
    source: &SourceStamp,
    staged: Readback<'_>,
    observed: &MediaProbe,
    cancel: &CancellationToken,
    observer: &Observer,
) -> Result<H264MirrorMeasurement> {
    let settings = plan
        .avc_export
        .as_ref()
        .ok_or_else(|| failed("The verified mirror needs reviewed export settings"))?;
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
        cancel,
        observer,
        probe_deadline: deadline(limits.probe),
        decode_deadline: deadline(limits.operation),
    };
    reader
        .clock(Readback::Held(source), settings.video_stream)
        .await?;
    reader.clock(staged, 0).await?;
    let original = reader
        .pixels(Readback::Held(source), settings.video_stream)
        .await?;
    let output = reader.pixels(staged, 0).await?;
    let (mse, largest) = blocking(move || mirror_error(&original, &output)).await?;
    Ok(H264MirrorMeasurement {
        worst_plane_mse_milli: mse,
        maximum_sample_error: largest,
    })
}

#[cfg(all(windows, target_arch = "x86_64"))]
impl Engine {
    /// Check the exact mirror objective on the pinned source and publication.
    pub async fn confirm_h264_mirror(
        &self,
        plan: &Plan,
        source: &PinnedMediaSource,
        output: &PinnedMediaSource,
        cancel: CancellationToken,
    ) -> Result<H264MirrorMeasurement> {
        let unsupported =
            || unavailable("The completed job is outside the verified H.264 mirror objective");
        self.validate_plan(plan)?;
        let original = plan.avc_export.as_ref().ok_or_else(unsupported)?;
        if original.nvenc_profile() != Some(NvencProfile::H264NvencCqp18)
            || output.stamp().byte_len()? > MEDIA_BYTES
        {
            return Err(unsupported());
        }
        let mut same_objective = original.clone();
        same_objective.compute = Some(ComputePolicy::CpuVerified {
            objective: VerifiedQualityObjective::H264SdrMirrorV1,
        });
        same_objective.validate().map_err(|_| unsupported())?;

        let source = source.stamp();
        source.require_object(crate::registered_object(&plan.source)?)?;
        let held_source = source.try_clone_file()?;
        let expected = plan.source.identity.clone();
        let token = cancel.clone();
        let input = blocking(move || {
            let stamp = SourceStamp::capture_open_resolved(Path::new(&expected.path), held_source)?;
            verify_source_identity(&stamp, &expected, &token)?;
            admission::from_file(stamp.try_clone_file()?, &token)
        })
        .await?;
        source.revalidate()?;

        let limits = plan.execution_limits.clone().unwrap_or_default();
        let probe_deadline = deadline(limits.probe);
        let mut asset = plan.source.clone();
        asset.probe = probe_held_mirror(self, input, probe_deadline, cancel.clone()).await?;
        admit(&asset, super::stream(&asset.probe, original.video_stream)?)?;

        let output = output.stamp();
        let held = output.try_clone_file()?;
        let token = cancel.clone();
        let input = blocking(move || admission::from_file(held, &token)).await?;
        let observed = probe_held_mirror(self, input, probe_deadline, cancel.clone()).await?;
        let observer: Observer = std::sync::Arc::new(|_| Box::pin(async { Ok(()) }));
        let receipt = measure(
            self,
            plan,
            source,
            Readback::Held(output),
            &observed,
            &cancel,
            &observer,
        )
        .await?;
        source.revalidate()?;
        output.revalidate()?;
        Ok(receipt)
    }
}
