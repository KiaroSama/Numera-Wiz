//! Owner-side completion and bounded retry for joined media workers.
use super::{media_failure_state, recovery_retryable, *};
use nw_domain::media_execution::MAX_QUEUE;

pub(in crate::runtime) struct JoinedMediaSettlement {
    id: String,
    mixed: bool,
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

    fn settle_joined_media(&self, entry: &JoinedMediaSettlement) -> Result<()> {
        let _guard = self.mutation.lock().map_err(|_| lock_error())?;
        let id = entry.id.as_str();
        let job = match self.store.inspect_execution(id) {
            Ok(job) => job,
            Err(error) if error.code == "OBJECT_NOT_FOUND" => return Ok(()),
            Err(error) => return Err(error),
        };
        if job.id() != id || entry.mixed != matches!(&job, StoredJob::MediaV2(_)) {
            return Err(DomainError::new(
                "INVALID_RECORD",
                "Media dispatcher identity changed",
            ));
        }
        match job {
            StoredJob::MediaV1(job) => {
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
            StoredJob::MediaV2(job) => {
                if job.state == MediaJobState::Publishing && !entry.uncertain {
                    self.reconcile_mixed_job(&job)?;
                } else if !job.state.terminal() && job.state != MediaJobState::Publishing {
                    let error = entry.failure();
                    let state = media_failure_state(job.state, &error);
                    self.store.advance_mixed_job(id, state, Some(error))?;
                }
            }
            StoredJob::Legacy(_) => {
                return Err(DomainError::new(
                    "INVALID_RECORD",
                    "Media dispatcher identity changed",
                ));
            }
        }
        Ok(())
    }

    fn release_media_worker(&self, entry: Arc<JoinedMediaSettlement>, retry: bool) {
        let id = entry.id.clone();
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
                    entries.push_back(entry);
                    true
                });
            tokens.remove(&id);
            retained
        };
        if retry && !retained {
            tracing::error!(job_id=%id, "Media settlement could not acquire its bounded retry slot");
        }
        let _ = self.events.send(id);
        if retained {
            self.request_dispatch_recovery();
        }
    }

    pub(super) async fn finish_joined_media(
        self: &Arc<Self>,
        id: String,
        mixed: bool,
        outcome: Result<()>,
        uncertain: bool,
        pending: Pending,
    ) {
        let entry = Arc::new(JoinedMediaSettlement {
            id,
            mixed,
            failure: outcome.err(),
            uncertain,
            _pending: pending,
        });
        let service = self.clone();
        let check = entry.clone();
        let result = tokio::task::spawn_blocking(move || service.settle_joined_media(&check))
            .await
            .map_err(|error| DomainError::new("WORKER_FAILED", error.to_string()))
            .flatten();
        let retry = result.as_ref().is_err_and(retryable)
            && !uncertain
            && !self.execution_quarantined.load(Ordering::Acquire);
        if let Err(error) = result {
            tracing::error!(code=%error.code, job_id=%entry.id, "Media execution settlement remains retained");
        }
        self.release_media_worker(entry, retry);
    }

    pub(super) fn retry_joined_media(&self) {
        if self.execution_quarantined.load(Ordering::Acquire) {
            if let Ok(mut entries) = self.media_settlements.lock() {
                entries.clear();
            }
            return;
        }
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
        let result = self.settle_joined_media(&entry);
        if result.as_ref().is_err_and(retryable) {
            return;
        }
        if let Err(error) = result {
            tracing::error!(code=%error.code, job_id=%entry.id, "Media settlement needs owner attention");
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
            mixed: false,
            failure: None,
            uncertain: false,
            _pending: Pending(service.pending.clone()),
        });
        service.release_media_worker(entry, true);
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
