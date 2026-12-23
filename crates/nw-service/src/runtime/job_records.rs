//! Persist native job observations, reconciliation and restart recovery.
use super::*;
use nw_domain::{
    file_times::{FileTimeOutcome, FileTimePlan, FileTimesSnapshot},
    records::FileIdentity,
};

#[cfg(test)]
pub(super) const FAIL_REVIEWED_REPLACEMENT_VERIFICATION: u64 = 2048;

fn reviewed_times_match(times: &FileTimesSnapshot, outcome: &FileTimeOutcome) -> bool {
    outcome.policy == nw_domain::file_times::FileTimeRequest::RequireReviewed
        && outcome.desired.as_ref() == Some(times)
        && outcome.observed.as_ref() == Some(times)
        && outcome.preserved == Some(true)
        && outcome.warnings.is_empty()
}

fn require_reviewed_time_fact(job: &Job) -> Result<()> {
    if let Some(FileTimePlan::RequireReviewed { times }) = &job.plan.file_times
        && !job
            .file_times
            .as_ref()
            .is_some_and(|outcome| reviewed_times_match(times, outcome))
    {
        return Err(DomainError::new(
            "FILE_TIMES_UNCONFIRMED",
            "The reviewed file times have no durable publication observation",
        ));
    }
    Ok(())
}

fn reviewed_staging_path<'a>(job: &'a Job, publication: &Publication) -> Result<&'a Path> {
    let unconfirmed = || {
        DomainError::new(
            "PUBLICATION_UNCONFIRMED",
            "Replacement journal differs from the reviewed job",
        )
    };
    let intent = job.owned_staging.as_ref().ok_or_else(unconfirmed)?;
    let staging = Path::new(&intent.directory);
    let output = Path::new(&job.plan.output);
    let proof = Path::new(&publication.proof);
    let private_name = |path: &Path, prefix: &str| {
        path.file_name()
            .and_then(|name| name.to_str())
            .and_then(|name| name.strip_prefix(prefix))
            .is_some_and(|id| Uuid::parse_str(id).is_ok())
    };
    if publication.published
        || publication.read_purpose_version != 1
        || publication.job_id != job.id
        || intent.job_id != job.id
        || publication.output != job.plan.output
        || publication.identity.path != job.plan.output
        || publication.verified.is_empty()
        || staging.parent() != output.parent()
        || !private_name(staging, ".numera-job-")
        || proof.parent() != Some(staging)
        || !private_name(proof, ".numera-proof-")
    {
        return Err(unconfirmed());
    }
    Ok(staging)
}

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
        self.plan_output_path(&context, &job.plan)?;
        nw_engine::output_parent_stamp(&job.plan)?.revalidate()?;
        Ok(())
    }
    fn require_publication_ready(&self, id: &str, publication: &Publication) -> Result<()> {
        let job = self.store.inspect_job(id)?;
        self.validate_job_paths(&job)?;
        self.require_settled_nvidia_encode(&job)?;
        nvidia::require_verified_mirror_publication(&job)?;
        if job.plan.reviewed_output_replacement().is_some() {
            reviewed_staging_path(&job, publication)?;
        }
        Ok(())
    }

    pub(super) fn commit_reviewed_replacement_fence(
        &self,
        id: &str,
        publication: &Publication,
        plan_sha256: &str,
        target: &nw_domain::plans::ReviewedReplacement,
    ) -> Result<nw_store::ReviewedReplacementFence> {
        let _guard = self.mutation.lock().map_err(|_| lock_error())?;
        self.require_publication_ready(id, publication)?;
        self.store
            .reviewed_replacement_fence(publication, plan_sha256, target)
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
                self.require_publication_ready(id, &publication)?;
                self.store.publication_fence(&publication)?;
            }
            ExecutionEvent::Published(artifact, verification) => {
                require_reviewed_time_fact(&self.store.inspect_job(id)?)?;
                self.store.published(id, artifact, verification)?;
            }
            ExecutionEvent::FileTimes { artifact, outcome } => {
                self.record_published_file_times(id, &artifact, outcome)?;
            }
        }
        let _ = self.events.send(id.into());
        Ok(())
    }
    fn record_published_file_times(
        &self,
        id: &str,
        artifact: &FileIdentity,
        outcome: FileTimeOutcome,
    ) -> Result<()> {
        let invalid = || {
            DomainError::new(
                "INVALID_JOB_TRANSITION",
                "File timestamp fact does not match its fenced publication stage",
            )
        };
        let job = self.store.inspect_job(id)?;
        let expected = job.plan.file_times.as_ref().ok_or_else(invalid)?;
        let journal: Publication = self
            .store
            .get(&named("publication", id)?)?
            .ok_or_else(invalid)?;
        reviewed_staging_path(&job, &journal).map_err(|_| invalid())?;
        let intent = job.owned_staging.as_ref().ok_or_else(invalid)?;
        let stages = &job.prepared_stages;
        let matched = nw_domain::file_times::strip_verified_metadata_stage(
            stages,
            Some(expected),
            Some(&intent.payload),
        )
        .is_some_and(|before| {
            before.len() + usize::from(!matches!(expected, FileTimePlan::New)) == stages.len()
        });
        if job.state != JobState::Publishing
            || job.id != id
            || &journal.identity != artifact
            || !matched
            || expected.request() != outcome.policy
            || outcome.warnings.len() > 4
            || serde_json::to_vec(&outcome).map_err(files::io_error)?.len() > 16 * 1024
        {
            return Err(invalid());
        }
        if let FileTimePlan::RequireReviewed { times } = expected
            && !reviewed_times_match(times, &outcome)
        {
            return Err(invalid());
        }
        self.store.update_job(id, |current| {
            if current.state != JobState::Publishing
                || current.plan.hash != job.plan.hash
                || current.file_times.is_some()
            {
                return Err(invalid());
            }
            current.file_times = Some(outcome);
            Ok(())
        })?;
        Ok(())
    }

    fn record_recovered_publication(
        &self,
        job: &Job,
        artifact: FileIdentity,
        verification: String,
    ) -> Result<()> {
        if let Err(error) = require_reviewed_time_fact(job) {
            // The existing link remains owned, while a missing receipt cannot prove
            // the reviewed timestamp assertion that preceded the link.
            self.store.update_job(&job.id, |current| {
                if current.state != JobState::Publishing
                    || current.plan.hash != job.plan.hash
                    || require_reviewed_time_fact(current).is_ok()
                {
                    return Err(DomainError::new(
                        "STALE_JOB_STATE",
                        "Required timestamp recovery no longer matches the publishing job",
                    ));
                }
                current.state = JobState::Interrupted;
                current.error = Some(error);
                Ok(())
            })?;
        } else {
            self.store.published(&job.id, artifact, verification)?;
        }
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
        let replacement = job.plan.reviewed_output_replacement();
        let parent = match nw_engine::output_parent_stamp(&job.plan) {
            Ok(parent) => parent,
            Err(error) if replacement.is_some() => {
                return self.defer_replacement_recovery(job, "parent", error);
            }
            Err(error) => {
                self.store.update_job(&job.id, |job| {
                    job.state = JobState::Interrupted;
                    job.error = Some(error);
                    Ok(())
                })?;
                return Ok(());
            }
        };
        let claims = (|| {
            parent.revalidate()?;
            let destination = nw_platform::claims::Destination::reviewed(
                Path::new(&job.plan.output),
                &parent.object_identity()?,
            )?;
            nw_platform::claims::DestinationClaims::try_acquire(vec![destination])
        })();
        let claims = match claims {
            Ok(claims) => claims,
            Err(error) if replacement.is_some() => {
                return self.defer_replacement_recovery(job, "claims", error);
            }
            Err(error) => return Err(error),
        };
        let publication: Option<Publication> = self.store.get(&named("publication", &job.id)?)?;
        if let Some(target) = replacement {
            let Some(publication) = &publication else {
                let error =
                    DomainError::new("PUBLICATION_UNCONFIRMED", "Replacement fence is missing");
                return self.defer_replacement_recovery(job, "no_pub", error);
            };
            return self.reconcile_reviewed_output(job, target, publication, &parent, &claims);
        }
        if let Some(publication) = publication
            && publication.output == job.plan.output
            && Path::new(&publication.output)
                .try_exists()
                .map_err(files::io_error)?
        {
            let verify = (|| -> Result<_> {
                let proof = Path::new(&publication.proof);
                if !proof.try_exists().map_err(files::io_error)? {
                    return Ok(None);
                }
                let output_name = Path::new(&publication.output).file_name().ok_or_else(|| {
                    DomainError::new("PUBLICATION_UNCONFIRMED", "Legacy output name is missing")
                })?;
                let output = parent.open_child_source(output_name)?;
                let proof = files::SourceStamp::capture_resolved(proof)?;
                if output.object_identity()? != proof.object_identity()? {
                    output.revalidate()?;
                    proof.revalidate()?;
                    return Ok(None);
                }
                #[cfg(test)]
                self.preflight_started();
                let actual = output.identity_with_limit(&CancellationToken::new(), u64::MAX)?;
                if actual.sha256 != publication.identity.sha256
                    || actual.bytes != publication.identity.bytes
                {
                    return Ok(None);
                }
                #[cfg(unix)]
                nw_platform::publication::confirm_publication_parent_durability(&parent)?;
                claims.revalidate()?;
                parent.revalidate()?;
                output.revalidate()?;
                proof.revalidate()?;
                Ok(Some((actual, output, proof)))
            })();
            match verify {
                Ok(Some((actual, output, proof))) => {
                    self.record_recovered_publication(job, actual, publication.verified)?;
                    drop((output, proof));
                    return Ok(());
                }
                Err(error)
                    if error.code == "PUBLICATION_DURABILITY_UNCONFIRMED"
                        && !scheduler::recovery_retryable(&error) =>
                {
                    tracing::warn!(job_id=%job.id, code=%error.code, "Legacy publication durability was not confirmed");
                    return Ok(());
                }
                Err(error) => return Err(error),
                Ok(None) => {}
            }
        }
        self.store.update_job(&job.id, |job| {
            job.state = JobState::Interrupted;
            job.error = Some(DomainError::new(
                "PUBLICATION_UNCONFIRMED",
                "Owned hard-link identity and verified bytes did not prove publication; unrelated outputs were preserved",
            ));
            Ok(())
        })?;
        Ok(())
    }

    #[cfg(target_os = "linux")]
    fn settle_recorded_replacement_rollback(
        &self,
        job: &Job,
        target: &nw_domain::plans::ReviewedReplacement,
        publication: &Publication,
        parent: &files::DirectoryStamp,
        claims: &nw_platform::claims::DestinationClaims,
        staged: &nw_domain::records::NativeObjectIdentity,
    ) -> Result<()> {
        let invalid = || {
            DomainError::new(
                "REPLACEMENT_RECOVERY_REQUIRED",
                "Held files do not confirm the exact reviewed rollback",
            )
        };
        let staging =
            files::DirectoryStamp::capture_resolved(reviewed_staging_path(job, publication)?)?;
        let output_name = Path::new(&publication.output)
            .file_name()
            .ok_or_else(invalid)?;
        let proof_name = Path::new(&publication.proof)
            .file_name()
            .ok_or_else(invalid)?;
        let predecessor = std::ffi::OsStr::new(nw_platform::publication::REVIEWED_PREDECESSOR_NAME);
        let proof = staging.open_child_source(proof_name)?;
        let payload = staging.open_child_source(std::ffi::OsStr::new("payload.mkv"))?;
        proof.require_object(staged)?;
        payload.require_object(staged)?;
        let proof_identity = proof.identity_with_limit(
            &CancellationToken::new(),
            nw_domain::media_execution::exact(&publication.identity.bytes)?,
        )?;
        if proof_identity.sha256 != publication.identity.sha256
            || proof_identity.bytes != publication.identity.bytes
        {
            return Err(invalid());
        }
        claims.revalidate()?;
        proof.revalidate()?;
        payload.revalidate()?;
        let original = if staging.child_entry_exists(predecessor)? {
            nw_platform::publication::restore_recorded_reviewed_predecessor(
                parent,
                Path::new(&publication.output),
                &staging,
                target,
            )?
        } else {
            let original = parent.open_child_source(output_name)?;
            original.require_object(&target.object)?;
            nw_platform::publication::confirm_reviewed_replacement_durability(parent, &staging)?;
            original
        };
        claims.revalidate()?;
        original.require_object(&target.object)?;
        proof.revalidate()?;
        payload.revalidate()?;
        if staging.child_entry_exists(predecessor)? {
            return Err(invalid());
        }
        self.store.settle_reviewed_replacement_rollback(
            publication,
            &job.plan.hash,
            target,
            staged,
        )?;
        drop((original, proof, payload, staging));
        Ok(())
    }

    fn reconcile_reviewed_output(
        &self,
        job: &Job,
        target: &nw_domain::plans::ReviewedReplacement,
        publication: &Publication,
        parent: &files::DirectoryStamp,
        claims: &nw_platform::claims::DestinationClaims,
    ) -> Result<()> {
        #[cfg(target_os = "linux")]
        if let Some(staged) =
            self.store
                .reviewed_replacement_rollback_stage(publication, &job.plan.hash, target)?
        {
            return self
                .settle_recorded_replacement_rollback(
                    job,
                    target,
                    publication,
                    parent,
                    claims,
                    &staged,
                )
                .or_else(|error| self.defer_replacement_recovery(job, "rollback_settle", error));
        }
        let attempt = (|| {
            nw_domain::plans::validate_requirements(&job.plan)?;
            let directory = reviewed_staging_path(job, publication)?;
            let staging = files::DirectoryStamp::capture_resolved(directory)?;
            let cancel = CancellationToken::new();
            match nw_platform::artifacts::VerifiedArtifact::verify_recovery(
                &publication.identity,
                Path::new(&publication.proof),
                parent,
                cancel.clone(),
            ) {
                Ok(verified) => {
                    #[cfg(test)]
                    self.dispatch_fault(FAIL_REVIEWED_REPLACEMENT_VERIFICATION)?;
                    nw_platform::publication::confirm_reviewed_replacement_durability(
                        parent, &staging,
                    )?;
                    claims.revalidate()?;
                    verified.check()?;
                    Ok(Some(verified))
                }
                Err(error) if error.code == "ARTIFACT_CHANGED" => {
                    claims.revalidate()?;
                    nw_platform::publication::restore_reviewed_predecessor(
                        parent,
                        Path::new(&job.plan.output),
                        &staging,
                        &target.identity,
                        &target.object,
                        &cancel,
                    )?;
                    Ok(None)
                }
                Err(error) => Err(error),
            }
        })();
        match attempt {
            Ok(Some(verified)) => {
                if let Err(error) = verified.check() {
                    return self.defer_replacement_recovery(job, "verify_check", error);
                }
                self.record_recovered_publication(
                    job,
                    publication.identity.clone(),
                    publication.verified.clone(),
                )?;
                drop(verified);
            }
            Ok(None) => {
                self.store.update_job(&job.id, |job| {
                    job.state = JobState::Interrupted;
                    job.error = Some(DomainError::new(
                        "PUBLICATION_UNCONFIRMED",
                        "Replacement is unconfirmed; the reviewed output is in place",
                    ));
                    Ok(())
                })?;
            }
            Err(error) => self.defer_replacement_recovery(job, "attempt", error)?,
        }
        Ok(())
    }

    fn defer_replacement_recovery(
        &self,
        job: &Job,
        #[cfg_attr(not(test), expect(unused_variables))] site: &'static str,
        error: DomainError,
    ) -> Result<()> {
        let retry = scheduler::recovery_retryable(&error);
        if retry && error.code != "PUBLICATION_BUSY" {
            return Err(error);
        }
        tracing::warn!(job_id=%job.id, code=%error.code, "Replacement custody needs recovery");
        const CODE: &str = "REPLACEMENT_RECOVERY_REQUIRED";
        const MESSAGE: &str = "Replacement custody is retained; keep the output and its staging proof available for recovery";
        #[cfg(not(test))]
        let message = MESSAGE.to_owned();
        #[cfg(test)]
        let message = format!("{MESSAGE} [{site}:{}:{}]", error.code, error.message);
        if !job
            .error
            .as_ref()
            .is_some_and(|error| error.code == CODE && error.message == message)
        {
            self.store.update_job(&job.id, |job| {
                job.error = Some(DomainError::new(CODE, message));
                Ok(())
            })?;
        }
        if retry { Err(error) } else { Ok(()) }
    }

    pub(super) fn recover(&self) -> Result<bool> {
        let mut queued = false;
        self.store.visit_executions(|execution| {
            queued |= execution.queued();
            match execution {
                nw_domain::media_execution::StoredJob::Legacy(job) => {
                    if let Some(error) = job.error.as_ref().filter(|error| scheduler::process_lifetime_uncertain(error)) {
                        self.quarantine_execution();
                        tracing::warn!(job_id=%job.id, code=%error.code, "Legacy process custody remains unresolved after restart");
                        return Ok(());
                    }
                    if self.recover_nvidia_reservation(&job) {
                        return Ok(());
                    }
                    if job.state == JobState::Publishing {
                        let recovery = self.reconcile(&job);
                        if recovery.is_err()
                            && self.store.get::<Publication>(&named("publication", &job.id)?)?.is_some()
                        {
                            self.retain_cold_legacy_publication(&job.id, recovery)?;
                        } else {
                            recovery?;
                        }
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
