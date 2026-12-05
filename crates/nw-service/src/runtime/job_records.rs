//! Persist native job observations, reconciliation and restart recovery.
use super::*;

impl Service {
    pub(super) fn validate_job_paths(&self, job: &Job) -> Result<()> {
        let authorization: ExecutionAuthorization = self
            .store
            .get(&named("job-auth", &job.id)?)?
            .ok_or_else(|| {
            DomainError::new(
                "PERMISSION_DENIED",
                "Durable execution authority is missing",
            )
        })?;
        let context = Context {
            principal: authorization.principal,
            profile: authorization.profile,
        };
        self.guard_nvidia_submission(&context, &job.plan)?;
        self.admit_execution_limits(
            &context,
            &job.plan.execution_limits.clone().unwrap_or_default(),
        )?;
        self.plan_source_path(&context, &job.plan)?;
        self.path(&context, Path::new(&job.plan.output), true)?;
        files::revalidate_output(&job.plan.output)?;
        nw_engine::output_parent_stamp(&job.plan)?.revalidate()?;
        Ok(())
    }
    pub(super) fn execution_event(&self, id: &str, event: ExecutionEvent) -> Result<()> {
        let _guard = self.mutation.lock().map_err(|_| lock_error())?;
        match event {
            ExecutionEvent::NativeNvidiaClosed(closure) => {
                // This records settled resources even after cancellation or
                // revoked authority. It grants no execution or publication right.
                self.store.update_job(id, |job| {
                    if closure.job_id != job.id
                        || closure.plan_sha256 != job.plan.hash
                        || job.state != JobState::Running
                        || nvidia::required_device(&job.plan).is_none()
                        || job.plan.nvidia_binding.is_none()
                        || job.owned_staging.is_none()
                        || job.native_nvidia_closure.is_some()
                        || closure.active_processes != 0
                        || !closure.outputs_joined
                        || !closure.coordinator_joined
                        || !closure.reservation_released
                    {
                        return Err(DomainError::new(
                            "INVALID_JOB_TRANSITION",
                            "Native NVIDIA closure does not match the active owned attempt",
                        ));
                    }
                    job.native_nvidia_closure = Some(closure);
                    Ok(())
                })?;
            }
            ExecutionEvent::RemuxProgress(progress) => {
                self.store.execution_allowed(id)?;
                progress.validate()?;
                let job = self.store.inspect_job(id)?;
                self.validate_job_paths(&job)?;
                if !matches!(
                    job.plan.resolution.action,
                    nw_domain::mux::CleanAction::Remux
                ) || job.state != JobState::Running
                {
                    return Err(DomainError::new(
                        "INVALID_PROGRESS",
                        "Remux progress requires an active reviewed remux stage",
                    ));
                }
                self.store.update_job(id, |job| {
                    if job
                        .remux_progress
                        .as_ref()
                        .is_some_and(|previous| previous.process_progress_ended)
                    {
                        return Err(DomainError::new(
                            "INVALID_PROGRESS",
                            "Final process progress cannot be rewritten",
                        ));
                    }
                    job.remux_progress = Some(progress);
                    Ok(())
                })?;
            }
            ExecutionEvent::Progress(progress) => {
                self.store.execution_allowed(id)?;
                progress.validate()?;
                let job = self.store.inspect_job(id)?;
                self.validate_job_paths(&job)?;
                if !matches!(
                    job.plan.resolution.action,
                    nw_domain::mux::CleanAction::CopyUnchanged
                ) || progress.total_bytes != job.plan.source.identity.bytes
                    || !matches!(job.state, JobState::Running | JobState::Verifying)
                {
                    return Err(DomainError::new(
                        "INVALID_PROGRESS",
                        "Stage progress does not match the active reviewed job",
                    ));
                }
                self.store.update_job(id, |job| {
                    if let Some(previous) = &job.progress {
                        let order = |stage| match stage {
                            nw_domain::execution::ProgressStage::CopyBytes => 0,
                            nw_domain::execution::ProgressStage::VerifyStagingBytes => 1,
                            nw_domain::execution::ProgressStage::VerifySourceBytes => 2,
                        };
                        if order(progress.stage) < order(previous.stage)
                            || (progress.stage == previous.stage
                                && progress.completed_bytes.parse::<u64>().unwrap_or(0)
                                    < previous.completed_bytes.parse::<u64>().unwrap_or(0))
                        {
                            return Err(DomainError::new(
                                "INVALID_PROGRESS",
                                "Stage progress cannot move backwards",
                            ));
                        }
                    }
                    job.progress = Some(progress);
                    Ok(())
                })?;
            }
            ExecutionEvent::StagingIntent(intent) => {
                self.store.execution_allowed(id)?;
                if intent.job_id != id {
                    return Err(DomainError::new(
                        "INVALID_JOB_TRANSITION",
                        "Staging intent must match its accepted job",
                    ));
                }
                self.store.update_job(id, |job| {
                    if job.owned_staging.is_some() {
                        return Err(DomainError::new(
                            "INVALID_JOB_TRANSITION",
                            "An accepted attempt already has staging intent",
                        ));
                    }
                    job.owned_staging = Some(intent);
                    Ok(())
                })?;
            }
            ExecutionEvent::Prepared(argv) => {
                self.store.execution_allowed(id)?;
                self.validate_job_paths(&self.store.inspect_job(id)?)?;
                self.store.update_job(id, |job| {
                    if job.prepared_stages.len() >= 32 {
                        return Err(DomainError::new(
                            "RESOURCE_LIMIT",
                            "Job prepared-stage budget reached",
                        ));
                    }
                    if job.prepared_argv.is_none() {
                        job.prepared_argv = Some(argv.clone());
                    }
                    job.prepared_stages.push(argv);
                    Ok(())
                })?;
            }
            ExecutionEvent::Verifying => {
                self.store.execution_allowed(id)?;
                self.require_settled_nvidia_encode(&self.store.inspect_job(id)?)?;
                self.store
                    .transition_job(id, JobState::Running, JobState::Verifying)?;
            }
            ExecutionEvent::Fence(publication) => {
                let job = self.store.inspect_job(id)?;
                self.validate_job_paths(&job)?;
                self.require_settled_nvidia_encode(&job)?;
                self.store.publication_fence(&publication)?;
            }
            ExecutionEvent::Published(artifact, verification) => {
                self.store.published(id, artifact, verification)?;
            }
            ExecutionEvent::FileTimes(outcome) => {
                self.store.execution_allowed(id)?;
                let job = self.store.inspect_job(id)?;
                let expected = job.plan.file_times.as_ref().ok_or_else(|| {
                    DomainError::new(
                        "INVALID_JOB_TRANSITION",
                        "Legacy plan has no file timestamp assertion",
                    )
                })?;
                if job.state != JobState::Verifying
                    || expected.request() != outcome.policy
                    || outcome.warnings.len() > 4
                    || serde_json::to_vec(&outcome).map_err(files::io_error)?.len() > 16 * 1024
                {
                    return Err(DomainError::new(
                        "INVALID_JOB_TRANSITION",
                        "File timestamp fact exceeds its verified stage contract",
                    ));
                }
                if let nw_domain::file_times::FileTimePlan::RequireReviewed { times } = expected
                    && (outcome.desired.as_ref() != Some(times)
                        || outcome.observed.as_ref() != Some(times)
                        || outcome.preserved != Some(true)
                        || !outcome.warnings.is_empty())
                {
                    return Err(DomainError::new(
                        "INVALID_JOB_TRANSITION",
                        "Required file timestamp assertion did not succeed",
                    ));
                }
                self.store.update_job(id, |job| {
                    if job.file_times.is_some() {
                        return Err(DomainError::new(
                            "INVALID_JOB_TRANSITION",
                            "File timestamp facts are immutable",
                        ));
                    }
                    job.file_times = Some(outcome);
                    Ok(())
                })?;
            }
        }
        let _ = self.events.send(id.into());
        Ok(())
    }
    pub(super) fn reconcile(&self, job: &Job) -> Result<()> {
        if self.recover_nvidia_reservation(job) {
            return Ok(());
        }
        if let Err(error) = self.require_settled_nvidia_encode(job) {
            self.store.update_job(&job.id, |job| {
                job.state = JobState::Interrupted;
                job.error = Some(error);
                Ok(())
            })?;
            return Ok(());
        }
        let parent = match nw_engine::output_parent_stamp(&job.plan) {
            Ok(parent) => parent,
            Err(error) => {
                self.store.update_job(&job.id, |job| {
                    job.state = JobState::Interrupted;
                    job.error = Some(error);
                    Ok(())
                })?;
                return Ok(());
            }
        };
        parent.revalidate()?;
        let destination = nw_platform::claims::Destination::reviewed(
            Path::new(&job.plan.output),
            &parent.object_identity()?,
        )?;
        let claims = nw_platform::claims::DestinationClaims::try_acquire(vec![destination])?;
        let publication: Option<Publication> = self.store.get(&named("publication", &job.id)?)?;
        if let Some(publication) = publication
            && Path::new(&publication.output)
                .try_exists()
                .map_err(files::io_error)?
            && Path::new(&publication.proof)
                .try_exists()
                .map_err(files::io_error)?
            && files::same_object(
                Path::new(&publication.proof),
                Path::new(&publication.output),
            )?
        {
            let actual =
                files::identity(Path::new(&publication.output), &CancellationToken::new())?;
            if actual.sha256 == publication.identity.sha256
                && actual.bytes == publication.identity.bytes
            {
                claims.revalidate()?;
                parent.revalidate()?;
                self.store
                    .published(&job.id, actual, publication.verified)?;
                return Ok(());
            }
        }
        self.store.update_job(&job.id, |job| { job.state = JobState::Interrupted; job.error = Some(DomainError::new("PUBLICATION_UNCONFIRMED", "Owned hard-link identity and verified bytes did not prove publication; unrelated outputs were preserved")); Ok(()) })?;
        Ok(())
    }
    pub(super) fn recover(&self) -> Result<bool> {
        let mut queued = false;
        self.store.visit_executions(|execution| {
            queued |= execution.queued();
            match execution {
                nw_domain::media_execution::StoredJob::Legacy(job) => {
                    if self.recover_nvidia_reservation(&job) {
                        return Ok(());
                    }
                    if job.state == JobState::Publishing {
                        self.reconcile(&job)?;
                    } else if !job.state.terminal() && job.state != JobState::Queued {
                        self.store.update_job(&job.id, |job| {
                            job.state = JobState::Interrupted;
                            job.error = Some(DomainError::new("OWNER_INTERRUPTED", "Owner stopped during execution; no PID was reused and no filename was assumed to be an artifact"));
                            Ok(())
                        })?;
                    }
                }
                nw_domain::media_execution::StoredJob::MediaV1(job) => {
                    use nw_domain::media_execution::MediaJobState;
                    if job.error.as_ref().is_some_and(scheduler::process_lifetime_uncertain) {
                        self.quarantine_execution();
                    } else if job.state == MediaJobState::Publishing {
                        self.reconcile_media(&job)?;
                    } else if !job.state.terminal() && job.state != MediaJobState::Queued {
                        let uncertain = job.stages.iter().any(|stage| !stage.invocations.is_empty());
                        if uncertain {
                            self.quarantine_execution();
                        }
                        self.store.update_media_job(&job.id, |job| {
                            job.state = MediaJobState::Interrupted;
                            job.error = Some(if uncertain {
                                DomainError::new("TREE_TERMINATION_UNCERTAIN", "Owner stopped after a media invocation without retained confirmation of process reap")
                            } else {
                                DomainError::new("OWNER_INTERRUPTED", "Owner stopped before a media invocation was launched")
                            });
                            Ok(())
                        })?;
                    }
                }
                nw_domain::media_execution::StoredJob::MediaV2(job) => self.recover_mixed_job(&job)?,
            }
            Ok(())
        })?;
        Ok(queued)
    }
}
