//! Owner-side completion and bounded retry for joined execution workers.
use super::{media_failure_state, recovery_retryable, *};
use nw_domain::media_execution::MAX_QUEUE;

#[cfg(test)]
pub(super) const FAIL_LEGACY_SETTLEMENT: u64 = 8;

#[derive(Clone, Copy)]
enum JoinedKind {
    Legacy { required_nvidia: bool },
    MediaV1,
    MediaV2,
}

impl JoinedKind {
    fn legacy(self) -> bool {
        matches!(self, Self::Legacy { .. })
    }
}

pub(in crate::runtime) struct JoinedMediaSettlement {
    id: String,
    kind: JoinedKind,
    failure: Option<DomainError>,
    uncertain: bool,
    _pending: Pending,
}

fn retryable(error: &DomainError) -> bool {
    recovery_retryable(error)
        || matches!(
            error.code.as_str(),
            "PUBLICATION_CLAIM_UNAVAILABLE" | "SOURCE_CHANGED" | "TARGET_CHANGED"
        )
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

    fn settle_joined(&self, entry: &JoinedMediaSettlement) -> Result<()> {
        let _guard = self.mutation.lock().map_err(|_| lock_error())?;
        let id = entry.id.as_str();
        let job = match self.store.inspect_execution(id) {
            Ok(job) => job,
            Err(error) if error.code == "OBJECT_NOT_FOUND" => return Ok(()),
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
                if job.state == MediaJobState::Publishing && !entry.uncertain {
                    self.reconcile_media(&job)?;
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
                if job.state == MediaJobState::Publishing && !entry.uncertain {
                    self.reconcile_mixed_job(&job)?;
                } else if !job.state.terminal() && job.state != MediaJobState::Publishing {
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
        if job.state.terminal() {
            return Ok(());
        }
        if job.state == JobState::Publishing {
            return if entry.uncertain {
                Ok(())
            } else {
                self.reconcile(job)
            };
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
                && self.media_settlements.lock().is_ok_and(|mut entries| {
                    if entries.iter().any(|pending| pending.id == id) {
                        return true;
                    }
                    if entries.len() >= MAX_QUEUE {
                        return false;
                    }
                    entries.push_back(entry.clone());
                    true
                });
            if retry && !retained && entry.kind.legacy() {
                // The dispatcher keeps the same joined result, token and
                // Pending guard when the bounded retry queue cannot take them.
                return false;
            }
            tokens.remove(id);
            retained
        };
        if retry && !retained {
            tracing::error!(job_id=%id, "Joined settlement could not acquire its bounded retry slot");
        }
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
        self.finish_joined(id, kind, outcome, uncertain, pending)
            .await;
    }

    pub(in crate::runtime) async fn finish_joined_legacy(
        self: &Arc<Self>,
        id: String,
        required_nvidia: bool,
        outcome: Result<()>,
        uncertain: bool,
        pending: Pending,
    ) {
        self.finish_joined(
            id,
            JoinedKind::Legacy { required_nvidia },
            outcome,
            uncertain,
            pending,
        )
        .await;
    }

    async fn finish_joined(
        self: &Arc<Self>,
        id: String,
        kind: JoinedKind,
        outcome: Result<()>,
        uncertain: bool,
        pending: Pending,
    ) {
        let entry = Arc::new(JoinedMediaSettlement {
            id,
            kind,
            failure: outcome.err(),
            uncertain,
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
            let retry = result.as_ref().is_err_and(retryable)
                && (kind.legacy()
                    || !uncertain && !self.execution_quarantined.load(Ordering::Acquire));
            if let Err(error) = result {
                tracing::error!(code=%error.code, job_id=%entry.id, "Joined execution settlement remains retained");
            }
            if self.release_joined_worker(&entry, retry) {
                break;
            }
            tokio::time::sleep(delay).await;
            delay = delay.saturating_mul(2).min(MAX_RETRY_DELAY);
        }
    }

    pub(super) fn retry_joined_media(&self) {
        let quarantined = self.execution_quarantined.load(Ordering::Acquire);
        if quarantined && let Ok(mut entries) = self.media_settlements.lock() {
            entries.retain(|entry| entry.kind.legacy());
        }
        let Ok(_admission) = self.ordinary_admission() else {
            return;
        };
        let Ok(mut entries) = self.media_settlements.lock() else {
            return;
        };
        let index = entries
            .iter()
            .position(|entry| !quarantined || entry.kind.legacy() && entry.uncertain);
        let Some(entry) = index.and_then(|index| entries.remove(index)) else {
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
