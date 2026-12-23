//! Verify, retain and publish a reviewed mixed media artifact.
use super::*;

mod pcm_clock;

fn verification_timeout() -> DomainError {
    DomainError::new(
        "PROCESS_TIMEOUT",
        "Mixed output verification exceeded its complete deadline",
    )
}

fn verification_time_left(deadline: Instant) -> Result<Duration> {
    deadline
        .checked_duration_since(Instant::now())
        .filter(|left| !left.is_zero())
        .ok_or_else(verification_timeout)
}

impl Engine {
    /// Compose verified normalized inputs into one owned candidate. The caller
    /// commits its independent signal proof before attempting publication.
    pub async fn verify_mixed_candidate(
        &self,
        plan: &MediaPlanV2,
        assets: &[&Asset],
        staged: &[StagedMixedInput],
        limits: MixedProcessLimits<'_>,
    ) -> Result<VerifiedMixedCandidate> {
        let caller = limits.cancel.clone();
        if caller.is_cancelled() {
            return Err(DomainError::new(
                "CANCELLED",
                "Mixed output verification was cancelled",
            ));
        }
        let deadline = Instant::now()
            .checked_add(limits.deadline)
            .ok_or_else(verification_timeout)?;
        let phase = caller.child_token();
        let work = self.verify_mixed_stages(
            plan,
            assets,
            staged,
            MixedProcessLimits {
                cancel: phase.clone(),
                ..limits
            },
            deadline,
        );
        tokio::pin!(work);
        tokio::select! {
            biased;
            _ = tokio::time::sleep_until(tokio::time::Instant::from_std(deadline)) => {
                phase.cancel();
                // Drive the same owner future until its active process and readers settle.
                match work.await {
                    Err(error) if nw_domain::execution::process_lifetime_uncertain(&error) => Err(error),
                    Err(error) if error.code == "CANCELLED" && caller.is_cancelled() => Err(error),
                    _ => Err(verification_timeout()),
                }
            }
            result = &mut work => result.and_then(|candidate| {
                verification_time_left(deadline)?;
                Ok(candidate)
            }),
        }
    }

    async fn verify_mixed_stages(
        &self,
        plan: &MediaPlanV2,
        assets: &[&Asset],
        staged: &[StagedMixedInput],
        limits: MixedProcessLimits<'_>,
        deadline: Instant,
    ) -> Result<VerifiedMixedCandidate> {
        let MixedProcessLimits {
            workspace,
            max_bytes,
            cancel,
            ..
        } = limits;
        let remaining = || verification_time_left(deadline);
        remaining()?;
        let gain_required = plan.payload.graph.requires_volume();
        let current = self
            .qualify_mixed_compiler(gain_required, &plan.payload.capture, cancel.clone())
            .await?;
        let captions = plan.payload.captions.as_ref();
        let current = if captions.is_some() {
            remaining()?;
            self.qualify_subrip_mux(current, cancel.clone()).await?
        } else {
            current
        };
        if current != plan.payload.tools
            || max_bytes == 0
            || current.ffmpeg.sha256 != self.ffmpeg.sha256
        {
            return Err(invalid(
                "Mixed components or output reservation differ from the review",
            ));
        }
        validate_staged_inputs_for(
            &plan.payload.sources,
            assets,
            staged,
            Some((plan, workspace)),
            &cancel,
        )
        .await?;
        workspace.revalidate()?;
        let clocks = self
            .measure_picture_clocks(
                (&plan.payload.capture, &plan.payload.graph.video),
                &plan.payload.sources,
                assets,
                staged,
                remaining,
                &cancel,
            )
            .await?;
        let MixedFiltergraph {
            script,
            audio_extents,
        } = mixed_filtergraph(plan, assets, &clocks)?;
        self.verify_mixed_extents(staged, audio_extents, remaining, &cancel)
            .await?;
        let file = tempfile::Builder::new()
            .prefix("payload")
            .rand_bytes(0)
            .suffix(".mkv")
            .tempfile_in(workspace.path())
            .map_err(files::io_error)?;
        let (graph, mut args) = composition_invocation(workspace, staged, &script)?;
        let staged_captions = captions
            .map(|captions| caption_mux::stage(workspace, captions, &mut args))
            .transpose()?;
        args.extend(
            [
                "-map",
                "[outv]",
                "-map",
                "[outa]",
                "-c:v",
                "ffv1",
                "-threads:v",
                "1",
                "-pix_fmt",
                "bgra",
                "-fps_mode",
                "passthrough",
                "-c:a",
                "pcm_s16le",
                "-map_metadata",
                "-1",
                "-map_chapters",
                "-1",
            ]
            .map(String::from),
        );
        if let Some(captions) = captions {
            caption_mux::map(&mut args, staged.len(), captions);
        }
        args.extend(["-f", "matroska", "-fs"].map(String::from));
        args.extend([max_bytes.to_string(), files::path_text(file.path())?]);
        let (ticket, deadline) = self
            .process_budget
            .acquire_with_time(&cancel, remaining)
            .await?;
        let run = process::run(
            Path::new(&self.ffmpeg.path),
            &args,
            deadline,
            4096,
            cancel.clone(),
        )
        .await;
        if let Err(error) = ticket.finish(run) {
            if uncertain(&error) {
                if file.keep().is_err() {
                    tracing::error!(target: "nw_engine::media::mixed_ffmpeg",
                        "Could not retain the mixed render candidate after uncertain process settlement"
                    );
                }
                if graph.keep().is_err() {
                    tracing::error!(target: "nw_engine::media::mixed_ffmpeg",
                        "Could not retain the mixed render graph after uncertain process settlement"
                    );
                }
                if let Some(captions) = staged_captions
                    && captions.keep().is_err()
                {
                    tracing::error!(target: "nw_engine::media::mixed_ffmpeg",
                        "Could not retain the reviewed SubRip input after uncertain process settlement"
                    );
                }
            }
            return Err(error);
        }
        for input in staged {
            input.revalidate(&cancel).await?;
        }
        workspace.revalidate()?;
        identities(self, cancel.clone()).await?;
        let hash_cancel = cancel.clone();
        let (file, candidate, identity) = blocking(move || {
            // The joined render can be read from its held file without a durability flush.
            // The retained proof and final link each sync before inserting their names.
            let candidate = SourceStamp::capture_open_resolved(
                file.path(),
                file.as_file().try_clone().map_err(files::io_error)?,
            )?;
            let identity = candidate.identity_with_limit(&hash_cancel, max_bytes)?;
            Ok((file, candidate, identity))
        })
        .await?;
        let settings = &plan.payload.capture.settings;
        let video_frames = nw_domain::media_execution::exact(&plan.payload.graph.output_frames)?;
        let audio_samples = nw_domain::media_execution::exact(&plan.payload.graph.output_samples)?;
        let channels = match settings.audio_layout {
            AudioLayout::Mono => 1,
            AudioLayout::Stereo => 2,
        };
        let output = admission::from_file(candidate.try_clone_file()?, &cancel)?;
        let probe = self
            .probe_input_with_time(
                output,
                nw_domain::execution::CleanupLimits::default().probe,
                Some(&remaining),
                cancel.clone(),
            )
            .await;
        let (probe, file) = retain_candidate_on_error(probe, file)?;
        let video = probe
            .stream_details
            .get(&0)
            .ok_or_else(|| invalid("Mixed output has no video declaration"))?;
        let audio = probe
            .stream_details
            .get(&1)
            .ok_or_else(|| invalid("Mixed output has no audio declaration"))?;
        if probe
            .streams
            .iter()
            .map(|stream| (stream.index, &stream.kind, stream.codec.as_str()))
            .ne([
                (0, &StreamKind::Video, "ffv1"),
                (1, &StreamKind::Audio, "pcm_s16le"),
            ]
            .into_iter()
            .chain(
                captions
                    .is_some()
                    .then_some((2, &StreamKind::Subtitle, "subrip")),
            ))
            || probe.format != "matroska,webm"
            || video["time_base"] != "1/1000"
            || audio["time_base"] != "1/1000"
            || video["width"].as_u64() != Some(u64::from(settings.width))
            || video["height"].as_u64() != Some(u64::from(settings.height))
            || video["sample_aspect_ratio"].as_str() != Some("1:1")
            || video["pix_fmt"].as_str() != Some("bgra")
            || audio["channels"].as_u64() != Some(channels)
            || audio["sample_rate"]
                .as_str()
                .and_then(|rate| rate.parse::<u32>().ok())
                != Some(settings.sample_rate)
        {
            return Err(invalid(
                "Mixed output stream declarations differ from the reviewed profile",
            ));
        }
        let (captions_proof, file) = if let Some(captions) = captions {
            caption_mux::verify_declaration(&probe, captions)?;
            let recovered = self
                .verify_muxed_captions(&candidate, captions, remaining, &cancel)
                .await;
            let (digest, file) = retain_candidate_on_error(recovered, file)?;
            (Some((captions.cue_count, digest)), file)
        } else {
            (None, file)
        };
        let clocks = self
            .verify_mixed_clocks(
                &candidate,
                settings,
                [video_frames, audio_samples],
                captions.map(|captions| captions.cue_count),
                remaining,
                &cancel,
            )
            .await;
        let (_, file) = retain_candidate_on_error(clocks, file)?;
        let video_bytes = video_frames
            .checked_mul(u64::from(settings.width) * u64::from(settings.height) * 4)
            .ok_or_else(|| invalid("Decoded video counter overflow"))?;
        let audio_bytes = audio_samples
            .checked_mul(2 * channels)
            .ok_or_else(|| invalid("Decoded audio counter overflow"))?;
        let video = self
            .verify_mixed_decode(
                &candidate,
                ["0:v:0", "rawvideo", "-pix_fmt", "bgra", "rawvideo"],
                video_bytes,
                remaining,
                &cancel,
                None,
            )
            .await;
        let (video_sha256, file) = retain_candidate_on_error(video, file)?;
        let pcm = self
            .verify_mixed_decode(
                &candidate,
                ["0:a:0", "pcm_s16le", "-sample_fmt", "s16", "s16le"],
                audio_bytes,
                remaining,
                &cancel,
                None,
            )
            .await;
        let (pcm_sha256, file) = retain_candidate_on_error(pcm, file)?;
        Ok(VerifiedMixedCandidate {
            file,
            identity,
            proof: MixedSignalProof {
                video_frames,
                audio_samples,
                video_sha256,
                pcm_sha256,
                captions: captions_proof,
            },
        })
    }

    pub(super) async fn verify_mixed_extents(
        &self,
        staged: &[StagedMixedInput],
        audio_extents: Vec<AudioExtent>,
        remaining: impl Fn() -> Result<Duration>,
        cancel: &CancellationToken,
    ) -> Result<()> {
        for extent in audio_extents {
            let stage = &staged[extent.input];
            let source = SourceStamp::capture_open_resolved(
                stage.path(),
                stage.stage.as_file().try_clone().map_err(files::io_error)?,
            )?;
            self.verify_staged_pcm_clock(
                &source,
                &extent,
                stage.clock.offset_seconds().unwrap_or(0),
                &remaining,
                cancel,
            )
            .await?;
            let index = format!("0:{}", extent.index);
            let stop = format!("atrim=end_sample={}", extent.samples);
            let expected = extent
                .samples
                .checked_mul(2 * extent.channels)
                .ok_or_else(|| invalid("Normalized audio sample verification overflow"))?;
            self.verify_mixed_decode(
                &source,
                [index.as_str(), "pcm_s16le", "-sample_fmt", "s16", "s16le"],
                expected,
                &remaining,
                cancel,
                Some(&stop),
            )
            .await?;
        }
        Ok(())
    }

    async fn verify_mixed_clocks(
        &self,
        source: &SourceStamp,
        settings: &nw_domain::media::MediaSettings,
        [frames, samples]: [u64; 2],
        cue_count: Option<usize>,
        remaining: impl Fn() -> Result<Duration>,
        cancel: &CancellationToken,
    ) -> Result<()> {
        let input = admission::from_file(source.try_clone_file()?, cancel)?;
        let entries = if cue_count.is_some() {
            "frame=stream_index,pts,nb_samples:subtitle="
        } else {
            "frame=stream_index,pts,nb_samples"
        };
        let mut args = [
            "-v",
            "error",
            "-max_alloc",
            "67108864",
            "-threads",
            "1",
            "-show_frames",
            "-show_entries",
            entries,
            "-of",
            "compact=p=0:nk=0",
        ]
        .map(String::from)
        .to_vec();
        args.extend(input.options());
        args.extend(["-i", "fd:"].map(String::from));
        // The compact writer can emit empty subtitle records. The previously
        // verified muxed cue count bounds their expansion independently.
        let blank_subtitle_rows = cue_count.map_or(0, |count| 2 * count as u64 + 1);
        let budget = ClockRows {
            video_frames: frames,
            audio_samples: samples,
            blank_subtitle_rows,
        };
        let stdout_bytes = budget.stdout_bytes()?;
        let received = Arc::new(Mutex::new(ClockFacts {
            row: Vec::new(),
            frames: 0,
            samples: 0,
            blank_subtitle_rows: 0,
            budget,
        }));
        let consumer = Arc::clone(&received);
        let rate = settings.frame_rate;
        let video_clock = (1000 * rate.denominator() as u128, rate.numerator() as u128);
        let audio_clock = (1000, u128::from(settings.sample_rate));
        let consume = Box::new(move |chunk: &[u8]| {
            consumer
                .lock()
                .map_err(|_| invalid("Mixed clock verifier lock failed"))?
                .feed(chunk, video_clock, audio_clock)
        });
        let (ticket, deadline) = self
            .process_budget
            .acquire_with_time(cancel, remaining)
            .await?;
        let result = process::stream_verified_readonly(
            Path::new(&self.ffprobe.path),
            &args,
            deadline,
            input.file,
            process::StreamLimits {
                stdout_bytes,
                stderr_bytes: 4096,
            },
            consume,
            cancel.clone(),
        )
        .await;
        ticket.finish(result)?;
        source.revalidate()?;
        let actual = received
            .lock()
            .map_err(|_| invalid("Mixed clock verifier lock failed"))?;
        if !actual.row.is_empty() || (actual.frames, actual.samples) != (frames, samples) {
            return Err(invalid(
                "Mixed frame clocks do not cover the complete reviewed signal",
            ));
        }
        Ok(())
    }

    pub async fn publish_verified_mixed(
        &self,
        request: MixedPublishRequest<'_>,
    ) -> Result<FileIdentity> {
        let MixedPublishRequest {
            candidate,
            originals,
            output,
            parent,
            job_id,
            cancel,
            observer,
        } = request;
        let VerifiedMixedCandidate {
            file,
            identity,
            proof,
        } = candidate;
        let MixedSignalProof {
            video_frames,
            audio_samples,
            video_sha256,
            pcm_sha256,
            captions,
        } = proof;
        nw_domain::projects::validate_id(job_id)?;
        let output_path = output
            .parent()
            .ok_or_else(|| invalid("Mixed publication parent is missing"))?;
        let directory = DirectoryStamp::capture_resolved(output_path)?;
        directory.require_object(parent)?;
        let recheck = cancel.clone();
        let (stage, proof, source, identity) = blocking(move || {
            let path = file.path().to_owned();
            let original = file.as_file().try_clone().map_err(files::io_error)?;
            let stage = nw_platform::publication::RetainedStaging::new(file)?;
            let proof_name = format!(".numera-proof-{}", uuid::Uuid::new_v4());
            let proof = stage.create_proof(proof_name.as_ref())?;
            let source = SourceStamp::capture_open_resolved(&path, original)?;
            let expected_bytes = nw_domain::media_execution::exact(&identity.bytes)?;
            if source.identity_with_limit(&recheck, expected_bytes)? != identity {
                return Err(DomainError::new(
                    "SOURCE_CHANGED",
                    "Verified mixed candidate changed before its publication fence",
                ));
            }
            Ok((stage, proof, source, identity))
        })
        .await?;
        identities(self, cancel.clone()).await?;
        let mut verification = format!(
            "FFV1/BGRA {video_frames} decoded frames ({video_sha256}); PCM {audio_samples} decoded samples ({pcm_sha256})"
        );
        if let Some((count, sha256)) = captions {
            verification.push_str(&format!("; SubRip {count} verified cues ({sha256})"));
        }
        let sources: Vec<_> = originals.into_iter().map(|input| input.original).collect();
        publish_output(
            VerifiedOutput {
                file: PublicationStaging::Linked {
                    file: Box::new(stage),
                    proof,
                    readback: Box::new(source),
                },
                identity,
                sources,
            },
            OutputDestination {
                path: files::path_text(output)?,
                parent: directory,
                parent_object: parent.clone(),
                replacement: None,
            },
            job_id,
            verification,
            cancel,
            observer,
        )
        .await
    }

    async fn verify_mixed_decode(
        &self,
        source: &SourceStamp,
        [stream, codec, option, format, muxer]: [&str; 5],
        expected: u64,
        remaining: impl Fn() -> Result<Duration>,
        cancel: &CancellationToken,
        normalized_audio_filter: Option<&str>,
    ) -> Result<String> {
        let mut args = [
            "-hide_banner",
            "-nostdin",
            "-v",
            "error",
            "-xerror",
            "-max_alloc",
            "67108864",
            "-threads",
            "1",
        ]
        .map(String::from)
        .to_vec();
        let input = if normalized_audio_filter.is_some() {
            args.extend(admission::options("nut"));
            let mut file = source.try_clone_file()?;
            file.rewind().map_err(files::io_error)?;
            file
        } else {
            let input = admission::from_file(source.try_clone_file()?, cancel)?;
            args.extend(input.options());
            input.file
        };
        args.extend(
            [
                "-i", "fd:", "-map", stream, "-c", codec, "-threads", "1", option, format,
            ]
            .map(String::from),
        );
        if muxer == "rawvideo" {
            args.extend(["-fps_mode", "passthrough"].map(String::from));
        }
        if let Some(filter) = normalized_audio_filter {
            args.extend(["-af", filter].map(String::from));
        }
        args.extend(["-f", muxer, "pipe:1"].map(String::from));
        let proof = Arc::new(Mutex::new((0_u64, Sha256::new())));
        let received = Arc::clone(&proof);
        let consumer = Box::new(move |bytes: &[u8]| {
            let mut actual = received
                .lock()
                .map_err(|_| invalid("Mixed signal verifier lock failed"))?;
            actual.0 = actual
                .0
                .checked_add(bytes.len() as u64)
                .filter(|bytes| *bytes <= expected)
                .ok_or_else(|| {
                    invalid("Decoded mixed output exceeds its reviewed signal length")
                })?;
            actual.1.update(bytes);
            Ok(())
        });
        let (ticket, deadline) = self
            .process_budget
            .acquire_with_time(cancel, remaining)
            .await?;
        let result = process::stream_verified_readonly(
            Path::new(&self.ffmpeg.path),
            &args,
            deadline,
            input,
            process::StreamLimits {
                stdout_bytes: expected,
                stderr_bytes: 4096,
            },
            consumer,
            cancel.clone(),
        )
        .await;
        ticket.finish(result)?;
        source.revalidate()?;
        let actual = proof
            .lock()
            .map_err(|_| invalid("Mixed signal verifier lock failed"))?;
        if actual.0 != expected {
            return Err(invalid(
                "Decoded mixed output is shorter than its reviewed signal length",
            ));
        }
        Ok(hex::encode(actual.1.clone().finalize()))
    }
}

const MAX_CLOCK_ROW_BYTES: usize = 96;

#[derive(Clone, Copy)]
struct ClockRows {
    video_frames: u64,
    audio_samples: u64,
    blank_subtitle_rows: u64,
}

impl ClockRows {
    fn stdout_bytes(self) -> Result<u64> {
        // Each positive PCM row adds at least one sample frame. Admission
        // limits duration to 600 seconds, so even that expansion fits the
        // existing verified-stream cap.
        self.video_frames
            .checked_add(self.audio_samples)
            .and_then(|rows| rows.checked_add(self.blank_subtitle_rows))
            .and_then(|rows| rows.checked_mul(MAX_CLOCK_ROW_BYTES as u64 + 1))
            .filter(|bytes| (1..=process::MAX_VERIFIED_STREAM_BYTES).contains(bytes))
            .ok_or_else(|| invalid("Mixed clock output exceeds its admitted row budget"))
    }
}

struct ClockFacts {
    row: Vec<u8>,
    frames: u64,
    samples: u64,
    blank_subtitle_rows: u64,
    budget: ClockRows,
}

impl ClockFacts {
    fn feed(
        &mut self,
        mut chunk: &[u8],
        video_clock: (u128, u128),
        audio_clock: (u128, u128),
    ) -> Result<()> {
        while !chunk.is_empty() {
            let end = chunk.iter().position(|byte| *byte == b'\n');
            let count = end.unwrap_or(chunk.len());
            if self.row.len() + count > MAX_CLOCK_ROW_BYTES {
                return Err(invalid("Mixed decoded clock row exceeds its finite format"));
            }
            self.row.extend_from_slice(&chunk[..count]);
            let Some(end) = end else {
                break;
            };
            let text = std::str::from_utf8(&self.row)
                .map_err(|_| invalid("Invalid mixed clock encoding"))?;
            let fields = text.trim_end_matches('\r').split('|').collect::<Vec<_>>();
            let rounded =
                |count, (num, den): (u128, u128)| (u128::from(count) * num + den / 2) / den;
            let value = |field: &str, key| {
                field
                    .strip_prefix(key)
                    .and_then(|text| text.parse::<u64>().ok())
                    .ok_or_else(|| invalid("Mixed clock row lacks a valid counter"))
            };
            match fields.as_slice() {
                [""] if self.blank_subtitle_rows < self.budget.blank_subtitle_rows => {
                    self.blank_subtitle_rows += 1;
                }
                ["stream_index=0", pts]
                    if self.frames < self.budget.video_frames
                        && u128::from(value(pts, "pts=")?) == rounded(self.frames, video_clock) =>
                {
                    self.frames += 1;
                }
                ["stream_index=1", pts, samples]
                    if u128::from(value(pts, "pts=")?) == rounded(self.samples, audio_clock) =>
                {
                    let samples = value(samples, "nb_samples=")?;
                    self.samples = self
                        .samples
                        .checked_add(samples)
                        .filter(|total| samples > 0 && *total <= self.budget.audio_samples)
                        .ok_or_else(|| {
                            invalid("Mixed PCM clock contains an invalid sample count")
                        })?;
                }
                _ => {
                    return Err(invalid(
                        "Decoded mixed stream has a shifted, duplicate or discontinuous clock",
                    ));
                }
            }
            self.row.clear();
            chunk = &chunk[end + 1..];
        }
        Ok(())
    }
}
