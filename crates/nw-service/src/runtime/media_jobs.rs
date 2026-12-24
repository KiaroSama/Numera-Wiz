//! Media acceptance captures current authority; execution consumes only the accepted snapshot.
use super::{scheduler::MediaDispatch, *};
use nw_domain::media_execution::{
    self as domain, AcceptedMediaPayload, MediaArtifact, MediaArtifactState, MediaExecutionEvent,
    MediaExecutionFact, MediaInvocation, MediaJobKind, MediaJobState, MediaJobV1, MediaOutputClaim,
    MediaResourceReservation, MediaStage, StoredJob,
};
use std::ops::ControlFlow;

fn publication_unconfirmed(message: &str) -> DomainError {
    DomainError::new("PUBLICATION_UNCONFIRMED", message)
}

pub(super) fn defer_publication_recovery(mut error: DomainError) -> DomainError {
    if matches!(
        error.code.as_str(),
        "FILESYSTEM_ERROR"
            | "STORAGE_ERROR"
            | "PUBLICATION_CLAIM_UNAVAILABLE"
            | "SOURCE_CHANGED"
            | "TARGET_CHANGED"
    ) {
        error.retryable = true;
    }
    error
}

pub(super) fn publication_bookkeeping(
    failure_message: &'static str,
    record: impl FnOnce() -> Result<()>,
) -> Result<()> {
    // The caller retains the owner guard outside the unwind boundary.
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(record))
        .map_err(|_| DomainError::new("WORKER_FAILED", failure_message))?
}

pub(super) fn create_admitted_mixed_workspace(
    destination: &files::DirectoryStamp,
    scratch: &Path,
    admit: impl FnOnce() -> Result<()>,
) -> Result<files::DirectoryStamp> {
    destination.revalidate()?;
    admit()?;
    let path = nw_platform::security::private_directory(scratch)?;
    destination.revalidate()?;
    files::DirectoryStamp::capture_resolved(&path)
}

fn publication_parent(path: &Path) -> Result<files::DirectoryStamp> {
    let parent = path
        .parent()
        .filter(|parent| parent.is_absolute())
        .ok_or_else(|| DomainError::new("INVALID_RECORD", "Media output parent is invalid"))?;
    match std::fs::symlink_metadata(parent) {
        Ok(metadata) if metadata.is_dir() => {}
        Ok(_) => {
            return Err(publication_unconfirmed(
                "Publication requires a direct output parent directory",
            ));
        }
        Err(error)
            if matches!(
                error.kind(),
                std::io::ErrorKind::NotFound | std::io::ErrorKind::NotADirectory
            ) =>
        {
            return Err(publication_unconfirmed(
                "The reviewed output parent is absent",
            ));
        }
        Err(error) => return Err(files::io_error(error)),
    }
    if std::fs::canonicalize(parent).map_err(files::io_error)? != parent {
        return Err(publication_unconfirmed(
            "The reviewed output parent resolves to a different path",
        ));
    }
    files::DirectoryStamp::capture_resolved(parent)
}

fn require_publication_file(path: &Path) -> Result<()> {
    match std::fs::symlink_metadata(path) {
        Ok(metadata) if metadata.is_file() => Ok(()),
        Ok(_) => Err(publication_unconfirmed(
            "Publication requires a direct regular file",
        )),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Err(publication_unconfirmed(
            "A retained publication file is absent",
        )),
        Err(error) => Err(files::io_error(error)),
    }
}

impl Service {
    fn recompile_media(
        &self,
        context: &Context,
        plan: &nw_domain::media::MediaPlanV1,
    ) -> Result<()> {
        let capture = &plan.payload.capture;
        let read = self.read_project(context, capture.project_id.as_str(), ObjectAction::Read)?;
        let actual = nw_domain::media::capture(
            &read,
            &nw_domain::media::RenderInput {
                sequence_id: capture.sequence_id.clone(),
                revision: capture.project_revision,
                range: capture.range,
                output: capture.output.clone(),
            },
        )?;
        let recompiled = nw_domain::media::compile(
            actual,
            plan.payload.tools.clone(),
            self.store.root_id(),
            &context.principal,
            &plan.payload.application_build,
            &plan.id,
            domain::exact(&plan.created_at)?,
        )?;
        // Recompute the complete graph from actual Store entities. Public SHA values are not authority.
        if value(&recompiled.payload)? != value(&plan.payload)? || recompiled.hash != plan.hash {
            return Err(DomainError::new(
                "INVALID_PLAN",
                "Reviewed media semantics differ from the authoritative project capture",
            ));
        }
        Ok(())
    }

    pub(super) fn submit_media(
        self: &Arc<Self>,
        context: Context,
        request: Request,
        cancellation: CancellationToken,
        guard: Option<std::sync::MutexGuard<'_, ()>>,
    ) -> Result<Response> {
        let input: commands::MediaSubmitInput = commands::parse(request.params.clone())?;
        if let nw_domain::media_execution::ReviewedMediaPlan::V2(plan) =
            domain::decode_reviewed_media_plan(&input.media_plan_json)?
        {
            drop(guard);
            return self.submit_mixed_media(
                context,
                request,
                input.media_plan_json,
                *plan,
                cancellation,
            );
        }
        let accepted = AcceptedMediaPayload::from_json(input.media_plan_json)?;
        let plan = accepted.plan()?;
        self.store.require_media_floor()?;
        if plan.creator != context.principal || plan.payload.root_id != self.store.root_id() {
            return Err(DomainError::new(
                "PERMISSION_DENIED",
                "Media review belongs to another creator or data root",
            ));
        }
        if !domain::review_current(&plan.created_at, &plan.expires_at, self.clock.now()?)? {
            return Err(DomainError::new(
                "PLAN_EXPIRED",
                "Media review expired before submission",
            ));
        }
        self.recompile_media(&context, &plan)?;
        let resources = MediaResourceReservation::estimate(&accepted)?;
        if domain::exact(&resources.estimated_memory_bytes)? > domain::MEDIA_RESERVATION_POOL_BYTES
        {
            return Err(DomainError::new(
                "RESOURCE_LIMIT",
                "Media estimate exceeds the fixed1GiB worker reservation",
            ));
        }
        let id = Uuid::new_v4().to_string();
        let parent = nw_platform::security::private_directory(&self.root.join("exports"))?;
        let output = parent.join(format!("media-{id}.mkv"));
        self.path(&context, &output, true)?;
        let parent_stamp = files::DirectoryStamp::capture_resolved(&parent)?;
        let output_claim = MediaOutputClaim {
            artifact_id: domain::MEDIA_OUTPUT_ARTIFACT.into(),
            job_id: id.clone(),
            principal: context.principal.clone(),
            output: files::path_text(&output)?,
            parent: parent_stamp.object_identity()?,
        };
        drop(guard);
        #[cfg(test)]
        self.preflight_started();
        let prepared = (|| {
            self.store
                .require_media_space(&parent, domain::exact(&resources.scratch_bytes)?)?;
            let engine = self.engine()?;
            let tools =
                tokio::runtime::Handle::current().block_on(self.with_dispatch_launch_admission(
                    engine.qualify_media_compiler(cancellation.clone()),
                ))?;
            if tools != plan.payload.tools {
                return Err(DomainError::new(
                    "COMPONENT_CHANGED",
                    "Reviewed media components changed",
                ));
            }
            let build = files::identity(
                &std::env::current_exe().map_err(files::io_error)?,
                &cancellation,
            )?;
            if build.sha256 != plan.payload.application_build {
                return Err(DomainError::new(
                    "COMPONENT_CHANGED",
                    "Media review belongs to another application build",
                ));
            }
            parent_stamp.revalidate()?;
            Ok(())
        })();
        let acceptance = self.mutation.lock().map_err(|_| lock_error())?;
        if let Some(replay) =
            self.refresh_acceptance(&context, &request, &cancellation, &acceptance)?
        {
            return Ok(replay);
        }
        // Replay wins before delayed preflight errors, expiry or changed project revisions.
        prepared?;
        self.store.require_media_floor()?;
        self.recompile_media(&context, &plan)?;
        if !domain::review_current(&plan.created_at, &plan.expires_at, self.clock.now()?)? {
            return Err(DomainError::new(
                "PLAN_EXPIRED",
                "Media review expired during preflight",
            ));
        }
        self.path(&context, &output, true)?;
        parent_stamp.require_object(&output_claim.parent)?;
        files::revalidate_output(&output_claim.output)?;
        if self.pending.load(Ordering::Acquire) >= domain::MAX_QUEUE {
            return Err(DomainError::new(
                "RESOURCE_LIMIT",
                "Durable job queue budget reached",
            ));
        }
        let now = self.clock.now()?;
        let job = MediaJobV1 {
            envelope_version: 1,
            payload_kind: MediaJobKind::MediaJobV1,
            id: id.clone(),
            creator: context.principal.clone(),
            plan_id: plan.id,
            plan_hash: plan.hash,
            payload_sha256: accepted.raw_sha256.clone(),
            revision: "0".into(),
            accepted_at: now.to_string(),
            queue_ticket: format!("{now:020}/{id}"),
            state: MediaJobState::Queued,
            output: output_claim,
            resources,
            stages: [
                domain::MEDIA_RENDER_STAGE,
                domain::MEDIA_VERIFY_STAGE,
                domain::MEDIA_PUBLISH_STAGE,
            ]
            .into_iter()
            .map(|id| MediaStage {
                id: id.into(),
                state: MediaJobState::Queued,
                invocations: Vec::new(),
            })
            .collect(),
            artifact: MediaArtifact {
                id: domain::MEDIA_OUTPUT_ARTIFACT.into(),
                state: MediaArtifactState::Planned,
                identity: None,
                verification: None,
            },
            owned_staging: None,
            progress: None,
            error: None,
        };
        let policy = self.policy(&context)?;
        let authorization = ExecutionAuthorization {
            principal: context.principal.clone(),
            profile: context.profile,
            revision: policy.as_ref().map_or(0, |profile| profile.revision),
        };
        let response = {
            let _admission = self.fresh_execution_admission()?;
            self.store.accept_media_with_clock(
                &request,
                &job,
                &accepted,
                &authorization,
                &cancellation,
                || self.clock.now(),
            )?
        };
        if let Err(error) = self.schedule(id) {
            tracing::error!(code=%error.code, "Media acceptance is durable; restart resumes its immutable queued payload");
        }
        Ok(response)
    }

    pub(super) fn media_job_view(&self, job: &MediaJobV1) -> Value {
        json!({
            "envelope_version":1,"payload_kind":"media_job_v1","id":job.id,"state":job.state,
            "revision":job.revision,"plan_id":job.plan_id,"plan_hash":job.plan_hash,
            "payload_sha256":job.payload_sha256,"resources":job.resources,"progress":job.progress,
            "stages":job.stages.iter().map(|stage| json!({"id":stage.id,"state":stage.state,
                "invocations":stage.invocations.iter().map(|call| json!({"executable_sha256":call.executable_sha256,"argument_count":call.argv.len()})).collect::<Vec<_>>()
            })).collect::<Vec<_>>(),
            "artifact":{"id":format!("media-{}-output",job.id),"state":job.artifact.state,
                "bytes":job.artifact.identity.as_ref().map(|v|&v.bytes),"sha256":job.artifact.identity.as_ref().map(|v|&v.sha256),
                "verification":job.artifact.verification},
            "error":job.error.as_ref().map(|error| json!({"code":error.code,"retryable":error.retryable}))
        })
    }

    fn validate_media_job_paths(&self, job: &MediaJobV1) -> Result<files::DirectoryStamp> {
        self.store.media_execution_allowed(&job.id)?;
        let parent = Path::new(&job.output.output)
            .parent()
            .ok_or_else(|| DomainError::new("TARGET_CHANGED", "Media output parent missing"))?;
        if parent != self.root.join("exports")
            || Path::new(&job.output.output)
                .file_name()
                .and_then(|n| n.to_str())
                != Some(format!("media-{}.mkv", job.id).as_str())
        {
            return Err(DomainError::new(
                "TARGET_CHANGED",
                "Media output escaped its accepted managed destination",
            ));
        }
        let stamp = files::DirectoryStamp::capture_resolved(parent)?;
        stamp.require_object(&job.output.parent)?;
        Ok(stamp)
    }

    pub(super) async fn run_media_job(
        self: &Arc<Self>,
        id: &str,
        token: CancellationToken,
    ) -> Result<MediaDispatch> {
        let service = self.clone();
        let job_id = id.to_owned();
        let started = tokio::task::spawn_blocking(move || -> Result<_> {
            let _guard = service.mutation.lock().map_err(|_| lock_error())?;
            if service.require_fresh_execution().is_err() {
                return Ok(ControlFlow::Break(MediaDispatch::Deferred));
            }
            let prepared = (|| {
                #[cfg(test)]
                service.dispatch_fault(super::scheduler::FAIL_MEDIA_V1_START_READ)?;
                let StoredJob::MediaV1(job) = service.store.inspect_execution(&job_id)? else {
                    return Err(DomainError::new("INVALID_RECORD", "Expected media job"));
                };
                if job.state.terminal() {
                    return Ok(None);
                }
                service.validate_media_job_paths(&job)?;
                service.store.require_media_space(
                    Path::new(&job.output.output)
                        .parent()
                        .expect("validated parent"),
                    domain::exact(&job.resources.scratch_bytes)?,
                )?;
                let payload = service.store.accepted_media_payload(&job_id)?;
                Ok(Some(payload.plan()?))
            })();
            let Ok(_admission) = service.fresh_execution_admission() else {
                return Ok(ControlFlow::Break(MediaDispatch::Deferred));
            };
            let plan = match prepared {
                Ok(Some(plan)) => plan,
                Ok(None) => return Ok(ControlFlow::Break(MediaDispatch::Completed)),
                Err(error) if error.code == "STORAGE_ERROR" => {
                    return Ok(ControlFlow::Break(MediaDispatch::RetryRead(error)));
                }
                Err(error) => return Err(error),
            };
            let job = service.store.update_media_job(&job_id, |job| {
                if job.state != MediaJobState::Queued {
                    return Err(DomainError::new(
                        "STALE_JOB_STATE",
                        "Media job is not queued",
                    ));
                }
                job.state = MediaJobState::Preparing;
                job.stages[0].state = MediaJobState::Preparing;
                Ok(())
            })?;
            Ok(ControlFlow::Continue((job, plan)))
        })
        .await
        .map_err(|error| DomainError::new("WORKER_FAILED", error.to_string()))??;
        let (job, plan) = match started {
            ControlFlow::Continue(work) => work,
            ControlFlow::Break(outcome) => return Ok(outcome),
        };
        let weak = Arc::downgrade(self);
        let observer: nw_engine::MediaObserver = Arc::new(move |event| {
            let weak = weak.clone();
            Box::pin(async move {
                let service = weak
                    .upgrade()
                    .ok_or_else(|| DomainError::new("OWNER_STOPPING", "Media owner stopped"))?;
                tokio::task::spawn_blocking(move || service.media_execution_event(event))
                    .await
                    .map_err(|error| DomainError::new("WORKER_FAILED", error.to_string()))?
            })
        });
        self.engine()?
            .execute_media_observed(nw_engine::MediaExecutionRequest {
                plan: &plan,
                job_id: id,
                output: Path::new(&job.output.output),
                expected_parent: &job.output.parent,
                maximum_output_bytes: domain::exact(&job.resources.maximum_output_bytes)?,
                cancel: token,
                observer,
            })
            .await
            .map(|_| MediaDispatch::Completed)
    }

    fn media_execution_event(&self, event: MediaExecutionEvent) -> Result<()> {
        let _guard = self.mutation.lock().map_err(|_| lock_error())?;
        let StoredJob::MediaV1(current) = self.store.inspect_execution(&event.job_id)? else {
            return Err(DomainError::new(
                "INVALID_RECORD",
                "Media observer addressed a legacy job",
            ));
        };
        let stage = [
            domain::MEDIA_RENDER_STAGE,
            domain::MEDIA_VERIFY_STAGE,
            domain::MEDIA_PUBLISH_STAGE,
        ]
        .iter()
        .position(|id| *id == event.stage_id)
        .ok_or_else(|| DomainError::new("INVALID_JOB_TRANSITION", "Unknown media stage"))?;
        if event.artifact_id != domain::MEDIA_OUTPUT_ARTIFACT || current.state.terminal() {
            return Err(DomainError::new(
                "INVALID_JOB_TRANSITION",
                "Media event identity/state differs",
            ));
        }
        if !matches!(event.fact, MediaExecutionFact::Published { .. }) {
            self.validate_media_job_paths(&current)?;
            if current.state == MediaJobState::Cancelling {
                return Err(DomainError::new(
                    "CANCELLED",
                    "Media cancellation committed before this event",
                ));
            }
        }
        match event.fact {
            MediaExecutionFact::Fence(publication) => {
                if stage != 2 || publication.job_id != current.id {
                    return Err(DomainError::new(
                        "INVALID_JOB_TRANSITION",
                        "Media fence identity differs",
                    ));
                }
                self.store.publication_fence(&publication)?;
            }
            MediaExecutionFact::Published {
                identity,
                verification,
            } => {
                if stage != 2 {
                    return Err(DomainError::new(
                        "INVALID_JOB_TRANSITION",
                        "Publication used another stage",
                    ));
                }
                publication_bookkeeping("Media publication bookkeeping did not complete", || {
                    self.store
                        .media_published(&current.id, identity, verification)
                        .map(|_| ())
                })?;
            }
            fact => {
                let accepted = self.store.accepted_media_payload(&current.id)?.plan()?;
                self.store.update_media_job(&current.id, |job| {
                    match fact {
                        MediaExecutionFact::StagingIntent(intent) => {
                            if stage != 0
                                || job.state != MediaJobState::Preparing
                                || job.owned_staging.is_some()
                                || intent.job_id != job.id
                                || Path::new(&intent.directory).parent()
                                    != Path::new(&job.output.output).parent()
                                || Path::new(&intent.payload).parent()
                                    != Some(Path::new(&intent.directory))
                                || !Path::new(&intent.directory)
                                    .file_name()
                                    .and_then(|n| n.to_str())
                                    .and_then(|n| n.strip_prefix(".numera-job-"))
                                    .is_some_and(|n| Uuid::parse_str(n).is_ok())
                                || Path::new(&intent.payload)
                                    .file_name()
                                    .and_then(|n| n.to_str())
                                    != Some("payload.mkv")
                            {
                                return Err(DomainError::new(
                                    "INVALID_JOB_TRANSITION",
                                    "Media staging escaped its accepted owner",
                                ));
                            }
                            job.owned_staging = Some(intent);
                            job.artifact.state = MediaArtifactState::Staged;
                        }
                        MediaExecutionFact::Prepared {
                            executable_sha256,
                            argv,
                        } => {
                            if stage > 1
                                || job.stages[stage].invocations.len() >= domain::MAX_INVOCATIONS
                                || argv.is_empty()
                                || argv.len() > 256
                                || argv.iter().map(String::len).sum::<usize>() > 128 * 1024
                                || ![
                                    &accepted.payload.tools.ffmpeg.sha256,
                                    &accepted.payload.tools.ffprobe.sha256,
                                ]
                                .contains(&&executable_sha256)
                                || (stage == 0
                                    && !matches!(
                                        job.state,
                                        MediaJobState::Preparing | MediaJobState::Running
                                    ))
                                || (stage == 1 && job.state != MediaJobState::Verifying)
                            {
                                return Err(DomainError::new(
                                    "INVALID_JOB_TRANSITION",
                                    "Media invocation escaped its accepted stage/component budget",
                                ));
                            }
                            job.stages[stage].invocations.push(MediaInvocation {
                                executable_sha256,
                                argv,
                            });
                        }
                        MediaExecutionFact::Running => {
                            if stage != 0
                                || job.state != MediaJobState::Preparing
                                || job.stages[0].invocations.is_empty()
                            {
                                return Err(DomainError::new(
                                    "INVALID_JOB_TRANSITION",
                                    "Running media requires its prepared render",
                                ));
                            }
                            job.state = MediaJobState::Running;
                            job.stages[0].state = MediaJobState::Running;
                        }
                        MediaExecutionFact::Verifying => {
                            if stage != 1 || job.state != MediaJobState::Running {
                                return Err(DomainError::new(
                                    "INVALID_JOB_TRANSITION",
                                    "Media verification requires completed render",
                                ));
                            }
                            job.state = MediaJobState::Verifying;
                            job.stages[0].state = MediaJobState::Succeeded;
                            job.stages[1].state = MediaJobState::Verifying;
                        }
                        MediaExecutionFact::Progress(progress) => {
                            progress.validate()?;
                            if stage != 0 || job.state != MediaJobState::Running {
                                return Err(DomainError::new(
                                    "INVALID_JOB_TRANSITION",
                                    "Media progress requires running render",
                                ));
                            }
                            job.progress = Some(progress);
                        }
                        MediaExecutionFact::Fence(_) | MediaExecutionFact::Published { .. } => {
                            unreachable!("handled transactionally above")
                        }
                    }
                    Ok(())
                })?;
            }
        }
        let _ = self.events.send(event.job_id);
        Ok(())
    }

    pub(super) async fn record_mixed_publication(
        self: Arc<Self>,
        record: impl FnOnce(&Self) -> Result<()> + Send + 'static,
    ) -> Result<()> {
        const FAILURE: &str = "Mixed publication bookkeeping did not complete";
        tokio::task::spawn_blocking(move || {
            let _guard = self.mutation.lock().map_err(|_| lock_error())?;
            publication_bookkeeping(FAILURE, || record(&self))
        })
        .await
        .map_err(|_| DomainError::new("WORKER_FAILED", FAILURE))?
    }

    /// Confirm the retained output before invoking completion under the destination claim.
    /// The callback's result stays separate from errors that prevented confirmation.
    pub(super) fn confirmed_media_publication(
        &self,
        id: &str,
        output: &str,
        object: &nw_domain::records::NativeObjectIdentity,
        finish: impl FnOnce(nw_domain::records::FileIdentity, String) -> Result<()>,
    ) -> Result<Result<()>> {
        let path = Path::new(output);
        let parent = publication_parent(path)?;
        if parent.object_identity()? != *object {
            return Err(publication_unconfirmed(
                "The reviewed output parent was replaced",
            ));
        }
        let destination = nw_platform::claims::Destination::reviewed(path, object)?;
        let claims = nw_platform::claims::DestinationClaims::try_acquire(vec![destination])?;
        let publication: Publication = self
            .store
            .get(&format!("publication/{id}/output"))?
            .ok_or_else(DomainError::object_not_found)?;
        if publication.published {
            return Err(DomainError::new(
                "INVALID_RECORD",
                "Retained publication is already marked complete",
            ));
        }
        if publication.job_id != id || publication.output != output {
            return Err(publication_unconfirmed(
                "Media output differs from the durable fence",
            ));
        }
        let proof = Path::new(&publication.proof);
        require_publication_file(proof)?;
        require_publication_file(path)?;
        let resolved = std::fs::canonicalize(proof).map_err(files::io_error)?;
        if resolved != proof {
            if std::fs::canonicalize(proof).map_err(files::io_error)? != resolved {
                return Err(DomainError::new(
                    "SOURCE_CHANGED",
                    "The retained proof changed during path inspection",
                ));
            }
            return Err(publication_unconfirmed(
                "The retained proof resolves to a different path",
            ));
        }
        let proof = files::SourceStamp::capture_resolved(proof)?;
        let target = files::SourceStamp::capture_resolved(path)?;
        let expected = domain::exact(&publication.identity.bytes)?;
        if proof.object_identity()? != target.object_identity()? || target.byte_len()? != expected {
            return Err(publication_unconfirmed(
                "Media output is not the retained verified object",
            ));
        }
        let actual = target.identity_with_limit(&CancellationToken::new(), expected)?;
        if actual != publication.identity {
            return Err(publication_unconfirmed(
                "Media output bytes differ from the durable fence",
            ));
        }
        proof.revalidate()?;
        target.revalidate()?;
        claims.revalidate()?;
        parent.revalidate()?;
        Ok(finish(actual, publication.verified))
    }

    pub(super) fn reconcile_media(&self, job: &MediaJobV1) -> Result<()> {
        let confirmation = self.confirmed_media_publication(
            &job.id,
            &job.output.output,
            &job.output.parent,
            |actual, verification| {
                self.store.media_published(&job.id, actual, verification)?;
                Ok(())
            },
        );
        match confirmation {
            Ok(completion) => completion,
            Err(error) if error.code == "PUBLICATION_UNCONFIRMED" => self
                .store
                .update_media_job(&job.id, |job| {
                    job.state = MediaJobState::Interrupted;
                    job.error = Some(error);
                    Ok(())
                })
                .map(|_| ()),
            Err(error) => Err(error),
        }
        .map_err(defer_publication_recovery)
    }
}

#[cfg(test)]
#[path = "media_jobs_segment_folders_tests.rs"]
mod media_jobs_segment_folders_tests;
