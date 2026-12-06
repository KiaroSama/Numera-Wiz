//! Run and revoke accepted single-media jobs.
use super::{scheduler::DispatchOutcome, *};
use nw_domain::media_execution::StoredJob;

#[cfg(test)]
pub(super) const FAIL_LEGACY_START_READ: u64 = 16;
#[cfg(test)]
const FAIL_LEGACY_PERMISSION_READ: u64 = 32;
#[cfg(test)]
const FAIL_LEGACY_PATH_READ: u64 = 64;

#[derive(Debug)]
enum LegacyStartFailure {
    ReadUnavailable(DomainError),
    Deferred,
    Rejected(DomainError),
}

impl LegacyStartFailure {
    fn from_read(error: DomainError) -> Self {
        if error.code == "STORAGE_ERROR" {
            Self::ReadUnavailable(error)
        } else {
            Self::Rejected(error)
        }
    }
}

impl From<DomainError> for LegacyStartFailure {
    fn from(error: DomainError) -> Self {
        Self::Rejected(error)
    }
}

impl Service {
    pub(super) fn schedule(self: &Arc<Self>, id: String) -> Result<()> {
        let token = CancellationToken::new();
        let mut tokens = self.cancellations.lock().map_err(|_| lock_error())?;
        if tokens.contains_key(&id) || self.has_joined_media_settlement(&id)? {
            return Ok(());
        }
        tokens.insert(id.clone(), token);
        self.pending.fetch_add(1, Ordering::AcqRel);
        if self.dispatcher.try_send(id.clone()).is_err() {
            tokens.remove(&id);
            self.pending.fetch_sub(1, Ordering::AcqRel);
            if !self.dispatcher.is_closed() {
                self.request_dispatch_recovery();
            }
            return Err(DomainError::new(
                "RESOURCE_LIMIT",
                "Fixed job dispatcher is at capacity",
            ));
        }
        Ok(())
    }
    fn validate_legacy_start_authority(&self, id: &str, job: &Job) -> Result<()> {
        #[cfg(test)]
        self.dispatch_fault(FAIL_LEGACY_PERMISSION_READ)?;
        self.store.execution_allowed(id)?;
        #[cfg(test)]
        self.dispatch_fault(FAIL_LEGACY_PATH_READ)?;
        self.validate_job_paths(job)
    }

    fn start_legacy_job(&self, id: &str) -> std::result::Result<Option<Job>, LegacyStartFailure> {
        let _guard = self.mutation.lock().map_err(|_| lock_error())?;
        if self.require_fresh_execution().is_err() {
            return Err(LegacyStartFailure::Deferred);
        }
        let checked = (|| -> std::result::Result<bool, LegacyStartFailure> {
            #[cfg(test)]
            self.dispatch_fault(FAIL_LEGACY_START_READ)
                .map_err(LegacyStartFailure::from_read)?;
            let StoredJob::Legacy(job) = self
                .store
                .inspect_execution(id)
                .map_err(LegacyStartFailure::from_read)?
            else {
                return Err(DomainError::new("INVALID_RECORD", "Expected a legacy job").into());
            };
            if job.state.terminal() {
                return Ok(false);
            }
            self.validate_legacy_start_authority(id, &job)
                .map_err(LegacyStartFailure::from_read)?;
            Ok(true)
        })();
        let _admission = self
            .fresh_execution_admission()
            .map_err(|_| LegacyStartFailure::Deferred)?;
        if !checked? {
            return Ok(None);
        }
        // The transition may have committed if its write reports an error.
        Ok(Some(self.store.transition_job(
            id,
            JobState::Queued,
            JobState::Running,
        )?))
    }

    async fn start_legacy_with_read_retry(
        self: &Arc<Self>,
        id: &str,
        token: &CancellationToken,
    ) -> std::result::Result<Option<Job>, LegacyStartFailure> {
        let cancelled = || DomainError::new("CANCELLED", "Legacy execution cancelled before start");
        let mut retry_read = true;
        loop {
            if token.is_cancelled() {
                return Err(cancelled().into());
            }
            let start = self.clone();
            let job_id = id.to_owned();
            let attempt = tokio::task::spawn_blocking(move || start.start_legacy_job(&job_id))
                .await
                .map_err(|error| DomainError::new("WORKER_FAILED", error.to_string()))?;
            match attempt {
                Err(LegacyStartFailure::ReadUnavailable(error)) if retry_read => {
                    retry_read = false;
                    tracing::warn!(code=%error.code, job_id=%id, "Legacy job read unavailable before start");
                    tokio::select! {
                        biased;
                        () = token.cancelled() => return Err(cancelled().into()),
                        () = tokio::time::sleep(scheduler::RETRY_DELAY) => {}
                    }
                }
                outcome => return outcome,
            }
        }
    }

    #[cfg(test)]
    pub(super) async fn exercise_legacy_start_reads(
        self: &Arc<Self>,
        fixture: &Job,
        context: &Context,
    ) {
        let mut queued = fixture.clone();
        queued.id = "legacy-authority-read-fixture".into();
        let job_key = named("job", &queued.id).unwrap();
        let authorization_key = named("job-auth", &queued.id).unwrap();
        let authorization = ExecutionAuthorization {
            principal: context.principal.clone(),
            profile: context.profile.clone(),
            revision: self.policy(context).unwrap().unwrap().revision,
        };
        self.store.put(&authorization_key, &authorization).unwrap();
        let cancel = CancellationToken::new();
        for fault in [FAIL_LEGACY_PERMISSION_READ, FAIL_LEGACY_PATH_READ] {
            self.store.put(&job_key, &queued).unwrap();
            self.dispatch_faults.store(fault, Ordering::Release);
            let started = self
                .start_legacy_with_read_retry(&queued.id, &cancel)
                .await
                .unwrap()
                .unwrap();
            assert_eq!(started.state, JobState::Running);
            assert_eq!(self.dispatch_faults.load(Ordering::Acquire), 0);
        }

        self.store.put(&job_key, &queued).unwrap();
        self.dispatch_faults.store(
            FAIL_LEGACY_PERMISSION_READ | FAIL_LEGACY_PATH_READ,
            Ordering::Release,
        );
        self.pending.fetch_add(1, Ordering::AcqRel);
        let exhausted = self
            .run_legacy_scheduled(
                queued.id.clone(),
                cancel.clone(),
                false,
                Pending(self.pending.clone()),
            )
            .await;
        assert!(matches!(
            exhausted,
            DispatchOutcome::Deferred(Some(error)) if error.code == "STORAGE_ERROR"
        ));
        assert_eq!(self.dispatch_faults.load(Ordering::Acquire), 0);
        assert_eq!(
            self.store.inspect_job(&queued.id).unwrap().state,
            JobState::Queued
        );

        let existing = b"Existing output must stay untouched";
        std::fs::write(&queued.plan.output, existing).unwrap();
        let collision = self
            .start_legacy_with_read_retry(&queued.id, &cancel)
            .await
            .unwrap_err();
        assert!(matches!(
            collision,
            LegacyStartFailure::Rejected(error) if error.code == "OUTPUT_COLLISION"
        ));
        assert_eq!(
            std::fs::read(&queued.plan.output).unwrap().as_slice(),
            existing
        );
        std::fs::remove_file(&queued.plan.output).unwrap();
        assert_eq!(
            self.store.inspect_job(&queued.id).unwrap().state,
            JobState::Queued
        );

        self.store.remove(&authorization_key).unwrap();
        let denied = self
            .start_legacy_with_read_retry(&queued.id, &cancel)
            .await
            .unwrap_err();
        assert!(matches!(
            denied,
            LegacyStartFailure::Rejected(error) if error.code == "PERMISSION_DENIED"
        ));
        assert_eq!(
            self.store.inspect_job(&queued.id).unwrap().state,
            JobState::Queued
        );
        self.store.remove(&job_key).unwrap();
    }

    pub(super) async fn run_legacy_scheduled(
        self: &Arc<Self>,
        id: String,
        token: CancellationToken,
        required_nvidia: bool,
        pending: Pending,
    ) -> DispatchOutcome {
        let service = self.clone();
        let late = required_nvidia
            .then(|| Arc::new(nw_platform::process::NvidiaLateSettlement::default()));
        let mut reviewed_plan_sha256 = None;
        let outcome = match self.start_legacy_with_read_retry(&id, &token).await {
            Ok(Some(job)) => {
                if late.is_some() {
                    reviewed_plan_sha256 = Some(job.plan.hash.clone());
                }
                let observer_service = service.clone();
                let observer_id = id.clone();
                let observer: Observer = Arc::new(move |event| {
                    let service = observer_service.clone();
                    let id = observer_id.clone();
                    Box::pin(async move {
                        tokio::task::spawn_blocking(move || service.execution_event(&id, event))
                            .await
                            .map_err(|error| DomainError::new("WORKER_FAILED", error.to_string()))?
                    })
                });
                match service.engine() {
                    Ok(engine) => {
                        if let Some(late) = late.as_ref() {
                            #[cfg(all(windows, target_arch = "x86_64"))]
                            {
                                service
                                    .owner_launch_admission()
                                    .with_nvidia_late_settlement(late.clone())
                                    .scope(
                                        engine.execute_nvidia_observed(
                                            &job.plan, token, &id, observer,
                                        ),
                                    )
                                    .await
                                    .map(|_| ())
                            }
                            #[cfg(not(all(windows, target_arch = "x86_64")))]
                            {
                                let _ = late;
                                Err(nw_domain::avc_export::unavailable_gpu_route())
                            }
                        } else {
                            engine
                                .execute_observed(&job.plan, token, &id, observer)
                                .await
                                .map(|_| ())
                        }
                    }
                    Err(error) => Err(error),
                }
            }
            Ok(None) => Ok(()),
            Err(LegacyStartFailure::Deferred) => return DispatchOutcome::Deferred(None),
            Err(LegacyStartFailure::ReadUnavailable(error)) => {
                return DispatchOutcome::Deferred(Some(error));
            }
            Err(LegacyStartFailure::Rejected(error)) => Err(error),
        };
        if service
            .finish_legacy_outcome(
                id,
                required_nvidia,
                outcome,
                pending,
                late.zip(reviewed_plan_sha256),
            )
            .await
        {
            DispatchOutcome::Quarantined
        } else {
            DispatchOutcome::Settled
        }
    }
    async fn finish_legacy_outcome(
        self: &Arc<Self>,
        id: String,
        required_nvidia: bool,
        mut outcome: Result<()>,
        pending: Pending,
        late: Option<(Arc<nw_platform::process::NvidiaLateSettlement>, String)>,
    ) -> bool {
        let mut recovered = false;
        if let Some((late, plan_sha256)) = late
            && required_nvidia
            && outcome
                .as_ref()
                .is_err_and(|error| error.code == "SESSION_SETTLEMENT_UNCERTAIN")
            && late.has_retained()
            && self.hold_late_nvidia_quarantine().await
        {
            if let Some(error) = late_nvidia_failure(late.wait().await) {
                recovered = true;
                outcome = Err(error);
            } else {
                let service = self.clone();
                let cause = outcome.err().expect("Matched uncertain native outcome");
                tokio::spawn(async move {
                    service
                        .finish_expired_nvidia(
                            id,
                            plan_sha256,
                            cause,
                            pending,
                            late.wait_for_retained_outcome(),
                        )
                        .await;
                });
                return false;
            }
        }
        let uncertain = outcome
            .as_ref()
            .is_err_and(scheduler::process_lifetime_uncertain);
        if uncertain {
            self.quarantine_execution_async().await;
        }
        let settled = self
            .finish_joined_legacy(id, required_nvidia, outcome, uncertain, pending, recovered)
            .await;
        if recovered {
            if !settled || !self.release_late_nvidia_quarantine().await {
                self.quarantine_execution_async().await;
                return true;
            }
            self.request_dispatch_recovery();
        }
        uncertain
    }
    async fn finish_expired_nvidia(
        self: &Arc<Self>,
        id: String,
        plan_sha256: String,
        original: DomainError,
        pending: Pending,
        proof: impl std::future::Future<Output = Result<bool>>,
    ) {
        let owner = self.clone();
        let (job_id, reviewed, uncertain) = (id.clone(), plan_sha256.clone(), original.clone());
        let retained = tokio::task::spawn_blocking(move || -> Result<()> {
            let _mutation = owner.mutation.lock().map_err(|_| lock_error())?;
            owner.store.update_job(&job_id, |job| {
                if job.id != job_id
                    || job.plan.hash != reviewed
                    || !matches!(job.state, JobState::Running | JobState::Verifying)
                    || job.artifact.is_some()
                    || job.native_nvidia_closure.is_some()
                {
                    return Err(DomainError::new(
                        "INVALID_RECORD",
                        "Retained NVIDIA job no longer matches its exact admitted attempt",
                    ));
                }
                job.error = Some(uncertain);
                Ok(())
            })?;
            Ok(())
        })
        .await;
        if !matches!(retained, Ok(Ok(()))) {
            self.quarantine_execution_async().await;
            return;
        }

        // Keep the provisional error nonterminal until native proof settles.
        // Cold recovery still sees the uncertainty if this owner exits first.
        let Some(failure) = late_nvidia_failure(proof.await) else {
            self.quarantine_execution_async().await;
            self.finish_joined_legacy(id, true, Err(original), true, pending, false)
                .await;
            return;
        };
        let settled = self
            .finish_joined_legacy(id.clone(), true, Err(failure.clone()), false, pending, true)
            .await;
        let owner = self.clone();
        let readback = tokio::task::spawn_blocking(move || {
            owner.store.inspect_job(&id).is_ok_and(|job| {
                job.id == id
                    && job.plan.hash == plan_sha256
                    && job.state == JobState::Failed
                    && same_late_error(job.error.as_ref(), &failure)
                    && job.artifact.is_none()
            })
        })
        .await;
        if settled && matches!(readback, Ok(true)) && self.release_late_nvidia_quarantine().await {
            self.request_dispatch_recovery();
        } else {
            self.quarantine_execution_async().await;
        }
    }

    pub(super) fn cancel_revoked(&self) -> Result<()> {
        let tokens = self
            .cancellations
            .lock()
            .map_err(|_| lock_error())?
            .iter()
            .map(|(id, token)| (id.clone(), token.clone()))
            .collect::<Vec<_>>();
        let mut first_error = None;
        for (id, token) in tokens {
            match self.store.execution_allowed(&id) {
                Ok(()) => continue,
                Err(error) if error.code == "PERMISSION_DENIED" => {}
                Err(error) => {
                    first_error.get_or_insert(error);
                    continue;
                }
            }
            let job = match self.store.inspect_execution(&id) {
                Ok(job) => job,
                Err(error) => {
                    first_error.get_or_insert(error);
                    continue;
                }
            };
            let publishing = match &job {
                nw_domain::media_execution::StoredJob::Legacy(job) => {
                    job.state == JobState::Publishing
                }
                nw_domain::media_execution::StoredJob::MediaV1(job) => {
                    job.state == nw_domain::media_execution::MediaJobState::Publishing
                }
                nw_domain::media_execution::StoredJob::MediaV2(job) => {
                    job.state == nw_domain::media_execution::MediaJobState::Publishing
                }
            };
            if !publishing && !job.terminal() {
                token.cancel();
            }
        }
        first_error.map_or(Ok(()), Err)
    }
}

fn same_late_error(actual: Option<&DomainError>, expected: &DomainError) -> bool {
    actual.is_some_and(|error| {
        error.code == expected.code
            && error.message == expected.message
            && error.field == expected.field
            && error.retryable == expected.retryable
    })
}

fn late_nvidia_failure(proof: Result<bool>) -> Option<DomainError> {
    match proof {
        Ok(true) => Some(DomainError::new(
            "PROCESS_FAILED",
            "NVIDIA execution failed before late process settlement was confirmed",
        )),
        Err(error) if error.code == "GPU_MARKER_CLEANUP_FAILED" => Some(error),
        Ok(false) | Err(_) => None,
    }
}

#[cfg(test)]
pub(super) async fn exercise_process_quarantine() {
    for (phase, code, state, uncertain) in [
        (
            JobState::Running,
            "TREE_TERMINATION_UNCERTAIN",
            JobState::Failed,
            true,
        ),
        (
            JobState::Publishing,
            "PROCESS_CAPTURE_FAILED",
            JobState::Publishing,
            true,
        ),
        (
            JobState::Running,
            "SESSION_SETTLEMENT_UNCERTAIN",
            JobState::Failed,
            false,
        ),
        (JobState::Running, "PROCESS_FAILED", JobState::Failed, false),
        (JobState::Running, "CANCELLED", JobState::Cancelled, false),
    ] {
        let (root, service, context, request, output) = tests::preflight_fixture().await;
        let plan = service
            .store
            .get_plan(request.params["plan_id"].as_str().unwrap())
            .unwrap()
            .unwrap();
        assert!(nvidia::required_device(&plan).is_none());
        let id = Uuid::new_v4().to_string();
        let root_id = service.store.root_id().to_owned();
        let record = Job {
            id: id.clone(),
            creator: context.principal,
            plan,
            state: phase,
            native_nvidia_closure: None,
            remux_progress: None,
            progress: None,
            file_times: None,
            prepared_argv: None,
            prepared_stages: Vec::new(),
            owned_staging: None,
            artifact: None,
            verification: None,
            error: None,
        };
        service
            .store
            .put(&named("job", &id).unwrap(), &record)
            .unwrap();
        let bytes = b"Existing destination retained across Legacy settlement";
        std::fs::write(&output, bytes).unwrap();
        let permit = service.heavy.clone().acquire_owned().await.unwrap();
        service.pending.fetch_add(1, Ordering::AcqRel);
        // Supply typed outcomes to the actual worker settlement without launching a process.
        let mut failure =
            DomainError::new(code, "Exact retained Legacy process fixture").field("outcome");
        let joined = if code == "SESSION_SETTLEMENT_UNCERTAIN" {
            assert!(service.hold_late_nvidia_quarantine().await);
            let (prove, proof) = tokio::sync::oneshot::channel();
            let owner = service.clone();
            let job_id = id.clone();
            let original = failure.clone();
            let reviewed_plan = record.plan.hash.clone();
            let deferred = tokio::spawn(async move {
                owner
                    .finish_expired_nvidia(
                        job_id,
                        reviewed_plan,
                        original,
                        Pending(owner.pending.clone()),
                        async { proof.await.unwrap() },
                    )
                    .await
            });
            tokio::time::timeout(Duration::from_secs(5), async {
                loop {
                    let provisional = service.store.inspect_job(&id).unwrap();
                    assert_eq!(provisional.state, JobState::Running);
                    if same_late_error(provisional.error.as_ref(), &failure) {
                        assert!(provisional.artifact.is_none());
                        break;
                    }
                    tokio::task::yield_now().await;
                }
            })
            .await
            .unwrap();
            assert!(service.execution_quarantined.load(Ordering::Acquire));
            assert!(!service.heavy.is_closed());
            prove.send(Ok(true)).unwrap();
            deferred.await.unwrap();
            failure = late_nvidia_failure(Ok(true)).unwrap();
            false
        } else {
            service
                .finish_legacy_outcome(
                    id.clone(),
                    false,
                    Err(failure.clone()),
                    Pending(service.pending.clone()),
                    None,
                )
                .await
        };
        assert_eq!(joined, uncertain);
        if joined {
            permit.forget();
        } else {
            drop(permit);
        }
        assert_legacy_process_custody(&service, &id, &state, &failure, uncertain).await;
        assert_eq!(std::fs::read(&output).unwrap(), bytes);
        if code == "SESSION_SETTLEMENT_UNCERTAIN" {
            tokio::time::timeout(Duration::from_secs(5), async {
                while service.dispatch_recovery_active() || Arc::strong_count(&service) != 1 {
                    tokio::time::sleep(Duration::from_millis(1)).await;
                }
            })
            .await
            .unwrap();
        }
        drop(service);

        let reopened = Service::open(root.path().join("data"), None).await.unwrap();
        assert_eq!(reopened.store.root_id(), root_id);
        assert_legacy_process_custody(&reopened, &id, &state, &failure, uncertain).await;
        assert_eq!(std::fs::read(&output).unwrap(), bytes);
    }
}

#[cfg(test)]
async fn assert_legacy_process_custody(
    service: &Arc<Service>,
    id: &str,
    state: &JobState,
    failure: &DomainError,
    uncertain: bool,
) {
    let retained = service.store.inspect_job(id).unwrap();
    assert_eq!(&retained.state, state);
    assert_eq!(
        value(&retained.error.unwrap()).unwrap(),
        value(failure).unwrap()
    );
    assert!(retained.artifact.is_none() && retained.verification.is_none());
    assert_eq!(
        service.execution_quarantined.load(Ordering::Acquire),
        uncertain
    );
    assert_eq!(
        service.pending.load(Ordering::Acquire),
        usize::from(uncertain)
    );
    assert_eq!(service.heavy.is_closed(), uncertain);
    assert_eq!(service.heavy.try_acquire().is_err(), uncertain);
    if uncertain {
        let mut request = Request::query(nw_domain::projects::frame_match::COMMAND, json!({}));
        request.project = Some(nw_domain::commands::ProjectRef {
            id: "00000000-0000-0000-0000-000000000001".into(),
            expected_revision: None,
        });
        let denied = service.dispatch(service.owner(), request).await;
        assert_eq!(denied.error.unwrap().code, "RESOURCE_LIMIT");
    }
}
