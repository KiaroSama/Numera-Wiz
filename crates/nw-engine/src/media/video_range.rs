use super::{Listing, identities, listing, signal_statistics::parse_statistics_frame};
use crate::{Engine, admission, blocking};
use nw_domain::{
    DomainError, Result,
    mux::StreamKind,
    projects::hash,
    records::Asset,
    video_signaling::estimate::{
        Coverage, Input, LIMITATION, MAX_NATIVE_PIXELS, MAX_SAMPLES, MAX_SOURCE_BYTES, NativeCodes,
        Report, Sample, Summary, declared_native_range,
    },
};
use nw_platform::{
    files::SourceStamp,
    process::{self, StreamLimits},
};
use std::{
    path::Path,
    sync::{Arc, Mutex},
    time::Duration,
};
use tokio_util::sync::CancellationToken;

const DEADLINE: Duration = Duration::from_secs(20);
const MAX_METADATA: u64 = 4096 * (MAX_SAMPLES as u64 + 1);

fn invalid(message: &str) -> DomainError {
    DomainError::new("INVALID_VIDEO_RANGE_OBSERVATION", message)
}

fn parse_frames(bytes: &[u8], stride: u16, allow_partial: bool) -> Result<Vec<Sample>> {
    let source =
        std::str::from_utf8(bytes).map_err(|_| invalid("Range sample metadata must be UTF-8"))?;
    if source.is_empty() || (allow_partial && "frame:".starts_with(source)) {
        return Ok(Vec::new());
    }
    if !source.starts_with("frame:") {
        return Err(invalid("Range sample metadata has no initial frame record"));
    }
    let starts: Vec<_> = std::iter::once(0)
        .chain(source.match_indices("\nframe:").map(|(index, _)| index + 1))
        .chain(std::iter::once(source.len()))
        .collect();
    let mut samples = Vec::new();
    for (ordinal, interval) in starts.windows(2).enumerate() {
        let (from, to) = (interval[0], interval[1]);
        if ordinal > MAX_SAMPLES {
            return Err(invalid(
                "Range analysis returned more than the bounded number of samples",
            ));
        }
        let decoded_frame_index = u32::try_from(ordinal)
            .map_err(|_| invalid("Sample index overflow"))?
            * u32::from(stride);
        match parse_statistics_frame(&bytes[from..to], ordinal).and_then(NativeCodes::try_from) {
            Ok(codes) => samples.push(Sample {
                decoded_frame_index,
                codes,
            }),
            Err(_) if allow_partial && to == source.len() => break,
            Err(error) => return Err(error),
        }
    }
    Ok(samples)
}

impl Engine {
    pub async fn estimate_source_range(
        &self,
        asset: &Asset,
        source: SourceStamp,
        request: &Input,
        cancel: CancellationToken,
    ) -> Result<Report> {
        request.validate()?;
        if request.asset_id != asset.id {
            return Err(invalid(
                "The captured asset differs from the requested range source",
            ));
        }
        let stream = request.stream_index;
        let native_range = declared_native_range(&asset.probe, stream)?;
        if !asset
            .identity
            .bytes
            .parse::<u64>()
            .is_ok_and(|bytes| (1..=MAX_SOURCE_BYTES).contains(&bytes))
        {
            return Err(DomainError::new(
                "RESOURCE_LIMIT",
                "Range estimation admits source files up to 512 MiB",
            ));
        }
        let stride = request.stride;
        let last = MAX_SAMPLES * usize::from(stride) + 1;
        let graph = format!(
            "trim=end_frame={last},select='not(mod(n,{stride}))',format=pix_fmts=yuv420p|yuvj420p,metadata=mode=delete,signalstats,metadata=mode=print:file=-:direct=1"
        );
        let admission::RegisteredInput {
            input,
            source,
            expected,
            length,
        } = admission::registered_stream(asset, source, stream, StreamKind::Video, cancel.clone())
            .await?;
        identities(self, cancel.clone()).await?;
        let available = listing(self, "-filters", Listing::Filters, cancel.clone()).await?;
        if ["trim", "select", "format", "metadata", "signalstats"]
            .iter()
            .any(|name| !available.contains(*name))
        {
            return Err(DomainError::new(
                "COMPONENT_UNAVAILABLE",
                "The selected FFmpeg lacks native range sampling filters",
            ));
        }
        let mut args = [
            "-hide_banner",
            "-nostdin",
            "-v",
            "error",
            "-xerror",
            "-noauto_conversion_filters",
            "-filter_threads",
            "1",
            "-copyts",
            "-noautorotate",
            "-threads",
            "1",
            "-max_alloc",
            "67108864",
            "-max_pixels",
        ]
        .map(str::to_owned)
        .to_vec();
        args.push(MAX_NATIVE_PIXELS.to_string());
        args.extend(input.options());
        args.extend([
            "-i".into(),
            "fd:".into(),
            "-map".into(),
            format!("0:{stream}"),
            "-vf".into(),
            graph,
        ]);
        args.extend(
            [
                "-fps_mode",
                "passthrough",
                "-pix_fmt",
                "+",
                "-threads",
                "1",
                "-c:v",
                "rawvideo",
                "-f",
                "null",
                "-",
            ]
            .map(str::to_owned),
        );
        let invocation = serde_json::to_vec(&("NumeraWiz.NativeRange8Bit420.v1", &args))
            .map_err(|_| invalid("Range sample invocation identity is unavailable"))?;
        let captured = Arc::new(Mutex::new(Vec::new()));
        let received = Arc::clone(&captured);
        let sink = Box::new(move |chunk: &[u8]| {
            received
                .lock()
                .map_err(|_| invalid("Range metadata collection failed"))?
                .extend_from_slice(chunk);
            Ok(())
        });
        let ticket = self.process_budget.acquire(&cancel).await?;
        let result = process::stream_verified_readonly(
            Path::new(&self.ffmpeg.path),
            &args,
            DEADLINE,
            input.file,
            StreamLimits {
                stdout_bytes: MAX_METADATA,
                stderr_bytes: 4096,
            },
            sink,
            cancel.clone(),
        )
        .await;
        let limited_by_deadline = match ticket.finish(result) {
            Ok(_) => false,
            Err(error) if error.code == "PROCESS_TIMEOUT" => true,
            Err(error) => return Err(error),
        };
        let bytes = std::mem::take(
            &mut *captured
                .lock()
                .map_err(|_| invalid("Range metadata collection failed"))?,
        );
        let mut samples = parse_frames(&bytes, stride, limited_by_deadline)?;
        let coverage = if samples.len() > MAX_SAMPLES {
            samples.truncate(MAX_SAMPLES);
            Coverage::SampleLimitReached
        } else if limited_by_deadline {
            Coverage::DeadlineReached
        } else {
            Coverage::CompleteAtStride
        };
        identities(self, cancel.clone()).await?;
        let source_sha256 = blocking(move || {
            if source.identity_with_limit(&cancel, length)? != expected {
                return Err(DomainError::new(
                    "SOURCE_CHANGED",
                    "Range analysis source changed during decode",
                ));
            }
            source.revalidate()?;
            Ok(expected.sha256)
        })
        .await?;
        let summary = Summary::from_samples(&samples);
        Ok(Report {
            asset_id: asset.id.clone(),
            source_sha256,
            stream_index: stream,
            declared_range: native_range,
            stride,
            native_bit_depth: 8,
            coverage,
            sample_limit: MAX_SAMPLES,
            summary,
            limitation: LIMITATION.into(),
            ffmpeg_sha256: self.ffmpeg.sha256.clone(),
            graph_sha256: hash(&invocation),
            samples,
        })
    }
}
