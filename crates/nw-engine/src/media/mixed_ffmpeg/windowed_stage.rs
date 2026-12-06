//! Restrict a short carrier to one exact reviewed mixed export.
use super::*;

pub(super) struct WindowScope {
    pub(super) plan_id: String,
    pub(super) plan_hash: String,
    pub(super) samples: PictureWindow,
}

fn reviewed_short_window(plan: &MediaPlanV2, asset: &Asset) -> Result<Option<WindowScope>> {
    let payload = &plan.payload;
    let [span] = payload.graph.video.as_slice() else {
        return Ok(None);
    };
    let [stream] = payload.sources.as_slice() else {
        return Ok(None);
    };
    let Some(window) = span.window.as_ref() else {
        return Ok(None);
    };
    let long = Rational::new(12, 1)?;
    let normal_speed = Rational::new(1, 1)?;
    if !payload.graph.audio.is_empty()
        || payload.captions.is_some()
        || span.foreground.is_some()
        || stream.media_kind != projects::TrackKind::Video
        || stream.codec != "h264"
        || stream.asset_id != asset.id
        || stream.stream_start != Rational::ZERO
        || stream.asset_origin != Rational::ZERO
        || !asset
            .probe
            .container_duration
            .is_some_and(|duration| duration > long)
        || window.range.end.checked_sub(window.range.start)? > normal_speed
    {
        return Ok(None);
    }
    plan.validate_hash()?;
    let clip = payload
        .capture
        .tracks
        .iter()
        .flat_map(|track| &track.clips)
        .find(|clip| clip.occurrence_id == window.occurrence_id)
        .ok_or_else(|| invalid("Short mixed window has no reviewed occurrence"))?;
    if clip.rate != normal_speed {
        return Ok(None);
    }
    let samples = compiler_graph::requested_samples(
        stream,
        window.range.start,
        clip.rate,
        payload.capture.settings.frame_rate,
        &span.frame_count,
    )?;
    Ok(Some(WindowScope {
        plan_id: plan.id.clone(),
        plan_hash: plan.hash.clone(),
        samples,
    }))
}

impl Engine {
    /// Check whether the reviewed plan may use a short carrier. The retained
    /// source and its decoded coverage still determine the actual stage.
    pub fn mixed_export_may_stage_window(plan: &MediaPlanV2, asset: &Asset) -> Result<bool> {
        Ok(
            admission::frozen_demuxer(&asset.probe.format).is_ok_and(|format| format == "mov")
                && reviewed_short_window(plan, asset)?.is_some(),
        )
    }

    /// Stage physical input for an exact reviewed mixed export. A supported
    /// short picture carrier is private to that export and its workspace.
    pub async fn stage_mixed_export_original(
        &self,
        asset: &Asset,
        source: SourceStamp,
        plan: &MediaPlanV2,
        limits: MixedProcessLimits<'_>,
    ) -> Result<StagedMixedInput> {
        let max_bytes = limits.max_bytes;
        self.stage_mixed_export_original_with_budget(asset, source, plan, limits, |_| Ok(max_bytes))
            .await
    }

    /// Choose the stage byte limit after observation and before opening an
    /// output. `None` requires the established whole-source limit, including fallback.
    pub async fn stage_mixed_export_original_with_budget(
        &self,
        asset: &Asset,
        source: SourceStamp,
        plan: &MediaPlanV2,
        limits: MixedProcessLimits<'_>,
        admit: impl FnOnce(Option<usize>) -> Result<u64> + Send,
    ) -> Result<StagedMixedInput> {
        let streams = plan
            .payload
            .sources
            .iter()
            .filter(|stream| stream.asset_id == asset.id)
            .cloned()
            .collect::<Vec<_>>();
        let scope = reviewed_short_window(plan, asset)?;
        self.stage_mixed_input(asset, source, &streams, limits, scope, admit)
            .await
    }

    /// Create a private normalized NUT input from the retained original. The
    /// later graph executor accepts these staged objects as its only file inputs.
    pub async fn stage_mixed_original(
        &self,
        asset: &Asset,
        source: SourceStamp,
        streams: &[BoundSource],
        limits: MixedProcessLimits<'_>,
    ) -> Result<StagedMixedInput> {
        let max_bytes = limits.max_bytes;
        self.stage_mixed_input(asset, source, streams, limits, None, |_| Ok(max_bytes))
            .await
    }

    async fn stage_mixed_input(
        &self,
        asset: &Asset,
        source: SourceStamp,
        streams: &[BoundSource],
        limits: MixedProcessLimits<'_>,
        scope: Option<WindowScope>,
        admit: impl FnOnce(Option<usize>) -> Result<u64> + Send,
    ) -> Result<StagedMixedInput> {
        let MixedProcessLimits {
            workspace,
            max_bytes,
            deadline,
            cancel,
        } = limits;
        let started = Instant::now();
        let remaining = || {
            deadline
                .checked_sub(started.elapsed())
                .filter(|left| !left.is_zero())
                .ok_or_else(|| {
                    DomainError::new(
                        "PROCESS_TIMEOUT",
                        "Mixed input staging exceeded its deadline",
                    )
                })
        };
        let first = streams
            .first()
            .ok_or_else(|| invalid("Mixed source has no reviewed streams"))?;
        let source_probe_sha256 = source_probe_sha256(asset)?;
        if streams.iter().any(|stream| {
            stream.asset_id != asset.id
                || stream.content_sha256 != asset.identity.sha256
                || stream.probe_sha256 != source_probe_sha256
        }) || streams
            .windows(2)
            .any(|pair| pair[0].stream_index >= pair[1].stream_index)
            || max_bytes == 0
        {
            return Err(invalid("Staged mixed stream identities or ordering differ"));
        }
        let asset_id = asset.id.clone();
        let stream_indices = streams.iter().map(|stream| stream.stream_index).collect();
        let clock = StageClock::choose(streams.iter())?;
        let kind = match first.media_kind {
            nw_domain::projects::TrackKind::Video => nw_domain::mux::StreamKind::Video,
            nw_domain::projects::TrackKind::Audio => nw_domain::mux::StreamKind::Audio,
        };
        let admission::RegisteredInput {
            mut input,
            source,
            expected: source_identity,
            ..
        } = admission::registered_stream(asset, source, first.stream_index, kind, cancel.clone())
            .await?;
        let observed = if let Some(scope) = scope.as_ref().filter(|_| input.demuxer == "mov") {
            // Leave the ordinary stage time to run if the optional clock scan
            // cannot establish a short window.
            let probe_budget = remaining()?
                .saturating_sub(Duration::from_secs(4))
                .min(Duration::from_secs(3));
            if probe_budget < Duration::from_secs(1) {
                None
            } else {
                match self
                    .observe_stage_video_window(
                        (&source, input.demuxer, first.stream_index, first.time_base),
                        scope.samples,
                        probe_budget,
                        &cancel,
                    )
                    .await
                {
                    Ok(observed) => Some(observed),
                    Err(error)
                        if matches!(
                            error.code.as_str(),
                            "UNSUPPORTED_SOURCE_CLOCK" | "PROCESS_TIMEOUT"
                        ) =>
                    {
                        None
                    }
                    Err(error) => return Err(error),
                }
            }
        } else {
            None
        };
        if scope.is_some() {
            // The observation may have advanced a clone of the same regular file.
            input.file.rewind().map_err(files::io_error)?;
        }
        let window = scope.filter(|_| observed.is_some());
        workspace.revalidate()?;
        let admitted_bytes = admit(observed.as_ref().map(|window| window.frames))?;
        if admitted_bytes == 0
            || admitted_bytes > max_bytes
            || (window.is_none() && admitted_bytes != max_bytes)
        {
            return Err(DomainError::new(
                "RESOURCE_LIMIT",
                "Mixed stage budget does not match its admitted source scope",
            ));
        }
        let stage = tempfile::Builder::new()
            .prefix(".numera-owned-mixed-input-")
            .suffix(".nut")
            .tempfile_in(workspace.path())
            .map_err(files::io_error)?;
        let path = files::path_text(stage.path())?;
        let mut args = [
            "-hide_banner",
            "-nostdin",
            "-v",
            "error",
            "-xerror",
            "-y",
            "-copyts",
            "-max_alloc",
        ]
        .map(String::from)
        .to_vec();
        args.extend([
            nw_domain::media::MIXED_FFV1_ALLOCATION_BYTES.to_string(),
            "-threads".into(),
            "1".into(),
        ]);
        args.extend(input.options());
        if let Some(observed) = &observed {
            args.extend([
                "-err_detect".into(),
                "crccheck+explode".into(),
                "-seek_timestamp".into(),
                "1".into(),
                "-ss".into(),
                observed.seek.clone(),
                "-noaccurate_seek".into(),
            ]);
        }
        args.extend(["-i".into(), "fd:".into()]);
        for stream in streams {
            args.extend(["-map".into(), format!("0:{}", stream.stream_index)]);
        }
        args.extend(
            [
                "-map_metadata",
                "-1",
                "-map_chapters",
                "-1",
                "-c:v",
                "ffv1",
                "-threads:v",
                "1",
                "-fps_mode",
                "passthrough",
                "-enc_time_base:v",
                "demux",
                "-c:a",
                "pcm_s16le",
                "-avoid_negative_ts",
                "disabled",
            ]
            .map(String::from),
        );
        if let Some(observed) = observed {
            let base = first.time_base;
            let trim = format!(
                "settb={}/{},trim=start_pts={}:end_pts={}",
                base.numerator(),
                base.denominator(),
                observed.start_tick,
                observed.end_tick,
            );
            args.extend([
                "-vf".into(),
                trim,
                "-frames:v".into(),
                observed.frames.to_string(),
            ]);
        }
        if let Some(seconds) = clock.offset_seconds() {
            args.extend(["-output_ts_offset".into(), seconds.to_string()]);
        }
        args.extend(["-f", "nut", "-fs"].map(String::from));
        args.extend([admitted_bytes.to_string(), path]);
        identities(self, cancel.clone()).await?;
        let (ticket, deadline) = self
            .process_budget
            .acquire_with_time(&cancel, remaining)
            .await?;
        let result = process::run_readonly(
            Path::new(&self.ffmpeg.path),
            &args,
            deadline,
            4096,
            input.file,
            cancel.clone(),
        )
        .await;
        if let Err(error) = ticket.finish(result) {
            if uncertain(&error) && stage.keep().is_err() {
                tracing::error!(
                    "Could not retain the mixed input stage after uncertain process settlement"
                );
            }
            return Err(error);
        }
        workspace.revalidate()?;
        identities(self, cancel.clone()).await?;
        let staged = blocking(move || {
            source.revalidate()?;
            let file = stage.as_file();
            file.sync_all().map_err(files::io_error)?;
            let output = SourceStamp::capture_open_resolved(
                stage.path(),
                file.try_clone().map_err(files::io_error)?,
            )?;
            if output.byte_len()? == 0 || output.byte_len()? >= admitted_bytes {
                return Err(invalid(
                    "Staged mixed input is empty or reached its reserved limit",
                ));
            }
            let identity = output.identity_with_limit(&cancel, admitted_bytes)?;
            Ok(StagedMixedInput {
                stage,
                original: source,
                source_identity,
                source_probe_sha256,
                identity,
                asset_id,
                stream_indices,
                clock,
                window,
            })
        })
        .await?;
        remaining()?;
        Ok(staged)
    }
}
