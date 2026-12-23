//! Read bounded FFmpeg scdet observations from an admitted registered source.
use super::identities;
use crate::{Engine, admission, blocking};
use nw_domain::{
    DomainError, Result,
    mux::StreamKind,
    records::Asset,
    scene_analysis::{Candidate, Input, MAX_CANDIDATES, MAX_SCAN_FRAMES, Report},
    time::Rational,
};
use nw_platform::{files::SourceStamp, process};
use std::{path::Path, time::Duration};
use tokio_util::sync::CancellationToken;

fn invalid() -> DomainError {
    DomainError::new(
        "MEASUREMENT_UNAVAILABLE",
        "FFmpeg returned malformed scene metadata",
    )
}

fn score(text: &str) -> Option<u32> {
    let (whole, fraction) = text.split_once('.')?;
    if !(1..=3).contains(&whole.len())
        || fraction.len() != 3
        || !whole
            .bytes()
            .chain(fraction.bytes())
            .all(|byte| byte.is_ascii_digit())
    {
        return None;
    }
    let value = whole.parse::<u32>().ok()? * 1000 + fraction.parse::<u32>().ok()?;
    (value <= 100_000).then_some(value)
}

fn observations(
    bytes: &[u8],
    clock: Rational,
    start: i64,
    end: i64,
) -> Result<(usize, Vec<Candidate>)> {
    let body = std::str::from_utf8(bytes).map_err(|_| invalid())?;
    let mut lines = body.lines().peekable();
    let mut scanned = 0;
    let mut last = None;
    let mut candidates = Vec::new();
    while let Some(header) = lines.next() {
        if scanned >= MAX_SCAN_FRAMES {
            return Err(DomainError::new(
                "RESOURCE_LIMIT",
                "Scene analysis exceeded 8192 decoded frames",
            ));
        }
        let mut fields = header.split_ascii_whitespace();
        let ordinal: usize = fields
            .next()
            .and_then(|field| field.strip_prefix("frame:"))
            .and_then(|text| text.parse().ok())
            .ok_or_else(invalid)?;
        let tick: i64 = fields
            .next()
            .and_then(|field| field.strip_prefix("pts:"))
            .and_then(|text| text.parse().ok())
            .ok_or_else(invalid)?;
        if ordinal != scanned
            || !(start..end).contains(&tick)
            || last.is_some_and(|previous| tick <= previous)
            || !fields
                .next()
                .is_some_and(|field| field.starts_with("pts_time:"))
            || fields.next().is_some()
        {
            return Err(invalid());
        }
        if lines
            .next()
            .and_then(|row| row.strip_prefix("lavfi.scd.mafd="))
            .and_then(score)
            .is_none()
        {
            return Err(invalid());
        }
        let score_milli_percent = lines
            .next()
            .and_then(|row| row.strip_prefix("lavfi.scd.score="))
            .and_then(score)
            .ok_or_else(invalid)?;
        if lines
            .next_if(|row| row.starts_with("lavfi.scd.time="))
            .is_some()
        {
            if candidates.len() >= MAX_CANDIDATES {
                return Err(DomainError::new(
                    "RESOURCE_LIMIT",
                    "Scene analysis returned more than 64 candidates",
                ));
            }
            // scdet marks candidates before rounding. Use the integer frame PTS for identity.
            candidates.push(Candidate {
                timestamp: clock.checked_mul(Rational::new(tick, 1)?)?,
                source_tick: tick.to_string(),
                score_milli_percent,
            });
        }
        scanned += 1;
        last = Some(tick);
    }
    if scanned == 0 {
        return Err(DomainError::new(
            "FRAME_UNAVAILABLE",
            "No decoded frame falls in the requested scene range",
        ));
    }
    Ok((scanned, candidates))
}

impl Engine {
    pub async fn discover_source_scenes(
        &self,
        asset: &Asset,
        source: SourceStamp,
        selection: Input,
        cancel: CancellationToken,
    ) -> Result<Report> {
        if asset.id != selection.asset_id {
            return Err(DomainError::new(
                "INPUT_DENIED",
                "Scene selection does not identify this registered source",
            ));
        }
        let invalid_clock = || {
            DomainError::new(
                "INVALID_PROBE",
                "Registered scene stream has no exact time base",
            )
        };
        let (num, den) = asset
            .probe
            .stream_details
            .get(&selection.stream_index)
            .and_then(|stream| stream["time_base"].as_str())
            .and_then(|clock| clock.split_once('/'))
            .ok_or_else(invalid_clock)?;
        let clock = Rational::new(
            num.parse().map_err(|_| invalid_clock())?,
            den.parse().map_err(|_| invalid_clock())?,
        )?;
        let (start, end) = selection.ticks(clock)?;
        let stream_index = selection.stream_index;
        let available =
            super::listing(self, "-filters", super::Listing::Filters, cancel.clone()).await?;
        if ["settb", "trim", "metadata", "scdet"]
            .iter()
            .any(|filter| !available.contains(*filter))
        {
            return Err(DomainError::new(
                "COMPONENT_UNAVAILABLE",
                "Identified FFmpeg lacks the scene analysis filters",
            ));
        }
        let encoders =
            super::listing(self, "-encoders", super::Listing::Codecs, cancel.clone()).await?;
        if !encoders.contains("rawvideo") {
            return Err(DomainError::new(
                "COMPONENT_UNAVAILABLE",
                "Identified FFmpeg lacks the raw video sink for scene analysis",
            ));
        }
        let admission::RegisteredInput {
            input,
            source,
            expected,
            length,
        } = admission::registered_stream(
            asset,
            source,
            stream_index,
            StreamKind::Video,
            cancel.clone(),
        )
        .await?;
        let threshold = selection.threshold_milli_percent;
        let graph = format!(
            "settb=expr={}/{},trim=start_pts={start}:end_pts={end},metadata=mode=delete,scdet=threshold={}.{:03},metadata=mode=print:file=-:direct=1",
            clock.numerator(),
            clock.denominator(),
            threshold / 1000,
            threshold % 1000
        );
        let mut args = [
            "-hide_banner",
            "-nostdin",
            "-nostats",
            "-v",
            "error",
            "-xerror",
            "-max_alloc",
            "67108864",
            "-threads",
            "1",
            "-filter_threads",
            "1",
            "-copyts",
        ]
        .map(str::to_owned)
        .to_vec();
        args.extend(input.options());
        args.extend([
            "-i".into(),
            "fd:".into(),
            "-map".into(),
            format!("0:{stream_index}"),
            "-vf".into(),
            graph,
            "-frames:v".into(),
            (MAX_SCAN_FRAMES + 1).to_string(),
        ]);
        args.extend(
            [
                "-fps_mode",
                "passthrough",
                "-map_metadata",
                "-1",
                "-c:v",
                "rawvideo",
                "-threads:v",
                "1",
                "-f",
                "null",
                "-",
            ]
            .map(str::to_owned),
        );
        let ticket = self.process_budget.acquire(&cancel).await?;
        if let Err(error) = identities(self, cancel.clone())
            .await
            .and_then(|_| source.revalidate())
        {
            return ticket.finish(Err(error));
        }
        let gpu_candidate = self
            .active_gpu_for_decode()
            .and_then(|(backend, policy, _)| {
                let codec = asset
                    .probe
                    .streams
                    .iter()
                    .find(|s| s.index == stream_index)
                    .map(|s| s.codec.as_str())
                    .unwrap_or_default();
                let mut candidate = args.clone();
                if crate::gpu_accel::decode::splice_hwaccel_before_input(
                    &mut candidate,
                    backend,
                    codec,
                    &policy,
                    false,
                ) {
                    Some((candidate, policy.allow_cpu_fallback))
                } else {
                    None
                }
            });
        tracing::info!(command = nw_domain::scene_analysis::COMMAND, argv = ?args, "stage.prepared");
        let output = if let Some((candidate, allow_fallback)) = gpu_candidate {
            let retry_file = allow_fallback
                .then(|| input.file.try_clone().ok())
                .flatten();
            let gpu_res = process::run_readonly(
                Path::new(&self.ffmpeg.path),
                &candidate,
                Duration::from_secs(45),
                2 * 1024 * 1024,
                input.file,
                cancel.clone(),
            )
            .await;
            match (gpu_res, retry_file) {
                (Ok(out), _) => Ok(out),
                (Err(_), Some(mut cpu_file)) => {
                    use std::io::Seek;
                    let _ = cpu_file.rewind();
                    tracing::debug!("GPU scene analysis decode failed; falling back to CPU");
                    process::run_readonly(
                        Path::new(&self.ffmpeg.path),
                        &args,
                        Duration::from_secs(45),
                        2 * 1024 * 1024,
                        cpu_file,
                        cancel.clone(),
                    )
                    .await
                }
                (Err(err), None) => Err(err),
            }
        } else {
            process::run_readonly(
                Path::new(&self.ffmpeg.path),
                &args,
                Duration::from_secs(45),
                2 * 1024 * 1024,
                input.file,
                cancel.clone(),
            )
            .await
        };
        let output = ticket.finish(output)?;
        if output.diagnostic_bytes != 0 {
            return Err(DomainError::new(
                "MEASUREMENT_UNAVAILABLE",
                "FFmpeg reported an error during scene analysis",
            ));
        }
        let (scanned_frames, candidates) = observations(&output.stdout, clock, start, end)?;
        identities(self, cancel.clone()).await?;
        let source_sha256 = blocking(move || {
            if source.identity_with_limit(&cancel, length)? != expected {
                return Err(DomainError::new(
                    "SOURCE_CHANGED",
                    "Registered source changed during scene analysis",
                ));
            }
            Ok(expected.sha256)
        })
        .await?;
        Ok(Report {
            selection,
            source_sha256,
            ffmpeg_sha256: self.ffmpeg.sha256.clone(),
            time_base: clock,
            scanned_frames,
            candidates,
            ffmpeg_arguments: args,
        })
    }
}
