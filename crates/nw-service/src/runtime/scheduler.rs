//! One fixed dispatcher consumes accepted durable work without one waiting task per job.
use super::*;
pub(super) use nw_domain::execution::process_lifetime_uncertain;
use nw_domain::media_execution::{MediaJobState, StoredJob};
use std::time::Duration;

#[cfg(test)]
mod cold_launch_cases;
#[cfg(test)]
mod recovery_cases;
mod settlement;
pub(super) use settlement::JoinedMediaSettlement;

pub(super) const RETRY_DELAY: Duration = Duration::from_millis(50);
const MAX_RETRY_DELAY: Duration = Duration::from_secs(1);
const RECOVERY_ACTIVE: u64 = 1;

pub(super) enum MediaDispatch {
    Completed,
    Deferred,
    RetryRead(DomainError),
}

pub(super) struct RetainedDispatcher {
    pub(super) receiver: tokio::sync::mpsc::Receiver<String>,
    pub(super) records_recovered: bool,
}

#[derive(Default)]
struct QueueRecovery {
    after: Option<String>,
    revisit: bool,
}

enum QueueStep {
    Finished,
    Continue,
    Retry,
}

pub(super) fn recovery_retryable(error: &DomainError) -> bool {
    error.retryable
        || matches!(
            error.code.as_str(),
            "STORAGE_ERROR" | "FILESYSTEM_ERROR" | "WORKER_FAILED" | "OWNER_BUSY"
        )
}

#[cfg(test)]
pub(super) const FAIL_HANDOFF: u64 = 1;
#[cfg(test)]
const FAIL_PAGE: u64 = 2;
#[cfg(test)]
const FAIL_INSPECTION: u64 = 4;
#[cfg(test)]
pub(super) const FAIL_MEDIA_V1_START_READ: u64 = 128;
#[cfg(test)]
pub(super) const FAIL_MIXED_START_READ: u64 = 256;

fn media_failure_state(state: MediaJobState, error: &DomainError) -> MediaJobState {
    if process_lifetime_uncertain(error) {
        MediaJobState::Failed
    } else if error.code == "CANCELLED" || state == MediaJobState::Cancelling {
        MediaJobState::Cancelled
    } else {
        MediaJobState::Failed
    }
}

pub(super) fn execution_quarantined_error() -> DomainError {
    nw_platform::process::owner_process_quarantined()
}

impl Service {
    pub(super) fn owner_launch_admission(&self) -> nw_platform::process::OwnerLaunchAdmission {
        nw_platform::process::OwnerLaunchAdmission::with_cold_recovery(
            self.execution_admission.clone(),
            self.execution_quarantined.clone(),
            self.cold_custody_recovered.clone(),
        )
    }

    pub(super) async fn with_dispatch_launch_admission<T>(
        &self,
        future: impl std::future::Future<Output = T>,
    ) -> T {
        self.owner_launch_admission().scope(future).await
    }

    pub(super) fn require_fresh_execution(&self) -> Result<()> {
        if self.execution_quarantined.load(Ordering::Acquire) {
            return Err(execution_quarantined_error());
        }
        if !self.cold_custody_recovered.load(Ordering::Acquire) {
            return Err(nw_platform::process::owner_process_recovery_pending());
        }
        Ok(())
    }

    pub(super) fn fresh_execution_admission(&self) -> Result<tokio::sync::MutexGuard<'_, ()>> {
        let gate = self.execution_admission.blocking_lock();
        self.require_fresh_execution()?;
        Ok(gate)
    }

    pub(super) fn quarantine_execution(&self) {
        let _gate = self.execution_admission.blocking_lock();
        self.apply_execution_quarantine();
    }

    pub(super) async fn quarantine_execution_async(&self) {
        let _gate = self.execution_admission.lock().await;
        self.apply_execution_quarantine();
    }

    pub(super) async fn hold_late_nvidia_quarantine(&self) -> bool {
        let _gate = self.execution_admission.lock().await;
        !self.execution_quarantined.swap(true, Ordering::AcqRel)
    }

    pub(super) async fn release_late_nvidia_quarantine(&self) -> bool {
        let _gate = self.execution_admission.lock().await;
        if self.heavy.is_closed() {
            return false;
        }
        self.execution_quarantined.store(false, Ordering::Release);
        true
    }

    fn apply_execution_quarantine(&self) {
        if !self.heavy.is_closed() {
            self.execution_quarantined.store(true, Ordering::Release);
            // Charge permanent uncertainty even if a native attempt already
            // holds the owner fence and its ordinary dispatch permit.
            self.pending.fetch_add(1, Ordering::AcqRel);
            if let Ok(permit) = self.heavy.clone().try_acquire_owned() {
                permit.forget();
            }
            self.heavy.close();
        }
    }

    pub(super) fn dispatch_recovery_active(&self) -> bool {
        self.dispatch_recovery_generation.load(Ordering::Acquire) & RECOVERY_ACTIVE != 0
    }

    pub(super) fn request_dispatch_recovery(&self) {
        // The low bit stays active across subsequent requests and scan generations.
        let _ = self.dispatch_recovery_generation.try_update(
            Ordering::AcqRel,
            Ordering::Acquire,
            |current| Some(current.wrapping_add(2) | RECOVERY_ACTIVE),
        );
        self.dispatch_recovery_wake.notify_one();
    }

    fn finish_dispatch_recovery(&self, generation: u64) {
        let _ = self.dispatch_recovery_generation.compare_exchange(
            generation,
            generation & !RECOVERY_ACTIVE,
            Ordering::AcqRel,
            Ordering::Acquire,
        );
    }

    pub(super) fn start_dispatch_recovery(service: &Arc<Self>) {
        let weak = Arc::downgrade(service);
        let wake = service.dispatch_recovery_wake.clone();
        tokio::spawn(async move {
            let mut retry_at = tokio::time::Instant::now();
            while weak.strong_count() != 0 {
                if tokio::time::timeout(Duration::from_secs(1), wake.notified())
                    .await
                    .is_err()
                {
                    if let Some(service) = weak.upgrade()
                        && service.has_media_retries()
                    {
                        retry_at = tokio::time::Instant::now() + MAX_RETRY_DELAY;
                        if let Err(error) =
                            tokio::task::spawn_blocking(move || service.retry_joined_media()).await
                        {
                            tracing::error!(%error, "Media settlement retry worker failed");
                        }
                    }
                    continue;
                }
                let Some(service) = weak.upgrade() else {
                    return;
                };
                let generation = service.dispatch_recovery_generation.load(Ordering::Acquire);
                drop(service);
                if generation & RECOVERY_ACTIVE == 0 {
                    continue;
                }
                let mut scan = QueueRecovery::default();
                let mut delay = RETRY_DELAY;
                loop {
                    let Some(service) = weak.upgrade() else {
                        return;
                    };
                    let retry_due = tokio::time::Instant::now() >= retry_at;
                    if retry_due {
                        retry_at = tokio::time::Instant::now() + MAX_RETRY_DELAY;
                    }
                    let step = tokio::task::spawn_blocking(move || {
                        if retry_due {
                            service.retry_joined_media();
                        }
                        let step = service.reconcile_queue_page(&mut scan);
                        (scan, step)
                    })
                    .await;
                    let step = match step {
                        Ok((progress, result)) => {
                            scan = progress;
                            result
                        }
                        Err(error) => {
                            scan = QueueRecovery::default();
                            Err(DomainError::new("WORKER_FAILED", error.to_string()))
                        }
                    };
                    match step {
                        Ok(QueueStep::Finished) => break,
                        Ok(QueueStep::Continue) => tokio::task::yield_now().await,
                        outcome => {
                            if let Err(error) = outcome {
                                tracing::warn!(code=%error.code, "Accepted dispatch recovery remains deferred");
                                if !recovery_retryable(&error) {
                                    break;
                                }
                            }
                            tokio::time::sleep(delay).await;
                            delay = delay.saturating_mul(2).min(MAX_RETRY_DELAY);
                        }
                    }
                }
                if let Some(service) = weak.upgrade() {
                    service.finish_dispatch_recovery(generation);
                }
            }
        });
    }

    /// Restore the retained receiver and report whether the queue needs scanning.
    pub(super) fn resume_dispatcher(self: &Arc<Self>) -> Result<bool> {
        if !self.dispatcher_ready.load(Ordering::Acquire)
            || self.dispatcher.is_closed()
            || self.store.pending_migration()?.is_some()
            || self.store.pending_media_maintenance()?
        {
            return Ok(false);
        }
        let _admission = self.ordinary_admission()?;
        let retained = {
            let mut receiver = self.dispatcher_receiver.lock().map_err(|_| lock_error())?;
            if receiver
                .as_ref()
                .is_some_and(|retained| retained.records_recovered)
            {
                return Ok(false);
            }
            receiver.take()
        };
        let Some(mut retained) = retained else {
            return Ok(self.require_fresh_execution().is_ok());
        };
        // No await separates taking the receiver from restoring it or handing it
        // to the fixed dispatcher. Caller cancellation cannot drop this ownership.
        let recovered = (|| {
            let _guard = self.mutation.lock().map_err(|_| lock_error())?;
            self.recover_uploads()?;
            #[cfg(test)]
            self.dispatch_fault(FAIL_HANDOFF)?;
            self.recover()
        })();
        let queued = match recovered {
            Ok(queued) => queued,
            Err(error) => {
                *self.dispatcher_receiver.lock().map_err(|_| lock_error())? = Some(retained);
                return Err(error);
            }
        };
        // Cold recovery itself can quarantine, so acquire the launch gate only after it returns.
        let _gate = self.execution_admission.blocking_lock();
        self.cold_custody_recovered.store(true, Ordering::Release);
        if self.execution_quarantined.load(Ordering::Acquire) {
            retained.records_recovered = true;
            *self.dispatcher_receiver.lock().map_err(|_| lock_error())? = Some(retained);
            return Ok(false);
        }
        Self::start_dispatcher(self, retained.receiver);
        Ok(queued)
    }

    fn reconcile_queue_page(self: &Arc<Self>, scan: &mut QueueRecovery) -> Result<QueueStep> {
        if !self.resume_dispatcher()? {
            return Ok(QueueStep::Finished);
        }
        let _admission = self.ordinary_admission()?;
        let _guard = self.mutation.lock().map_err(|_| lock_error())?;
        #[cfg(test)]
        self.dispatch_fault(FAIL_PAGE)?;
        let ids = self.store.execution_ids_after(scan.after.as_deref())?;
        if ids.is_empty() {
            scan.after = None;
            return if std::mem::take(&mut scan.revisit) {
                Ok(QueueStep::Retry)
            } else {
                Ok(QueueStep::Finished)
            };
        }
        for id in ids {
            if self.execution_quarantined.load(Ordering::Acquire) || self.dispatcher.is_closed() {
                return Ok(QueueStep::Finished);
            }
            match self.store.execution_is_queued(&id) {
                Ok(true) => {
                    if let Err(error) = self.schedule(id.clone()) {
                        if error.code != "RESOURCE_LIMIT" {
                            return Err(error);
                        }
                        return Ok(QueueStep::Retry);
                    }
                }
                Ok(false) => {}
                Err(error) if error.code == "OBJECT_NOT_FOUND" => {}
                Err(error) => {
                    tracing::warn!(code=%error.code, job_id=%id, "Retained job cannot enter dispatch");
                    scan.revisit |= recovery_retryable(&error);
                }
            }
            scan.after = Some(id);
        }
        Ok(QueueStep::Continue)
    }

    #[cfg(test)]
    pub(super) fn dispatch_fault(&self, flag: u64) -> Result<()> {
        if self.dispatch_faults.fetch_and(!flag, Ordering::AcqRel) & flag != 0 {
            return Err(DomainError::new(
                "STORAGE_ERROR",
                "Injected dispatcher storage failure",
            ));
        }
        Ok(())
    }

    pub(super) fn start_dispatcher(
        service: &Arc<Self>,
        mut receiver: tokio::sync::mpsc::Receiver<String>,
    ) {
        let weak = Arc::downgrade(service);
        tokio::spawn(async move {
            while let Some(id) = receiver.recv().await {
                let Some(service) = weak.upgrade() else {
                    break;
                };
                let pending = Pending(service.pending.clone());
                let token = match service.cancellations.lock() {
                    Ok(tokens) => tokens.get(&id).cloned(),
                    Err(_) => None,
                };
                let Some(token) = token else {
                    continue;
                };
                let permit = match service.heavy.clone().acquire_owned().await {
                    Ok(permit) => permit,
                    Err(_) => break,
                };
                let inspect = service.clone();
                let job_id = id.clone();
                let inspected = tokio::task::spawn_blocking(move || {
                    #[cfg(test)]
                    inspect.dispatch_fault(FAIL_INSPECTION)?;
                    let job = inspect.store.inspect_execution(&job_id)?;
                    if job.id() != job_id {
                        return Err(DomainError::new(
                            "INVALID_RECORD",
                            "Dispatch job identity differs from its queue key",
                        ));
                    }
                    Ok(job)
                })
                .await
                .map_err(|error| DomainError::new("WORKER_FAILED", error.to_string()))
                .flatten();
                let kind = match inspected {
                    Ok(job) => job,
                    Err(error) => {
                        if let Ok(mut tokens) = service.cancellations.lock() {
                            tokens.remove(&id);
                        }
                        tracing::error!(code=%error.code, job_id=%id, "Retained queued job failed closed during dispatch");
                        drop(permit);
                        drop(pending);
                        if recovery_retryable(&error) {
                            service.request_dispatch_recovery();
                        }
                        continue;
                    }
                };
                let mixed = matches!(&kind, StoredJob::MediaV2(_));
                match kind {
                    StoredJob::Legacy(job) => {
                        let required_nvidia = nvidia::required_device(&job.plan).is_some();
                        if service
                            .with_dispatch_launch_admission(service.run_legacy_scheduled(
                                id,
                                token,
                                required_nvidia,
                                pending,
                            ))
                            .await
                        {
                            permit.forget();
                            break;
                        }
                    }
                    StoredJob::MediaV1(_) | StoredJob::MediaV2(_) => {
                        let outcome = service
                            .with_dispatch_launch_admission(async {
                                if mixed {
                                    service.run_mixed_job(&id, token).await
                                } else {
                                    service.run_media_job(&id, token).await
                                }
                            })
                            .await;
                        let outcome = match outcome {
                            Ok(MediaDispatch::Deferred) => {
                                if let Ok(mut tokens) = service.cancellations.lock() {
                                    tokens.remove(&id);
                                }
                                break;
                            }
                            Ok(MediaDispatch::RetryRead(error)) => {
                                if let Ok(mut tokens) = service.cancellations.lock() {
                                    tokens.remove(&id);
                                }
                                tracing::warn!(code=%error.code, job_id=%id, "Media read unavailable before preparation");
                                drop(permit);
                                drop(pending);
                                tokio::time::sleep(RETRY_DELAY).await;
                                service.request_dispatch_recovery();
                                continue;
                            }
                            Ok(MediaDispatch::Completed) => Ok(()),
                            Err(error) => Err(error),
                        };
                        let uncertain = outcome.as_ref().is_err_and(process_lifetime_uncertain);
                        if uncertain {
                            service.quarantine_execution_async().await;
                            permit.forget();
                        }
                        service
                            .finish_joined_media(id, mixed, outcome, uncertain, pending)
                            .await;
                        if uncertain {
                            break;
                        }
                    }
                }
            }
        });
    }
}

#[cfg(test)]
fn exercise_confirmed_publication_deferred_write(service: &Service) {
    use nw_platform::claims::{Destination, DestinationClaims};

    let id = Uuid::new_v4().to_string();
    let directory = nw_platform::security::private_directory(
        &service.root.join("publication recovery fixture"),
    )
    .unwrap();
    let staging =
        nw_platform::security::private_directory(&directory.join(format!(".numera-job-{id}")))
            .unwrap();
    let proof = staging.join(format!(".numera-proof-{id}"));
    let output = directory.join("output.mkv");
    let parent = files::DirectoryStamp::capture_resolved(&directory)
        .unwrap()
        .object_identity()
        .unwrap();
    let bytes = b"verified mixed output bytes";
    std::fs::write(&proof, bytes).unwrap();
    std::fs::hard_link(&proof, &output).unwrap();
    let fence = Publication {
        read_purpose_version: 1,
        job_id: id.clone(),
        proof: files::path_text(&proof).unwrap(),
        output: files::path_text(&output).unwrap(),
        identity: files::identity(&output, &CancellationToken::new()).unwrap(),
        verified: "retained mixed output proof".into(),
        published: false,
    };
    let key = format!("publication/{id}/output");
    service.store.put(&key, &fence).unwrap();
    let contender = Destination::reviewed(&output, &parent).unwrap();
    let claim = DestinationClaims::try_acquire(vec![contender]).unwrap();
    let unknown = service
        .confirmed_media_publication(&id, &fence.output, &parent, |_, _| {
            panic!("Contended evidence must never reach the completion write")
        })
        .unwrap_err();
    assert_eq!(unknown.code, "PUBLICATION_BUSY");
    assert!(unknown.retryable);
    drop(claim);

    let error = service
        .confirmed_media_publication(&id, &fence.output, &parent, |actual, verified| {
            assert_eq!(actual, fence.identity);
            assert_eq!(verified, fence.verified);
            let contender = Destination::reviewed(&output, &parent).unwrap();
            let blocked = DestinationClaims::try_acquire(vec![contender])
                .err()
                .unwrap();
            assert_eq!(blocked.code, "PUBLICATION_BUSY");
            Err(DomainError::new("STORAGE_ERROR", "Completion write failed"))
        })
        .unwrap()
        .unwrap_err();
    assert_eq!(error.code, "STORAGE_ERROR");
    let retained: Publication = service.store.get(&key).unwrap().unwrap();
    assert!(!retained.published);
    assert_eq!(retained.identity, fence.identity);
    service
        .confirmed_media_publication(&id, &fence.output, &parent, |actual, _| {
            assert_eq!(actual, fence.identity);
            Ok(())
        })
        .unwrap()
        .unwrap();

    std::fs::remove_file(&proof).unwrap();
    std::fs::write(&proof, bytes).unwrap();
    let error = service
        .confirmed_media_publication(&id, &fence.output, &parent, |_, _| {
            panic!("An unrelated proof must not reach the completion write")
        })
        .unwrap_err();
    assert_eq!(error.code, "PUBLICATION_UNCONFIRMED");
    assert_eq!(std::fs::read(&output).unwrap().as_slice(), bytes);
    std::fs::remove_file(output).unwrap();
    let absent = service
        .confirmed_media_publication(&id, &fence.output, &parent, |_, _| {
            panic!("An absent output must never reach the completion write")
        })
        .unwrap_err();
    assert_eq!(absent.code, "PUBLICATION_UNCONFIRMED");

    let check_parent = |path: &Path| {
        let output = files::path_text(&path.join("output.mkv")).unwrap();
        let error = service
            .confirmed_media_publication(&id, &output, &parent, |_, _| {
                panic!("An invalid parent must never reach the completion write")
            })
            .unwrap_err();
        assert_eq!(error.code, "PUBLICATION_UNCONFIRMED");
    };
    check_parent(&directory.join("absent parent"));
    check_parent(&proof);
    check_parent(&proof.join("blocked child"));
    #[cfg(unix)]
    {
        let alias = directory.join("ancestor alias");
        std::os::unix::fs::symlink(&directory, &alias).unwrap();
        check_parent(&alias.join(staging.file_name().unwrap()));
    }
    let ambiguous = super::media_jobs::defer_publication_recovery(DomainError::new(
        "TARGET_CHANGED",
        "A held output parent could not be revalidated",
    ));
    assert_eq!(ambiguous.code, "TARGET_CHANGED");
    assert!(ambiguous.retryable && recovery_retryable(&ambiguous));
    assert!(recovery_retryable(&DomainError::new(
        "STORAGE_ERROR",
        "The first attempt could not read storage",
    )));
    assert!(!recovery_retryable(&DomainError::new(
        "INVALID_RECORD",
        "The retained record does not match its job",
    )));
}

#[cfg(test)]
async fn exercise_live_queue_recovery() {
    let (_root, service, profile, request, _) = super::tests::preflight_fixture().await;
    let plan_id = request.params["plan_id"].as_str().unwrap();
    let plan: Plan = service
        .store
        .get(&format!("plan/{plan_id}"))
        .unwrap()
        .unwrap();
    let job = |id: &str, state| Job {
        native_nvidia_closure: None,
        remux_progress: None,
        progress: None,
        file_times: None,
        id: id.into(),
        creator: profile.principal.clone(),
        plan: plan.clone(),
        state,
        prepared_argv: None,
        prepared_stages: Vec::new(),
        owned_staging: None,
        artifact: None,
        verification: None,
        error: None,
    };
    let live = job("live-publisher", JobState::Publishing);
    let running = job("live-runner", JobState::Running);
    let queued = job("retained-queued", JobState::Queued);
    service.exercise_legacy_start_reads(&queued, &profile).await;
    let mut events = service.events.subscribe();
    {
        let _guard = service.mutation.lock().unwrap();
        // This fixture lacks execution authorization, so retry reaches dispatch but
        // stops at the existing authority check before launching a process.
        service.dispatch_faults.store(
            FAIL_PAGE
                | FAIL_INSPECTION
                | super::legacy_jobs::FAIL_LEGACY_START_READ
                | settlement::FAIL_LEGACY_SETTLEMENT,
            Ordering::Release,
        );
        // Cross a page boundary and keep the publisher under its original owner.
        for index in 0..32 {
            let id = format!("closed-{index:02}");
            service
                .store
                .put(&format!("job/{id}"), &job(&id, JobState::Cancelled))
                .unwrap();
        }
        service.store.put("job/live-publisher", &live).unwrap();
        service.store.put("job/live-runner", &running).unwrap();
        service.store.put("job/retained-queued", &queued).unwrap();
        service.request_dispatch_recovery();
        let older = service.dispatch_recovery_generation.load(Ordering::Acquire);
        service.request_dispatch_recovery();
        service.finish_dispatch_recovery(older);
        assert!(service.dispatch_recovery_active());
    }
    let settled = tokio::time::timeout(Duration::from_secs(5), events.recv())
        .await
        .unwrap()
        .unwrap();
    assert_eq!(settled, queued.id);
    // The joined result survives the injected final-write failure.
    let retried = tokio::time::timeout(Duration::from_secs(5), events.recv())
        .await
        .unwrap()
        .unwrap();
    assert_eq!(retried, queued.id);
    let committed = service.store.inspect_job(&queued.id).unwrap();
    assert_eq!(committed.state, JobState::Failed);
    assert_eq!(committed.error.unwrap().code, "PERMISSION_DENIED");
    assert_eq!(
        service.store.inspect_job(&live.id).unwrap().state,
        JobState::Publishing
    );
    assert_eq!(
        service.store.inspect_job(&running.id).unwrap().state,
        JobState::Running
    );
    assert_eq!(service.dispatch_faults.load(Ordering::Acquire), 0);
    tokio::time::timeout(Duration::from_secs(5), async {
        while service.busy() {
            tokio::task::yield_now().await;
        }
    })
    .await
    .unwrap();
    assert!(service.cancellations.lock().unwrap().is_empty());
    assert!(matches!(
        events.try_recv(),
        Err(broadcast::error::TryRecvError::Empty)
    ));
    settlement::exercise_quarantined_joined_retry(&service, &live).await;
    recovery_cases::exercise_quarantined_cold_retry(&live, &queued).await;
    cold_launch_cases::exercise(&live).await;
}

#[cfg(test)]
pub(super) async fn exercise_uncertain_cancellation() {
    exercise_live_queue_recovery().await;
    super::legacy_jobs::exercise_process_quarantine().await;
    for code in [
        "TREE_TERMINATION_UNCERTAIN",
        "PROCESS_WAIT_FAILED",
        "PROCESS_CAPTURE_FAILED",
        "PROCESS_LAUNCH_FAILED",
        "TREE_SETTLEMENT_UNCERTAIN",
        "SESSION_SETTLEMENT_UNCERTAIN",
        "GPU_RESERVATION_UNCERTAIN",
        "RELAY_SETTLEMENT_UNCERTAIN",
    ] {
        let error = DomainError::new(code, "deterministic supervisor lifetime result");
        assert!(process_lifetime_uncertain(&error));
        assert_eq!(
            media_failure_state(MediaJobState::Cancelling, &error),
            MediaJobState::Failed
        );
        assert_eq!(error.code, code, "The supervisor's exact error is retained");
    }
    for code in ["CANCELLED", "PROCESS_FAILED"] {
        let error = DomainError::new(code, "confirmed supervised completion");
        assert!(!process_lifetime_uncertain(&error));
        assert_eq!(
            media_failure_state(MediaJobState::Cancelling, &error),
            MediaJobState::Cancelled
        );
    }
    let temporary = tempfile::tempdir().unwrap();
    let service = Service::open(temporary.path().to_owned(), None)
        .await
        .unwrap();
    exercise_confirmed_publication_deferred_write(&service);
    super::media::exercise_mixed_pcm_budget();
    settlement::exercise_joined_retry_custody(&service).await;
    let scope = service
        .store
        .issue_scope(&service.owner().principal, service.clock.now().unwrap())
        .unwrap();
    super::nvidia::exercise_admission_boundaries(&service, &scope).await;
    service.dispatch_faults.store(
        FAIL_MEDIA_V1_START_READ | FAIL_MIXED_START_READ,
        Ordering::Release,
    );
    let v1 = service
        .run_media_job("missing-v1", CancellationToken::new())
        .await;
    assert!(matches!(v1, Ok(MediaDispatch::RetryRead(error)) if error.code == "STORAGE_ERROR"));
    let mixed = service
        .run_mixed_job("missing-mixed", CancellationToken::new())
        .await;
    assert!(matches!(mixed, Ok(MediaDispatch::RetryRead(error)) if error.code == "STORAGE_ERROR"));
    assert_eq!(service.dispatch_faults.load(Ordering::Acquire), 0);

    let permit = service.heavy.clone().acquire_owned().await.unwrap();
    assert!(service.hold_late_nvidia_quarantine().await);
    assert!(service.require_fresh_execution().is_err());
    assert!(!service.heavy.is_closed());
    assert!(service.heavy.try_acquire().is_err());
    assert!(service.release_late_nvidia_quarantine().await);
    assert!(service.require_fresh_execution().is_ok());
    assert!(service.hold_late_nvidia_quarantine().await);
    service.pending.fetch_add(1, Ordering::AcqRel);
    let running = Pending(service.pending.clone());
    service.quarantine_execution_async().await;
    assert!(!service.release_late_nvidia_quarantine().await);
    assert!(service.require_fresh_execution().is_err());
    permit.forget();
    drop(running);
    service.quarantine_execution_async().await;
    assert_eq!(service.pending.load(Ordering::Acquire), 1);
    assert_eq!(service.heavy.available_permits(), 0);
    assert!(service.heavy.clone().try_acquire_owned().is_err());
    let discovery = service
        .dispatch(service.owner(), Request::query("commands.list", json!({})))
        .await;
    assert!(discovery.ok, "{:?}", discovery.error);
    let inspection = service
        .dispatch(service.owner(), Request::query("jobs.list", json!({})))
        .await;
    assert!(inspection.ok, "{:?}", inspection.error);
    let maintenance = service
        .dispatch(
            service.owner(),
            Request::query("maintenance.plan", json!({})),
        )
        .await;
    assert_eq!(maintenance.error.unwrap().code, "OWNER_BUSY");
    let mut submit = Request::query("jobs.submit", json!({"plan_id":Uuid::new_v4().to_string()}));
    submit.replay_scope = Some(scope);
    submit.idempotency_key = Some("quarantined-fresh-work".into());
    let refused = service.dispatch(service.owner(), submit).await;
    assert_eq!(refused.error.unwrap().code, "RESOURCE_LIMIT");
}
