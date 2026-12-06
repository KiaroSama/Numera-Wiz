//! Owner-side completion and bounded retry for joined execution workers.
use super::{media_failure_state, recovery_retryable, *};
use crate::runtime::legacy_jobs::{
    late_attempt_changed, matches_late_failure, matches_late_nvidia_attempt,
};
use nw_domain::media_execution::MAX_QUEUE;

#[cfg(test)]
pub(super) const FAIL_LEGACY_SETTLEMENT: u64 = 8;

#[derive(Clone, Copy)]
enum JoinedKind {
    Legacy { required_nvidia: bool },
    MediaV1,
    MediaV2,
}

enum ExactLegacyPlan {
    Nvidia(String),
    #[cfg(any(target_os = "linux", windows))]
    QueuedProgress(String),
}

impl ExactLegacyPlan {
    fn validate(&self, failure: &DomainError) -> (&str, Option<&'static str>, JobState) {
        match self {
            Self::Nvidia(hash) => (hash, Some("SESSION_SETTLEMENT_UNCERTAIN"), JobState::Failed),
            #[cfg(any(target_os = "linux", windows))]
            Self::QueuedProgress(hash) => (
                hash,
                None,
                if failure.code == "CANCELLED" {
                    JobState::Cancelled
                } else {
                    JobState::Failed
                },
            ),
        }
    }
}

pub(in crate::runtime) struct JoinedMediaSettlement {
    id: String,
    kind: JoinedKind,
    failure: Option<DomainError>,
    uncertain: bool,
    exact_legacy_plan: Option<ExactLegacyPlan>,
    _pending: Pending,
}

fn retryable(error: &DomainError) -> bool {
    recovery_retryable(error)
        || matches!(
            error.code.as_str(),
            "PUBLICATION_CLAIM_UNAVAILABLE" | "SOURCE_CHANGED" | "TARGET_CHANGED"
        )
}

fn retain_settlement(
    entries: &mut VecDeque<Arc<JoinedMediaSettlement>>,
    id: &str,
    entry: impl FnOnce() -> Arc<JoinedMediaSettlement>,
) -> bool {
    if entries.iter().any(|pending| pending.id == id) {
        return true;
    }
    if entries.len() >= MAX_QUEUE {
        return false;
    }
    entries.push_back(entry());
    true
}

impl JoinedMediaSettlement {
    fn failure(&self) -> DomainError {
        self.failure.clone().unwrap_or_else(|| {
            DomainError::new(
                "VERIFICATION_REQUIRED",
                "Media execution ended without verified publication",
            )
        })
    }
}

impl Service {
    pub(in crate::runtime) fn has_joined_media_settlement(&self, id: &str) -> Result<bool> {
        Ok(self
            .media_settlements
            .lock()
            .map_err(|_| lock_error())?
            .iter()
            .any(|entry| entry.id == id))
    }

    pub(super) fn has_media_retries(&self) -> bool {
        self.media_settlements
            .lock()
            .is_ok_and(|entries| !entries.is_empty())
    }

    pub(in crate::runtime) fn retain_cold_mixed_publication(
        &self,
        id: &str,
        recovery: Result<()>,
    ) -> Result<()> {
        self.retain_cold_publication(id, JoinedKind::MediaV2, recovery)
    }

    pub(in crate::runtime) fn retain_cold_legacy_publication(
        &self,
        id: &str,
        recovery: Result<()>,
    ) -> Result<()> {
        self.retain_cold_publication(
            id,
            JoinedKind::Legacy {
                required_nvidia: false,
            },
            recovery,
        )
    }

    fn retain_cold_publication(
        &self,
        id: &str,
        kind: JoinedKind,
        recovery: Result<()>,
    ) -> Result<()> {
        let error = match recovery {
            Err(error) if retryable(&error) && !process_lifetime_uncertain(&error) => error,
            result => return result,
        };
        let mut entries = self.media_settlements.lock().map_err(|_| lock_error())?;
        if !retain_settlement(&mut entries, id, || {
            self.pending.fetch_add(1, Ordering::AcqRel);
            Arc::new(JoinedMediaSettlement {
                id: id.to_owned(),
                kind,
                failure: None,
                uncertain: false,
                exact_legacy_plan: None,
                _pending: Pending(self.pending.clone()),
            })
        }) {
            return Err(DomainError::new(
                "OWNER_BUSY",
                "Cold publication retry queue is full",
            ));
        }
        tracing::warn!(code=%error.code, job_id=%id, "Cold publication remains in settlement");
        Ok(())
    }

    fn settle_joined(&self, entry: &JoinedMediaSettlement) -> Result<()> {
        let _guard = self.mutation.lock().map_err(|_| lock_error())?;
        let id = entry.id.as_str();
        let job = match self.store.inspect_execution(id) {
            Ok(job) => job,
            Err(error) if error.code == "OBJECT_NOT_FOUND" && entry.exact_legacy_plan.is_none() => {
                return Ok(());
            }
            Err(error) => return Err(error),
        };
        if job.id() != id {
            return Err(DomainError::new(
                "INVALID_RECORD",
                "Dispatcher job identity changed",
            ));
        }
        match (entry.kind, job) {
            (JoinedKind::Legacy { required_nvidia }, StoredJob::Legacy(job)) => {
                self.settle_joined_legacy(&job, entry, required_nvidia)?;
            }
            (JoinedKind::MediaV1, StoredJob::MediaV1(job)) => {
                if job.state == MediaJobState::Publishing {
                    if job.error.as_ref().is_some_and(process_lifetime_uncertain) {
                        return Ok(());
                    }
                    if entry.uncertain {
                        self.store.update_media_job(id, |job| {
                            job.error = Some(entry.failure());
                            Ok(())
                        })?;
                    } else {
                        self.reconcile_media(&job)?;
                    }
                } else if !job.state.terminal() {
                    self.store.update_media_job(id, |job| {
                        let error = entry.failure();
                        job.state = media_failure_state(job.state, &error);
                        job.error = Some(error);
                        Ok(())
                    })?;
                }
            }
            (JoinedKind::MediaV2, StoredJob::MediaV2(job)) => {
                if job.state == MediaJobState::Publishing {
                    if job.has_uncertain_process_lifetime() {
                        return Ok(());
                    }
                    if entry.uncertain {
                        self.store.advance_mixed_job(
                            id,
                            MediaJobState::Publishing,
                            Some(entry.failure()),
                        )?;
                    } else {
                        self.reconcile_mixed_job(&job)?;
                    }
                } else if !job.state.terminal() {
                    let error = entry.failure();
                    let state = media_failure_state(job.state, &error);
                    self.store.advance_mixed_job(id, state, Some(error))?;
                }
            }
            _ => {
                return Err(DomainError::new(
                    "INVALID_RECORD",
                    "Dispatcher job identity changed",
                ));
            }
        }
        Ok(())
    }

    fn settle_joined_legacy(
        &self,
        job: &Job,
        entry: &JoinedMediaSettlement,
        required_nvidia: bool,
    ) -> Result<()> {
        if let Some(binding) = &entry.exact_legacy_plan {
            let failure = entry.failure();
            let (plan_sha256, provisional, terminal) = binding.validate(&failure);
            if matches_late_failure(job, &entry.id, plan_sha256, &failure, &terminal) {
                return Ok(());
            }
            #[cfg(test)]
            self.dispatch_fault(FAIL_LEGACY_SETTLEMENT)?;
            self.store.update_job(&entry.id, |job| {
                if !matches_late_nvidia_attempt(job, &entry.id, plan_sha256)
                    || job
                        .error
                        .as_ref()
                        .is_some_and(|error| provisional != Some(error.code.as_str()))
                {
                    return Err(late_attempt_changed());
                }
                job.state = terminal;
                job.error = Some(failure);
                Ok(())
            })?;
            return Ok(());
        }
        if job.state.terminal() {
            return Ok(());
        }
        if job.state == JobState::Publishing {
            if job.error.as_ref().is_some_and(process_lifetime_uncertain) {
                return Ok(());
            }
            if entry.uncertain {
                self.store.update_job(&job.id, |job| {
                    job.error = Some(entry.failure());
                    Ok(())
                })?;
                return Ok(());
            }
            return self.reconcile(job);
        }
        #[cfg(test)]
        self.dispatch_fault(FAIL_LEGACY_SETTLEMENT)?;
        self.store.update_job(&job.id, |job| {
            match &entry.failure {
                Some(error) => {
                    job.state = if error.code == "CANCELLED" {
                        JobState::Cancelled
                    } else {
                        JobState::Failed
                    };
                    job.error = Some(error.clone());
                }
                None if required_nvidia => {
                    job.state = JobState::Failed;
                    job.error = Some(DomainError::new(
                        "VERIFICATION_REQUIRED",
                        "NVIDIA execution produced no verified artifact",
                    ));
                }
                None => {
                    job.state = JobState::Skipped;
                    job.verification = Some("Explicit no-match policy produced no artifact".into());
                }
            }
            Ok(())
        })?;
        Ok(())
    }

    fn release_joined_worker(&self, entry: &Arc<JoinedMediaSettlement>, retry: bool) -> bool {
        let id = entry.id.as_str();
        let retained = {
            // schedule takes these locks in the same order. It sees either the
            // original cancellation token or the joined settlement entry.
            let mut tokens = self
                .cancellations
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            let retained = retry
                && self
                    .media_settlements
                    .lock()
                    .is_ok_and(|mut entries| retain_settlement(&mut entries, id, || entry.clone()));
            if retry && !retained {
                // The dispatcher keeps the same joined result, token and
                // Pending guard when the bounded retry queue cannot take them.
                return false;
            }
            tokens.remove(id);
            retained
        };
        let _ = self.events.send(id.to_owned());
        if retained {
            self.request_dispatch_recovery();
        }
        true
    }

    pub(super) async fn finish_joined_media(
        self: &Arc<Self>,
        id: String,
        mixed: bool,
        outcome: Result<()>,
        uncertain: bool,
        pending: Pending,
    ) {
        let kind = if mixed {
            JoinedKind::MediaV2
        } else {
            JoinedKind::MediaV1
        };
        self.finish_joined(id, kind, outcome, uncertain, pending, None)
            .await;
    }

    pub(in crate::runtime) async fn finish_joined_legacy(
        self: &Arc<Self>,
        id: String,
        required_nvidia: bool,
        outcome: Result<()>,
        uncertain: bool,
        pending: Pending,
        late_nvidia_plan: Option<String>,
    ) -> bool {
        self.finish_joined(
            id,
            JoinedKind::Legacy { required_nvidia },
            outcome,
            uncertain,
            pending,
            late_nvidia_plan.map(ExactLegacyPlan::Nvidia),
        )
        .await
    }

    #[cfg(any(target_os = "linux", windows))]
    pub(in crate::runtime) async fn finish_joined_legacy_progress(
        self: &Arc<Self>,
        id: String,
        plan_sha256: String,
        failure: DomainError,
        pending: Pending,
    ) -> bool {
        self.finish_joined(
            id,
            JoinedKind::Legacy {
                required_nvidia: false,
            },
            Err(failure),
            false,
            pending,
            Some(ExactLegacyPlan::QueuedProgress(plan_sha256)),
        )
        .await
    }

    async fn finish_joined(
        self: &Arc<Self>,
        id: String,
        kind: JoinedKind,
        outcome: Result<()>,
        uncertain: bool,
        pending: Pending,
        exact_legacy_plan: Option<ExactLegacyPlan>,
    ) -> bool {
        let entry = Arc::new(JoinedMediaSettlement {
            id,
            kind,
            failure: outcome.err(),
            uncertain,
            exact_legacy_plan,
            _pending: pending,
        });
        let mut delay = RETRY_DELAY;
        loop {
            let service = self.clone();
            let check = entry.clone();
            let result = tokio::task::spawn_blocking(move || service.settle_joined(&check))
                .await
                .map_err(|error| DomainError::new("WORKER_FAILED", error.to_string()))
                .flatten();
            let settled = result.is_ok();
            let retry = result.as_ref().is_err_and(retryable);
            if let Err(error) = result {
                tracing::error!(code=%error.code, job_id=%entry.id, "Joined execution settlement failed");
            }
            // Keep the dispatcher permit and reversible owner gate with this
            // exact proved closure while the same durable write is retryable.
            let retain_here = retry && entry.exact_legacy_plan.is_some() && !self.heavy.is_closed();
            if !retain_here && self.release_joined_worker(&entry, retry) {
                return settled;
            }
            tokio::time::sleep(delay).await;
            delay = delay.saturating_mul(2).min(MAX_RETRY_DELAY);
        }
    }

    pub(super) fn retry_joined_media(&self) {
        let Ok(_admission) = self.ordinary_admission() else {
            return;
        };
        let Ok(mut entries) = self.media_settlements.lock() else {
            return;
        };
        let Some(entry) = entries.pop_front() else {
            return;
        };
        // Keep the ID present during the attempt so live queue discovery cannot
        // schedule it, even if the first store observation failed before launch.
        entries.push_back(entry.clone());
        drop(entries);
        let result = self.settle_joined(&entry);
        if result.as_ref().is_err_and(retryable) {
            return;
        }
        if let Err(error) = result {
            tracing::error!(code=%error.code, job_id=%entry.id, "Joined settlement needs owner attention");
        }
        if let Ok(mut entries) = self.media_settlements.lock() {
            entries.retain(|pending| pending.id != entry.id);
        }
        let _ = self.events.send(entry.id.clone());
    }
}

#[cfg(test)]
pub(super) fn exercise_cold_publication_admission(service: &Service, id: &str, busy: DomainError) {
    let _admission = service.maintenance.write().unwrap();
    let initial = service.pending.load(Ordering::Acquire);
    let untouched = DomainError::new("TREE_SETTLEMENT_UNCERTAIN", "Unsettled fixture child");
    assert_eq!(
        service
            .retain_cold_mixed_publication(id, Err(untouched))
            .unwrap_err()
            .code,
        "TREE_SETTLEMENT_UNCERTAIN"
    );
    assert!(!service.has_joined_media_settlement(id).unwrap());
    for error in [
        busy,
        DomainError::new("FILESYSTEM_ERROR", "Unconfirmed proof permissions"),
    ] {
        service
            .retain_cold_mixed_publication(id, Err(error))
            .unwrap();
    }
    assert!(service.has_joined_media_settlement(id).unwrap());
    assert!(service.require_fresh_execution().is_ok());
    assert!(!service.heavy.is_closed());
    assert_eq!(service.pending.load(Ordering::Acquire), initial + 1);
    let mut entries = service.media_settlements.lock().unwrap();
    let matching = entries.iter().find(|entry| entry.id == id).unwrap();
    assert!(matches!(matching.kind, JoinedKind::MediaV2));
    assert!(!matching.uncertain && matching.failure.is_none());
    assert_eq!(entries.iter().filter(|entry| entry.id == id).count(), 1);
    entries.retain(|entry| entry.id != id);
    assert_eq!(service.pending.load(Ordering::Acquire), initial);
}

#[cfg(test)]
pub(super) async fn exercise_recoverable_nvidia_completion(service: &Arc<Service>, template: &Job) {
    let mut job = template.clone();
    job.id = Uuid::new_v4().to_string();
    let key = named("job", &job.id).unwrap();
    service.store.put(&key, &job).unwrap();
    let permit = service.heavy.clone().acquire_owned().await.unwrap();
    assert!(service.hold_late_nvidia_quarantine().await);
    let failure = DomainError::new("PROCESS_FAILED", "Exact joined native failure fixture");
    service.pending.fetch_add(1, Ordering::AcqRel);
    assert!(
        !service
            .finish_joined_legacy(
                job.id.clone(),
                true,
                Err(failure.clone()),
                false,
                Pending(service.pending.clone()),
                Some("0".repeat(64)),
            )
            .await
    );
    assert_eq!(service.store.inspect_job(&job.id).unwrap().state, job.state);
    service
        .dispatch_faults
        .store(FAIL_LEGACY_SETTLEMENT, Ordering::Release);
    service.pending.fetch_add(1, Ordering::AcqRel);
    assert!(
        service
            .finish_joined_legacy(
                job.id.clone(),
                true,
                Err(failure),
                false,
                Pending(service.pending.clone()),
                Some(job.plan.hash.clone()),
            )
            .await
    );
    assert_eq!(service.dispatch_faults.load(Ordering::Acquire), 0);
    assert_eq!(
        service.store.inspect_job(&job.id).unwrap().state,
        JobState::Failed
    );
    assert!(!service.has_joined_media_settlement(&job.id).unwrap());
    assert!(service.execution_quarantined.load(Ordering::Acquire));
    assert!(!service.heavy.is_closed());
    assert!(service.release_late_nvidia_quarantine().await);
    drop(permit);
    assert!(service.heavy.try_acquire().is_ok());
    service.store.remove(&key).unwrap();
    #[cfg(any(target_os = "linux", windows))]
    exercise_queued_progress_commit(service, template).await;
}

#[cfg(all(test, any(target_os = "linux", windows)))]
async fn exercise_queued_progress_commit(service: &Arc<Service>, template: &Job) {
    let mut running = template.clone();
    for (code, expected) in [
        ("PROCESS_TIMEOUT", JobState::Failed),
        ("CANCELLED", JobState::Cancelled),
    ] {
        running.id = Uuid::new_v4().to_string();
        let key = named("job", &running.id).unwrap();
        service.store.put(&key, &running).unwrap();
        let permit = service.heavy.clone().acquire_owned().await.unwrap();
        assert!(service.hold_late_nvidia_quarantine().await);
        let failure = DomainError::new(
            code,
            "Fixture outcome after the exact queued callback joined",
        );
        for (reviewed, valid) in [("0".repeat(64), false), (running.plan.hash.clone(), true)] {
            service.pending.fetch_add(1, Ordering::AcqRel);
            assert_eq!(
                service
                    .finish_joined_legacy_progress(
                        running.id.clone(),
                        reviewed,
                        failure.clone(),
                        Pending(service.pending.clone())
                    )
                    .await,
                valid
            );
            let durable = service.store.inspect_job(&running.id).unwrap();
            assert_eq!(
                durable.state,
                if valid {
                    expected.clone()
                } else {
                    JobState::Running
                }
            );
            assert!(durable.artifact.is_none() && durable.native_nvidia_closure.is_none());
        }
        assert!(service.release_late_nvidia_quarantine().await);
        drop(permit);
        service.store.remove(&key).unwrap();
    }
}

#[cfg(test)]
pub(super) async fn exercise_joined_retry_custody(service: &Arc<Service>) {
    let id = Uuid::new_v4().to_string();
    let mut events = service.events.subscribe();
    {
        let _admission = service.maintenance.write().unwrap();
        service.pending.fetch_add(1, Ordering::AcqRel);
        service
            .cancellations
            .lock()
            .unwrap()
            .insert(id.clone(), CancellationToken::new());
        let entry = Arc::new(JoinedMediaSettlement {
            id: id.clone(),
            kind: JoinedKind::MediaV1,
            failure: None,
            uncertain: false,
            exact_legacy_plan: None,
            _pending: Pending(service.pending.clone()),
        });
        assert!(service.release_joined_worker(&entry, true));
        drop(entry);
        assert!(service.has_joined_media_settlement(&id).unwrap());
        assert!(!service.cancellations.lock().unwrap().contains_key(&id));
        service.schedule(id.clone()).unwrap();
        assert_eq!(service.pending.load(Ordering::Acquire), 1);
        assert_eq!(events.try_recv().unwrap(), id);
    }
    // No durable row remains. The fixed owner worker should settle the held ID
    // as absent and release the original count without starting a renderer.
    let resolved = tokio::time::timeout(Duration::from_secs(5), events.recv())
        .await
        .unwrap()
        .unwrap();
    assert_eq!(resolved, id);
    tokio::time::timeout(Duration::from_secs(5), async {
        while service.pending.load(Ordering::Acquire) != 0 {
            tokio::task::yield_now().await;
        }
    })
    .await
    .unwrap();
    assert!(!service.has_joined_media_settlement(&id).unwrap());
    assert!(!service.cancellations.lock().unwrap().contains_key(&id));
}

#[cfg(test)]
pub(super) async fn exercise_quarantined_joined_retry(service: &Arc<Service>, publishing: &Job) {
    let mut publishing = publishing.clone();
    publishing.id = "retained-joined-publisher".into();
    service
        .store
        .put(&format!("job/{}", publishing.id), &publishing)
        .unwrap();
    service.quarantine_execution_async().await;
    let mixed_id = Uuid::new_v4().to_string();
    let mut events = service.events.subscribe();
    {
        let _admission = service.maintenance.write().unwrap();
        let entry = |id: String, kind| {
            service.pending.fetch_add(1, Ordering::AcqRel);
            Arc::new(JoinedMediaSettlement {
                id,
                kind,
                failure: None,
                uncertain: false,
                exact_legacy_plan: None,
                _pending: Pending(service.pending.clone()),
            })
        };
        let legacy = entry(
            publishing.id.clone(),
            JoinedKind::Legacy {
                required_nvidia: false,
            },
        );
        assert!(service.release_joined_worker(&legacy, true));
        {
            let mut entries = service.media_settlements.lock().unwrap();
            for index in 1..MAX_QUEUE {
                entries.push_back(entry(format!("queue-filler-{index}"), JoinedKind::MediaV1));
            }
        }
        service
            .cancellations
            .lock()
            .unwrap()
            .insert(mixed_id.clone(), CancellationToken::new());
        let mixed = entry(mixed_id.clone(), JoinedKind::MediaV2);
        assert!(!service.release_joined_worker(&mixed, true));
        assert!(
            service
                .cancellations
                .lock()
                .unwrap()
                .contains_key(&mixed_id)
        );
        assert!(!service.has_joined_media_settlement(&mixed_id).unwrap());
        assert_eq!(service.pending.load(Ordering::Acquire), MAX_QUEUE + 2);
        service.media_settlements.lock().unwrap().truncate(1);
        assert!(service.release_joined_worker(&mixed, true));
        assert!(
            !service
                .cancellations
                .lock()
                .unwrap()
                .contains_key(&mixed_id)
        );
        assert!(service.has_joined_media_settlement(&mixed_id).unwrap());
    }
    // The known joined publisher and the absent joined MediaV2 ID both retire.
    // Neither result can reopen the owner's permanently quarantined capacity.
    for expected in [&publishing.id, &mixed_id, &publishing.id, &mixed_id] {
        let observed = tokio::time::timeout(Duration::from_secs(5), events.recv())
            .await
            .unwrap()
            .unwrap();
        assert_eq!(&observed, expected);
    }
    let job = service.store.inspect_job(&publishing.id).unwrap();
    assert_eq!(job.state, JobState::Interrupted);
    assert_eq!(job.error.unwrap().code, "PUBLICATION_UNCONFIRMED");
    tokio::time::timeout(Duration::from_secs(5), async {
        while service.pending.load(Ordering::Acquire) != 1 {
            tokio::task::yield_now().await;
        }
    })
    .await
    .unwrap();
    assert!(!service.has_media_retries());
    assert!(service.execution_quarantined.load(Ordering::Acquire));
    assert!(service.heavy.is_closed());
}
