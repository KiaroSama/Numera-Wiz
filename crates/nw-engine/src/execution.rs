//! Execute reviewed copies and remuxes through the shared verifier.
#[cfg(all(windows, target_arch = "x86_64"))]
use super::strict_gpu;
use super::{
    Engine, ExecutionEvent, Observer, RemuxExecutor, admission,
    avc_export::verified_quality,
    blocking, cover_add, media_join,
    muxing::verify_structure,
    output_parent_stamp, preservation,
    publication::{
        VerifiedStaging, prepare_staging, publish, require_replacement_fence, stage_chapter_sidecar,
    },
    registered_object, subtitle_burn, track_append, video_signaling,
};
use nw_domain::{
    DomainError, Result,
    execution::process_lifetime_uncertain,
    mux::CleanAction,
    records::{FileIdentity, Plan},
};
use nw_platform::{
    files::{self, io_error},
    publication::RetainedStaging,
};
use std::{collections::BTreeMap, io::Seek, path::Path, sync::Arc};
use tokio_util::sync::CancellationToken;

impl Engine {
    pub async fn execute(
        &self,
        plan: &Plan,
        cancel: CancellationToken,
    ) -> Result<(Option<FileIdentity>, String, Option<Vec<String>>)> {
        if plan.expires_at.parse::<u64>().unwrap_or(0) <= nw_platform::epoch_seconds() {
            return Err(DomainError::new(
                "PLAN_EXPIRED",
                "Review a fresh plan before accepting execution",
            ));
        }
        self.execute_software(plan, cancel, None, Arc::new(|_| Box::pin(async { Ok(()) })))
            .await
    }
    pub async fn execute_observed(
        &self,
        plan: &Plan,
        cancel: CancellationToken,
        job_id: &str,
        observer: Observer,
    ) -> Result<(Option<FileIdentity>, String, Option<Vec<String>>)> {
        self.execute_software(plan, cancel, Some(job_id), observer)
            .await
    }

    async fn execute_software(
        &self,
        plan: &Plan,
        cancel: CancellationToken,
        job_id: Option<&str>,
        observer: Observer,
    ) -> Result<(Option<FileIdentity>, String, Option<Vec<String>>)> {
        self.validate_plan(plan)?;
        if plan.required_nvidia_encode().is_some() {
            return Err(nw_domain::avc_export::unavailable_gpu_route());
        }
        self.execute_validated(plan, cancel, job_id, observer, RemuxExecutor::Software)
            .await
    }

    pub(super) async fn execute_validated(
        &self,
        plan: &Plan,
        cancel: CancellationToken,
        job_id: Option<&str>,
        observer: Observer,
        executor: RemuxExecutor,
    ) -> Result<(Option<FileIdentity>, String, Option<Vec<String>>)> {
        require_replacement_fence(
            job_id.is_some(),
            plan.reviewed_output_replacement().is_some(),
        )?;
        let output_parent = output_parent_stamp(plan)?;
        let source = plan.source.identity.clone();
        let object = registered_object(&plan.source)?.clone();
        let ffmpeg = plan.ffmpeg.clone();
        let ffprobe = plan.ffprobe.clone();
        let token = cancel.clone();
        blocking(move || {
            let stamp = files::SourceStamp::capture_resolved(Path::new(&source.path))?;
            stamp.require_object(&object)?;
            files::revalidate(&source, &token)?;
            stamp.require_object(&object)?;
            files::revalidate(&ffmpeg, &token)?;
            files::revalidate(&ffprobe, &token)
        })
        .await?;
        output_parent.revalidate()?;
        let reviewed_replacement = nw_domain::plans::validate_requirements(plan)?
            .output_create
            .reviewed_replacement
            .is_some();
        if reviewed_replacement {
            let reviewed_plan = plan.clone();
            let target_cancellation = cancel.clone();
            blocking(move || crate::revalidate_plan_output(&reviewed_plan, &target_cancellation))
                .await?;
        } else {
            files::revalidate_output(&plan.output)?;
        }
        match plan.resolution.action {
            CleanAction::Skip => Ok((
                None,
                "Explicit no-match skip; no output artifact was produced".into(),
                None,
            )),
            CleanAction::CopyUnchanged => {
                let staging = prepare_staging(plan, job_id, &observer).await?;
                observer(ExecutionEvent::Prepared(vec![
                    "rust:verified-byte-copy".into(),
                    plan.source.identity.path.clone(),
                    plan.output.clone(),
                ]))
                .await?;
                let source = plan.source.identity.clone();
                let object = registered_object(&plan.source)?.clone();
                let token = cancel.clone();
                let deadline = plan
                    .execution_limits
                    .as_ref()
                    .map_or(nw_domain::execution::DeadlinePolicy::Disabled, |limits| {
                        limits.operation
                    });
                let progress_observer = observer.clone();
                let runtime = tokio::runtime::Handle::current();
                let (staging, actual, source_stamp) = blocking(move || {
                    files::copy_into_staging_observed(
                        &source,
                        &object,
                        staging,
                        &token,
                        deadline,
                        &mut |progress| {
                            runtime.block_on(progress_observer(ExecutionEvent::Progress(progress)))
                        },
                    )
                })
                .await?;
                observer(ExecutionEvent::Verifying).await?;
                let verification = if reviewed_replacement {
                    "Full byte SHA-256 and length verified before reviewed replacement publication"
                } else {
                    "Full byte SHA-256 and length verified before no-replace publication"
                }
                .to_owned();
                let artifact = publish(
                    VerifiedStaging {
                        file: staging,
                        identity: actual,
                        sources: vec![source_stamp],
                    },
                    plan,
                    job_id,
                    verification.clone(),
                    cancel,
                    observer,
                )
                .await?;
                Ok((Some(artifact), verification, None))
            }
            CleanAction::Remux => self.remux(plan, cancel, job_id, observer, executor).await,
        }
    }
    async fn remux(
        &self,
        plan: &Plan,
        cancel: CancellationToken,
        job_id: Option<&str>,
        observer: Observer,
        executor: RemuxExecutor,
    ) -> Result<(Option<FileIdentity>, String, Option<Vec<String>>)> {
        self.verify_legacy_normalization_writer(plan, &cancel)
            .await?;
        let standalone = job_id.is_none();
        let source = plan.source.identity.clone();
        let token = cancel.clone();
        let frozen_demuxer = admission::frozen_demuxer(&plan.source.probe.format)?;
        let avc_append = !plan.added_tracks.is_empty()
            && track_append::reviewed_profile(plan)?
                == crate::output_profile::OutputProfile::IsoMp4AvcAppend;
        let verify_held_mp4 = avc_append
            || ((plan.cover_add.is_some() || plan.cover_edit.is_some()) && frozen_demuxer == "mov");
        let verified_mirror = plan
            .avc_export
            .as_ref()
            .is_some_and(nw_domain::avc_export::Encode::verified_quality);
        let original_cover = if verify_held_mp4 && plan.cover_edit.is_some() {
            Some(cover_add::mp4::original_format(&plan.source)?)
        } else {
            None
        };
        let object = registered_object(&plan.source)?.clone();
        let (input, source_stamp) = blocking(move || {
            let path = Path::new(&source.path);
            let mut input = admission::open(path, &token)?;
            if input.demuxer != frozen_demuxer {
                return Err(DomainError::new(
                    "SOURCE_CHANGED",
                    "Held input format differs from the reviewed source",
                ));
            }
            let stamp = files::SourceStamp::capture_open_resolved(
                path,
                input.file.try_clone().map_err(io_error)?,
            )?;
            stamp.require_object(&object)?;
            if verify_held_mp4 {
                cover_add::mp4::verify_source_identity(&stamp, &source, &token)?;
                input.file.rewind().map_err(io_error)?;
                cover_add::mp4::verify_source(&mut input.file, original_cover, &token).map_err(
                    |error| {
                        if avc_append {
                            track_append::map_avc_cover_error(error)
                        } else {
                            error
                        }
                    },
                )?;
            } else if verified_mirror {
                verified_quality::verify_source_identity(&stamp, &source, &token)?;
                input.file.rewind().map_err(io_error)?;
            } else {
                files::revalidate(&source, &token)?;
            }
            stamp.require_object(&object)?;
            Ok((input, stamp))
        })
        .await?;
        let mut staging = prepare_staging(plan, job_id, &observer).await?;
        let cleanup_named_staging = !(cfg!(windows) && standalone);
        let standalone_workspace = if standalone {
            let directory = staging.path().parent().expect("Owned staging directory");
            Some(files::DirectoryStamp::capture_resolved(directory)?)
        } else {
            None
        };
        let staging_name = files::path_text(staging.path())?;
        let mut additions = track_append::stage(
            &plan.added_tracks,
            staging
                .path()
                .parent()
                .expect("Owned staging directory")
                .to_owned(),
            cancel.clone(),
        )
        .await?;
        let mut join = if plan.media_join.is_some() {
            Some(
                media_join::stage(
                    plan,
                    staging.path().parent().expect("Owned staging directory"),
                    cancel.clone(),
                )
                .await?,
            )
        } else {
            None
        };
        let mut caption = if plan.subtitle_burn.is_some() {
            Some(self.stage_caption(plan, &staging, cancel.clone()).await?)
        } else {
            None
        };
        let added_paths = additions
            .iter()
            .enumerate()
            .map(|(index, input)| {
                Ok((
                    track_append::placeholder(index),
                    format!("file:{}", files::path_text(input.path())?),
                ))
            })
            .collect::<Result<BTreeMap<_, _>>>()?;
        let mut sidecar = if let Some(import) = &plan.resolution.chapter_import {
            Some(stage_chapter_sidecar(import, staging.path(), &cancel).await?)
        } else {
            None
        };
        let mut cover = if let Some(image) = plan.cover_to_attach() {
            Some(
                cover_add::stage(
                    image,
                    staging.path().parent().expect("Owned staging directory"),
                    cancel.clone(),
                )
                .await?,
            )
        } else {
            None
        };
        let args = plan
            .argv_template
            .iter()
            .map(|v| match v.as_str() {
                "@owned_staging@" => staging_name.clone(),
                cover_add::IMAGE => cover
                    .as_ref()
                    .expect("Validated cover invocation")
                    .argument()
                    .to_owned(),
                media_join::SIDECAR => join
                    .as_ref()
                    .expect("Validated packet join")
                    .manifest()
                    .to_owned(),
                subtitle_burn::FILTER => caption
                    .as_ref()
                    .expect("Validated caption invocation")
                    .filter()
                    .to_owned(),
                "@chapter_sidecar@" => sidecar
                    .as_ref()
                    .expect("Validated chapter invocation")
                    .argument
                    .clone(),
                _ => added_paths.get(v).unwrap_or(v).clone(),
            })
            .collect::<Vec<_>>();
        observer(ExecutionEvent::Prepared(args.clone())).await?;
        let ticket = self.process_budget.acquire(&cancel).await?;
        if let Err(error) = source_stamp.revalidate().and_then(|_| {
            for input in &additions {
                input.revalidate()?;
            }
            if let Some(join) = &join {
                join.revalidate()?;
            }
            if let Some(caption) = &caption {
                caption.revalidate()?;
            }
            if let Some(cover) = &cover {
                cover.revalidate()?;
            }
            sidecar
                .as_ref()
                .map_or(Ok(()), |sidecar| sidecar.stamp.revalidate())
        }) {
            return ticket.finish(Err(error));
        }
        let deadline = plan.execution_limits.clone().unwrap_or_default().operation;
        let deadline = if verified_mirror {
            verified_quality::deadline(deadline)
        } else {
            deadline
        };
        let mut retain_inputs = |caption: &mut Option<subtitle_burn::StagedCaption>, retain| {
            for addition in &mut additions {
                addition.retain_on_drop(retain);
            }
            if let Some(join) = &mut join {
                join.retain_on_drop(retain);
            }
            if let Some(caption) = caption {
                caption.retain_on_drop(retain);
            }
            if let Some(sidecar) = &mut sidecar {
                sidecar.retain_on_drop(retain);
            }
            if let Some(cover) = &mut cover {
                cover.retain_on_drop(retain);
            }
        };
        match executor {
            RemuxExecutor::Software => {
                // Keep every named child input if supervision ends before custody settles.
                retain_inputs(&mut caption, true);
                staging.disable_cleanup(true);
                let process = crate::gpu_accel::encode::run_export_with_gpu_fallback(
                    self,
                    input.file,
                    crate::gpu_accel::encode::ExportFallbackCall {
                        plan,
                        cpu_args: &args,
                        deadline,
                        staging: staging.as_file(),
                        cancel: &cancel,
                        observer: &observer,
                    },
                )
                .await;
                let settled = ticket.finish(process);
                if !settled.as_ref().is_err_and(process_lifetime_uncertain) {
                    retain_inputs(&mut caption, false);
                }
                if let Err(error) = settled {
                    if let Some(workspace) =
                        standalone_workspace.filter(|_| !process_lifetime_uncertain(&error))
                    {
                        drop((additions, join, caption, sidecar, cover));
                        let destination = output_parent_stamp(plan);
                        let retained = blocking(move || {
                            let destination = destination?;
                            RetainedStaging::retain_failed_standalone(
                                staging,
                                &destination,
                                &workspace,
                            )
                        })
                        .await;
                        match retained {
                            Ok(path) => {
                                tracing::warn!(target: "nw_engine", staging=%path.display(), "Settled standalone staging retained with its workspace");
                            }
                            Err(retention) => {
                                tracing::warn!(target: "nw_engine", code=%retention.code, "Could not confirm retained standalone staging");
                            }
                        }
                        return Err(error);
                    }
                    if !cleanup_named_staging {
                        tracing::warn!(target: "nw_engine", staging=%staging.path().display(), "Left standalone staging untouched after uncertain process settlement");
                        return Err(error);
                    }
                    match staging.keep() {
                        Ok((_, retained)) => {
                            tracing::warn!(target: "nw_engine", staging=%retained.display(),"Owned staging retained after process failure; no output was published");
                        }
                        Err(retention) => {
                            tracing::warn!(target: "nw_engine", error=%retention.error,"Could not retain owned staging after process failure");
                        }
                    }
                    return Err(error);
                }
                if cleanup_named_staging {
                    staging.disable_cleanup(false);
                }
            }
            #[cfg(all(windows, target_arch = "x86_64"))]
            RemuxExecutor::Nvidia(process) => {
                let expected = subtitle_burn::expected_native_encode_argv(
                    plan,
                    staging.path().parent().expect("Owned staging directory"),
                    &staging_name,
                );
                match expected {
                    Ok(expected) if expected == args => {}
                    Err(error) => return ticket.finish(Err(error)),
                    Ok(_) => {
                        return ticket.finish(Err(DomainError::new(
                            "INVALID_PLAN",
                            "Prepared NVIDIA arguments differ from the exact reviewed staging",
                        )));
                    }
                }
                let mut pinned = match strict_gpu::pin_source(
                    &plan.source,
                    frozen_demuxer,
                    cancel.clone(),
                )
                .await
                {
                    Ok(source) => source,
                    Err(error) => return ticket.finish(Err(error)),
                };
                if let Some(caption) = &caption {
                    pinned = match caption
                        .native_paths()
                        .and_then(|paths| pinned.with_caption(paths))
                    {
                        Ok(source) => source,
                        Err(error) => return ticket.finish(Err(error)),
                    };
                }
                let invocation = match process.invocation(&plan.ffmpeg, &args) {
                    Ok(invocation) => invocation,
                    Err(error) => return ticket.finish(Err(error)),
                };
                if let Err(error) = source_stamp.revalidate() {
                    return ticket.finish(Err(error));
                }
                // A dropped request may outlive this future in the native
                // registry. Keep the journaled payload until receipt or recovery.
                retain_inputs(&mut caption, true);
                staging.disable_cleanup(true);
                let settled = crate::progress::run_seekable(
                    invocation,
                    pinned,
                    deadline,
                    ticket,
                    cancel.clone(),
                    &observer,
                )
                .await;
                if !settled.as_ref().is_err_and(process_lifetime_uncertain) {
                    retain_inputs(&mut caption, false);
                }
                settled.inspect_err(|error| {
                    tracing::warn!(target: "nw_engine", code=%error.code, staging=%staging.path().display(), "Owned NVIDIA staging retained for recovery");
                })?;
                if cleanup_named_staging {
                    staging.disable_cleanup(false);
                }
            }
        }
        source_stamp.revalidate()?;
        if let Some(sidecar) = sidecar {
            let token = cancel.clone();
            blocking(move || sidecar.verify(&token)).await?;
        }
        let owned_stage = staging.as_file().try_clone().map_err(io_error)?;
        let encoder = crate::matroska_encoder::Recipe::approved(plan);
        let stage_path = staging.path().to_owned();
        let token = cancel.clone();
        let (staged_bytes, encoder_stamp, mut original_stamp) = blocking(move || {
            if let Some(encoder) = encoder {
                let stamp = encoder.apply(owned_stage, &stage_path, &token)?;
                return Ok((stamp.byte_len()?, Some(stamp), None));
            }
            owned_stage.sync_all().map_err(io_error)?;
            let stamp = files::SourceStamp::capture_open_resolved(&stage_path, owned_stage)?;
            Ok((stamp.byte_len()?, None, Some(stamp)))
        })
        .await?;
        if staged_bytes == 0 {
            return Err(DomainError::new(
                "VERIFICATION_FAILED",
                "This attempt produced no new staging bytes",
            ));
        }
        observer(ExecutionEvent::Verifying).await?;
        let probe_deadline = plan.execution_limits.clone().unwrap_or_default().probe;
        let matroska_stamp = encoder_stamp.or_else(|| {
            plan.subtitle_burn.as_ref()?;
            original_stamp.take()
        });
        let mut mirror_readback = None;
        let (observed, held_stage) = if verified_mirror {
            staging.disable_cleanup(true);
            let probe = verified_quality::probe_staging(
                self,
                plan,
                staging.as_file(),
                staging.path(),
                &cancel,
            )
            .await;
            if cleanup_named_staging && !probe.as_ref().is_err_and(process_lifetime_uncertain) {
                staging.disable_cleanup(false);
            }
            let (probe, staged) = probe?;
            mirror_readback = Some(staged);
            (probe, None)
        } else if let Some(stamp) = matroska_stamp {
            let token = cancel.clone();
            let (input, stamp) = blocking(move || {
                let input = admission::from_file(stamp.try_clone_file()?, &token)?;
                if input.demuxer != "matroska" {
                    return Err(DomainError::new(
                        "VERIFICATION_FAILED",
                        "Verified staging is not Matroska",
                    ));
                }
                Ok((input, stamp))
            })
            .await?;
            (
                self.probe_input(input, probe_deadline, cancel.clone())
                    .await?,
                Some(stamp),
            )
        } else if verify_held_mp4 {
            let expected = cover_add::mp4::expected_cover(plan)?;
            let held = staging.as_file().try_clone().map_err(io_error)?;
            let path = staging.path().to_owned();
            let token = cancel.clone();
            let (input, stamp) = blocking(move || {
                let stamp = files::SourceStamp::capture_open_resolved(&path, held)?;
                let input =
                    cover_add::mp4::verify_output(stamp.try_clone_file()?, expected, &token)?;
                stamp.revalidate()?;
                Ok((input, stamp))
            })
            .await?;
            (
                self.probe_input(input, probe_deadline, cancel.clone())
                    .await?,
                Some(stamp),
            )
        } else {
            (
                self.probe_with_policy(staging.path(), probe_deadline, cancel.clone())
                    .await?,
                None,
            )
        };
        if plan.avc_export.is_none() {
            verify_structure(plan, &observed)?;
        }
        let aspect_evidence = if plan.video_sample_aspect_ratio.is_some() {
            Some(
                video_signaling::sar::verify(
                    self,
                    plan,
                    &source_stamp,
                    staging.as_file(),
                    &observed,
                    cancel.clone(),
                )
                .await?,
            )
        } else {
            None
        };
        let mut mirror_sha256 = None;
        let mut verification = if verified_mirror {
            let staged = mirror_readback.as_ref().expect("Verified mirror staging");
            staging.disable_cleanup(true);
            let verified = verified_quality::verify(
                self,
                plan,
                &source_stamp,
                staged,
                &observed,
                cancel.clone(),
                &observer,
            )
            .await;
            if cleanup_named_staging && !verified.as_ref().is_err_and(process_lifetime_uncertain) {
                staging.disable_cleanup(false);
            }
            let (evidence, sha256) = verified?;
            mirror_sha256 = sha256;
            evidence
        } else if plan.avc_export.is_some() {
            self.verify_avc(plan, staging.path(), &observed, cancel.clone(), &observer)
                .await?
        } else if plan.video_retime.is_some() {
            self.verify_video_retime(plan, staging.path(), &observed, cancel.clone())
                .await?
        } else if plan.media_join.is_some() {
            preservation::verify_join(
                self,
                plan,
                staging.path(),
                &observed,
                cancel.clone(),
                &observer,
            )
            .await?
        } else if plan.audio_edit.is_some() {
            self.verify_audio_edit(plan, staging.path(), &observed, cancel.clone())
                .await?
        } else {
            preservation::verify(
                self,
                plan,
                match &held_stage {
                    Some(output) => preservation::PacketFiles::Held {
                        source: &source_stamp,
                        output,
                        demuxer: frozen_demuxer,
                    },
                    None => preservation::PacketFiles::Paths(staging.path()),
                },
                &observed,
                &additions
                    .iter()
                    .map(track_append::StagedInput::path)
                    .collect::<Vec<_>>(),
                cancel.clone(),
                &observer,
            )
            .await?
        };
        if plan.video_signaling.is_some() {
            let evidence = video_signaling::verify(
                self,
                plan,
                &source_stamp,
                staging.as_file(),
                &observed,
                cancel.clone(),
            )
            .await?;
            verification.push(' ');
            verification.push_str(evidence);
        }
        if let Some(evidence) = aspect_evidence {
            verification.push(' ');
            verification.push_str(evidence);
        }
        for input in &additions {
            input.revalidate()?;
        }
        if let Some(join) = &join {
            join.revalidate()?;
        }
        if let Some(caption) = &caption {
            caption.revalidate()?;
        }
        if let Some(cover) = &cover {
            cover.revalidate()?;
        }
        let verified_stage = original_stamp
            .or(held_stage)
            .expect("Held verification staging");
        let token = cancel.clone();
        let (actual, verified_stage) = blocking(move || {
            let actual = verified_stage.identity_with_limit(&token, staged_bytes)?;
            Ok((actual, verified_stage))
        })
        .await?;
        if mirror_sha256.is_some_and(|digest| actual.sha256 != digest) {
            return Err(DomainError::new(
                "SOURCE_CHANGED",
                "Staging differs from the verified mirror bytes",
            ));
        }
        if !plan.audio_normalization.is_empty() {
            let measured = self
                .verify_normalization(plan, &observed, &actual, cancel.clone())
                .await?;
            verification.push(' ');
            verification.push_str(&measured.join(". "));
            verification.push('.');
        }
        let source = plan.source.identity.clone();
        let token = cancel.clone();
        let source_stamp = blocking(move || {
            if verify_held_mp4 {
                cover_add::mp4::verify_source_identity(&source_stamp, &source, &token)?;
            } else if verified_mirror {
                verified_quality::verify_source_identity(&source_stamp, &source, &token)?;
            } else {
                files::revalidate(&source, &token)?;
            }
            source_stamp.revalidate()?;
            Ok(source_stamp)
        })
        .await?;
        if cancel.is_cancelled() {
            return Err(DomainError::new(
                "CANCELLED",
                "Cancelled before publication fence",
            ));
        }
        verified_stage.revalidate()?;
        let artifact = publish(
            VerifiedStaging {
                file: staging,
                identity: actual,
                sources: std::iter::once(source_stamp)
                    .chain(
                        additions
                            .into_iter()
                            .map(track_append::StagedInput::into_source),
                    )
                    .chain(
                        caption
                            .into_iter()
                            .flat_map(subtitle_burn::StagedCaption::into_sources),
                    )
                    .chain(
                        join.into_iter()
                            .flat_map(media_join::StagedJoin::into_originals),
                    )
                    .chain(cover.into_iter().map(cover_add::StagedCover::into_source))
                    .collect(),
            },
            plan,
            job_id,
            verification.clone(),
            cancel,
            observer,
        )
        .await?;
        Ok((Some(artifact), verification, Some(args)))
    }
}
