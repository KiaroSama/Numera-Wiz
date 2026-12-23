use super::{
    super::{failed, inspection::inspect_signal},
    output_index,
};
use crate::{Engine, Result, admission, blocking};
use nw_domain::{
    DomainError,
    execution::DeadlinePolicy,
    records::{MediaProbe, Plan},
    time::Rational,
    video_signaling::sar::{declared_ratio, parse_ratio},
};
use nw_platform::{
    files::{SourceStamp, io_error},
    process,
};
use serde::Deserialize;
use serde_json::Value;
use std::{collections::BTreeMap, fs::File, path::Path};
use tokio_util::sync::CancellationToken;

const CODED_FIELDS: &str = "stream=codec_name,sample_aspect_ratio,width,height,pix_fmt,color_range,color_space,color_transfer,color_primaries,chroma_location,field_order,profile,level,r_frame_rate";

#[derive(Deserialize)]
struct Streams<T> {
    streams: [T; 1],
}

#[derive(Deserialize)]
struct CodedSignal {
    codec_name: String,
    sample_aspect_ratio: String,
    #[serde(flatten)]
    other: BTreeMap<String, Value>,
}

fn coded_signal(bytes: &[u8]) -> Result<(Rational, BTreeMap<String, Value>)> {
    let Streams { streams: [record] } = serde_json::from_slice::<Streams<CodedSignal>>(bytes)
        .map_err(|_| failed("Cannot verify the selected AVC bitstream sample aspect ratio"))?;
    if record.codec_name != "h264" {
        return Err(failed(
            "Expected a single raw AVC stream for sample aspect ratio inspection",
        ));
    }
    let ratio = parse_ratio(&record.sample_aspect_ratio)
        .map_err(|_| failed("The selected AVC bitstream has no verifiable sample aspect ratio"))?;
    Ok((ratio, record.other))
}

async fn matroska_input(file: File, cancel: &CancellationToken) -> Result<admission::Input> {
    let token = cancel.clone();
    let input = blocking(move || admission::from_file(file, &token)).await?;
    if input.demuxer != "matroska" {
        return Err(failed(
            "Expected a held Matroska input for sample aspect ratio verification",
        ));
    }
    Ok(input)
}

async fn container_ratio(
    engine: &Engine,
    file: File,
    index: u32,
    deadline: DeadlinePolicy,
    cancel: &CancellationToken,
) -> Result<Rational> {
    let input = matroska_input(file, cancel).await?;
    // Opening the container without stream analysis reads its ratio without SPS fallback.
    let mut args = [
        "-v",
        "error",
        "-max_alloc",
        "67108864",
        "-nofind_stream_info",
    ]
    .map(str::to_owned)
    .to_vec();
    args.extend(input.options());
    args.extend([
        "-i".into(),
        "fd:".into(),
        "-select_streams".into(),
        index.to_string(),
    ]);
    args.extend(
        [
            "-show_entries",
            "stream=index,codec_name,sample_aspect_ratio",
            "-of",
            "json",
        ]
        .map(str::to_owned),
    );
    let ticket = engine.process_budget.acquire(cancel).await?;
    let result = ticket.finish(
        process::run_readonly_with_policy(
            Path::new(&engine.ffprobe.path),
            &args,
            deadline,
            4096,
            input.file,
            cancel.clone(),
        )
        .await,
    )?;
    #[derive(Deserialize)]
    struct ContainerSignal {
        index: u32,
        codec_name: String,
        sample_aspect_ratio: String,
    }
    let Streams { streams: [stream] } =
        serde_json::from_slice::<Streams<ContainerSignal>>(&result.stdout).map_err(|_| {
            failed("Cannot read the selected ratio directly from the Matroska track header")
        })?;
    if stream.index != index || stream.codec_name != "h264" {
        return Err(failed(
            "The Matroska header returned an unexpected sample aspect ratio track",
        ));
    }
    parse_ratio(&stream.sample_aspect_ratio)
        .map_err(|_| failed("The Matroska track header has no verifiable sample aspect ratio"))
}

async fn refuse_in_band_sps(
    engine: &Engine,
    file: File,
    index: u32,
    deadline: DeadlinePolicy,
    cancel: &CancellationToken,
) -> Result<()> {
    let input = matroska_input(file, cancel).await?;
    let mut args = [
        "-v",
        "error",
        "-xerror",
        "-nostdin",
        "-max_alloc",
        "67108864",
    ]
    .map(str::to_owned)
    .to_vec();
    args.extend(input.options());
    args.extend([
        "-i".into(),
        "fd:".into(),
        "-map".into(),
        format!("0:{index}"),
    ]);
    // Filter the original AVCC packets before the raw muxer can insert configuration NAL units.
    args.extend(
        [
            "-c",
            "copy",
            "-map_chapters",
            "-1",
            "-bsf:v",
            "filter_units=pass_types=7|13|15",
            "-f",
            "h264",
            "pipe:1",
        ]
        .map(str::to_owned),
    );
    let ticket = engine.process_budget.acquire(cancel).await?;
    let result = ticket.finish(
        process::run_readonly_with_policy(
            Path::new(&engine.ffmpeg.path),
            &args,
            deadline,
            64 * 1024,
            input.file,
            cancel.clone(),
        )
        .await,
    )?;
    if !result.stdout.is_empty() {
        return Err(DomainError::new(
            "VIDEO_SIGNALING_UNSUPPORTED",
            "Sample aspect ratio editing requires AVC sequence parameters only in the decoder configuration",
        ));
    }
    Ok(())
}

pub(crate) async fn verify(
    engine: &Engine,
    plan: &Plan,
    source: &SourceStamp,
    output: &File,
    observed: &MediaProbe,
    cancel: CancellationToken,
) -> Result<&'static str> {
    let (index, ratio) = plan
        .video_sample_aspect_ratio
        .ok_or_else(|| failed("Missing reviewed sample aspect ratio"))?
        .target();
    let output_index = observed
        .streams
        .get(output_index(plan, index)?)
        .map(|stream| stream.index)
        .ok_or_else(|| failed("Missing output sample aspect ratio stream"))?;
    let previous = declared_ratio(&plan.source.probe, index)?;
    let deadline = plan.execution_limits.clone().unwrap_or_default().operation;
    refuse_in_band_sps(engine, source.try_clone_file()?, index, deadline, &cancel).await?;
    if declared_ratio(observed, output_index)? != ratio
        || container_ratio(engine, source.try_clone_file()?, index, deadline, &cancel).await?
            != previous
        || container_ratio(
            engine,
            output.try_clone().map_err(io_error)?,
            output_index,
            deadline,
            &cancel,
        )
        .await?
            != ratio
    {
        return Err(failed(
            "The original or written Matroska ratio differs from the reviewed sample aspect ratio",
        ));
    }
    let ((original_ratio, original_other), original_digest) = inspect_signal(
        engine,
        source.try_clone_file()?,
        index,
        deadline,
        &cancel,
        CODED_FIELDS,
        coded_signal,
    )
    .await?;
    let ((staged_ratio, staged_other), staged_digest) = inspect_signal(
        engine,
        output.try_clone().map_err(io_error)?,
        output_index,
        deadline,
        &cancel,
        CODED_FIELDS,
        coded_signal,
    )
    .await?;
    if original_ratio != previous
        || staged_ratio != ratio
        || original_other != staged_other
        || original_digest != staged_digest
    {
        return Err(failed(
            "The coded ratios, unrelated AVC parameters or native decoded sample hashes did not verify",
        ));
    }
    Ok(
        "Verified independent Matroska and coded AVC sample aspect ratios, unchanged unrelated coded fields, and identical ordered native decoded samples.",
    )
}
