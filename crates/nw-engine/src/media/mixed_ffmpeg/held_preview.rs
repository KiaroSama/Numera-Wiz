//! Prepare held browser and native playback from the committed graph.
use super::*;

impl Engine {
    async fn verify_held_preview_extents(
        &self,
        mut staged: Vec<StagedMixedInput>,
        audio_extents: Vec<AudioExtent>,
        remaining: impl Fn() -> Result<Duration>,
        cancel: &CancellationToken,
    ) -> Result<Vec<StagedMixedInput>> {
        if audio_extents.is_empty() {
            return Ok(staged);
        }
        // Retain the names even if this caller stops polling while a native
        // extent decoder still owns them.
        for input in &mut staged {
            input.stage.disable_cleanup(true);
        }
        let result = self
            .verify_mixed_extents(&staged, audio_extents, remaining, cancel)
            .await;
        if !result
            .as_ref()
            .is_err_and(nw_domain::execution::process_lifetime_uncertain)
        {
            for input in &mut staged {
                input.stage.disable_cleanup(false);
            }
        }
        result?;
        Ok(staged)
    }

    /// Encode one exact program window using the export composition, followed
    /// by the browser's bounded SDR display and stereo audition filters.
    pub async fn browser_program_segment(
        &self,
        program: (&MixedCapture, ProgramPreviewResolution),
        sources: &[BoundSource],
        assets: &[&Asset],
        staged: Vec<StagedMixedInput>,
        limits: MixedProcessLimits<'_>,
    ) -> Result<BrowserSegment> {
        let (capture, resolution) = program;
        resolution.validate_program_preview(capture.range, capture.settings.frame_rate)?;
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
                        "Browser program preview exceeded its complete deadline",
                    )
                })
        };
        let limit = max_bytes.min(nw_domain::preview::MAX_SOURCE_SEGMENT_BYTES as u64) as usize;
        let maximum = Rational::new(nw_domain::preview::SOURCE_SEGMENT_SECONDS, 1)?;
        if limit == 0
            || capture.range.end.checked_sub(capture.range.start)? > maximum
            || capture.settings.width > 1920
            || capture.settings.height > 1080
        {
            return Err(DomainError::new(
                "RESOURCE_LIMIT",
                "Browser program window exceeds its size or duration budget",
            ));
        }
        let graph = compile_mixed_graph(capture)?;
        self.require_composition_filters(
            picture_effects::required_capture_filters(capture),
            graph.requires_volume(),
            cancel.clone(),
            Some(&remaining),
        )
        .await?;
        validate_staged_inputs(sources, assets, &staged, &cancel).await?;
        let clocks = self
            .measure_picture_clocks(
                (capture, &graph.video),
                sources,
                assets,
                &staged,
                remaining,
                &cancel,
            )
            .await?;
        let MixedFiltergraph {
            script,
            audio_extents,
        } = compose_filtergraph(capture, &graph, sources, assets, &clocks)?;
        let staged = self
            .verify_held_preview_extents(staged, audio_extents, remaining, &cancel)
            .await?;
        let (sidecar, mut args) =
            browser_program_invocation(workspace, &staged, script, None, resolution)?;
        let cpu_fallback_args = args.clone();
        let gpu_selected = self
            .active_gpu_for_playback()
            .and_then(|(backend, policy, _)| {
                let status = self.cached_gpu_status()?;
                let encoders = status
                    .backends
                    .iter()
                    .find(|item| item.backend == backend)?
                    .encoders
                    .as_slice();
                let encoder = crate::gpu_accel::encode::gpu_encoder_for_codec(
                    backend,
                    nw_domain::avc_export::VideoCodec::H264,
                    encoders,
                )?;
                let out_len = args.len().saturating_sub(26);
                if let Some(pos) = args.iter().position(|flag| flag == "-c:v")
                    && pos >= out_len.min(args.len())
                {
                    args.truncate(pos.saturating_sub(4));
                    crate::gpu_accel::encode::append_browser_gpu_output(
                        &mut args,
                        backend,
                        encoder,
                        policy.mode,
                    );
                    return Some(policy.allow_cpu_fallback);
                }
                None
            });
        workspace.revalidate()?;
        identities(self, cancel.clone()).await?;
        let (ticket, left) = self
            .process_budget
            .acquire_with_time(&cancel, remaining)
            .await?;
        let mut result = process::run(
            Path::new(&self.ffmpeg.path),
            &args,
            left,
            limit,
            cancel.clone(),
        )
        .await;
        if result.is_err() && gpu_selected == Some(true) {
            tracing::debug!("GPU program preview failed; falling back to CPU libx264");
            let retry_left = remaining()?;
            result = process::run(
                Path::new(&self.ffmpeg.path),
                &cpu_fallback_args,
                retry_left,
                limit,
                cancel.clone(),
            )
            .await;
        }
        let output = match ticket.finish(result) {
            Ok(output) => output,
            Err(error) => {
                if uncertain(&error) {
                    retain_preview_inputs(sidecar, staged);
                }
                return Err(error);
            }
        };
        validate_staged_inputs(sources, assets, &staged, &cancel).await?;
        workspace.revalidate()?;
        identities(self, cancel.clone()).await?;
        BrowserSegment::verify_program(output.stdout, resolution)
    }

    /// Produce an uninterrupted encoded picture and sound stream on one media clock.
    pub async fn stream_browser_program(
        &self,
        program: (&MixedCapture, ProgramPreviewResolution),
        sources: &[BoundSource],
        assets: &[&Asset],
        staged: Vec<StagedMixedInput>,
        sink: Box<dyn AsyncChunkSink>,
        limits: MixedProcessLimits<'_>,
    ) -> Result<()> {
        let (capture, resolution) = program;
        resolution.validate_program_preview(capture.range, capture.settings.frame_rate)?;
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
                        "Program playback exceeded its complete deadline",
                    )
                })
        };
        let duration = capture.range.end.checked_sub(capture.range.start)?;
        if duration > Rational::new(nw_domain::preview::PROGRAM_PLAYBACK_MAX_SECONDS, 1)?
            || capture.settings.width > 1920
            || capture.settings.height > 1080
        {
            return Err(DomainError::new(
                "RESOURCE_LIMIT",
                "Program playback exceeds its range or raster budget",
            ));
        }
        let graph = compile_mixed_graph(capture)?;
        self.require_composition_filters(
            picture_effects::required_capture_filters(capture),
            graph.requires_volume(),
            cancel.clone(),
            Some(&remaining),
        )
        .await?;
        validate_staged_inputs(sources, assets, &staged, &cancel).await?;
        let clocks = self
            .measure_picture_clocks(
                (capture, &graph.video),
                sources,
                assets,
                &staged,
                remaining,
                &cancel,
            )
            .await?;
        let MixedFiltergraph {
            script,
            audio_extents,
        } = compose_filtergraph(capture, &graph, sources, assets, &clocks)?;
        let staged = self
            .verify_held_preview_extents(staged, audio_extents, remaining, &cancel)
            .await?;
        let samples = nw_domain::preview::program_delivery::program_audio_boundary(capture.range)?;
        let (sidecar, args) = browser_program_invocation(
            workspace,
            &staged,
            script,
            Some(samples.sample_frames),
            resolution,
        )?;
        workspace.revalidate()?;
        identities(self, cancel.clone()).await?;
        let (ticket, left) = self
            .process_budget
            .acquire_with_time(&cancel, remaining)
            .await?;
        let result = process::stream_with_sink(
            Path::new(&self.ffmpeg.path),
            &args,
            left,
            StreamLimits {
                stdout_bytes: max_bytes,
                stderr_bytes: 4096,
            },
            sink,
            cancel.clone(),
        )
        .await;
        if let Err(error) = ticket.finish(result) {
            if uncertain(&error) {
                retain_preview_inputs(sidecar, staged);
            }
            return Err(error);
        }
        validate_staged_inputs(sources, assets, &staged, &cancel).await?;
        workspace.revalidate()?;
        identities(self, cancel).await
    }

    /// Feed native presentation from the same exact sequence composition.
    pub async fn stream_native_program(
        &self,
        capture: &MixedCapture,
        sources: &[BoundSource],
        assets: &[&Asset],
        staged: Vec<StagedMixedInput>,
        output: NativePreviewOutput<'_>,
    ) -> Result<()> {
        let NativePreviewOutput {
            profile,
            sink,
            limits,
        } = output;
        let MixedProcessLimits {
            workspace,
            max_bytes,
            deadline,
            cancel,
        } = limits;
        let picture_bytes = profile.validate()?;
        if profile.range != capture.range
            || profile.frame_rate != capture.settings.frame_rate
            || capture.settings.width > 3840
            || capture.settings.height > 2160
        {
            return Err(invalid(
                "Native preview clock or raster differs from its captured limits",
            ));
        }
        let started = Instant::now();
        let remaining = || {
            deadline
                .checked_sub(started.elapsed())
                .filter(|left| !left.is_zero())
                .ok_or_else(|| {
                    DomainError::new(
                        "PROCESS_TIMEOUT",
                        "Native program preview exceeded its complete deadline",
                    )
                })
        };
        let graph = compile_mixed_graph(capture)?;
        let frames = nw_domain::media_execution::exact(&graph.output_frames)?;
        let duration = capture.range.end.checked_sub(capture.range.start)?;
        let sample_frames = if profile.audio {
            nw_domain::projects::grid_tick(duration, Rational::new(48_000, 1)?)?
        } else {
            0
        };
        let decoded_bytes = frames * picture_bytes as u64 + sample_frames * 8;
        if max_bytes <= decoded_bytes {
            return Err(DomainError::new(
                "RESOURCE_LIMIT",
                "Native preview exceeds its stdout budget",
            ));
        }
        let stdout_bytes = (decoded_bytes + 1024 * 1024).min(max_bytes);
        self.require_composition_filters(
            picture_effects::required_capture_filters(capture),
            graph.requires_volume(),
            cancel.clone(),
            Some(&remaining),
        )
        .await?;
        validate_staged_inputs(sources, assets, &staged, &cancel).await?;
        let clocks = self
            .measure_picture_clocks(
                (capture, &graph.video),
                sources,
                assets,
                &staged,
                remaining,
                &cancel,
            )
            .await?;
        let MixedFiltergraph {
            mut script,
            audio_extents,
        } = compose_filtergraph(capture, &graph, sources, assets, &clocks)?;
        let staged = self
            .verify_held_preview_extents(staged, audio_extents, remaining, &cancel)
            .await?;
        let NativePreviewProfile { width, height, .. } = profile;
        script.push_str(&format!(
            ";\n[outv]scale={width}:{height}:force_original_aspect_ratio=decrease:flags=lanczos,pad={width}:{height}:(ow-iw)/2:(oh-ih)/2:black,setsar=1,format=rgba[viewv]"
        ));
        if !profile.audio {
            script.push_str(";\n[outa]anullsink");
        }
        let (sidecar, mut args) = composition_invocation(workspace, &staged, &script)?;
        args.extend(
            [
                "-map",
                "[viewv]",
                "-c:v",
                "rawvideo",
                "-threads:v",
                "1",
                "-pix_fmt",
                "rgba",
                "-fps_mode:v",
                "passthrough",
                "-enc_time_base:v",
                "filter",
            ]
            .map(str::to_owned),
        );
        if profile.audio {
            args.extend(
                [
                    "-map",
                    "[outa]",
                    "-c:a",
                    "pcm_f32le",
                    "-ar",
                    "48000",
                    "-ac",
                    "2",
                    "-bsf:a",
                    "pcm_rechunk=n=480:p=0",
                ]
                .map(str::to_owned),
            );
        }
        args.extend(
            [
                "-map_metadata",
                "-1",
                "-map_chapters",
                "-1",
                "-avoid_negative_ts",
                "disabled",
                "-f",
                "nut",
                "-write_index",
                "0",
                "-syncpoints",
                "default",
                "pipe:1",
            ]
            .map(str::to_owned),
        );
        workspace.revalidate()?;
        identities(self, cancel.clone()).await?;
        let (ticket, left) = self
            .process_budget
            .acquire_with_time(&cancel, remaining)
            .await?;
        let result = process::stream_with_sink(
            Path::new(&self.ffmpeg.path),
            &args,
            left,
            StreamLimits {
                stdout_bytes,
                stderr_bytes: 4096,
            },
            sink,
            cancel.clone(),
        )
        .await;
        if let Err(error) = ticket.finish(result) {
            if uncertain(&error) {
                retain_preview_inputs(sidecar, staged);
            }
            return Err(error);
        }
        validate_staged_inputs(sources, assets, &staged, &cancel).await?;
        workspace.revalidate()?;
        identities(self, cancel).await
    }
}
