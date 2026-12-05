//! Run and revoke accepted single-media jobs.
use super::*;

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
    pub(super) async fn run_legacy_scheduled(
        self: &Arc<Self>,
        id: String,
        token: CancellationToken,
        required_nvidia: bool,
    ) -> bool {
        let service = self.clone();
        let start = service.clone();
        let job_id = id.clone();
        let started = tokio::task::spawn_blocking(move || {
            let _guard = start.mutation.lock().map_err(|_| lock_error())?;
            let job = start.store.inspect_job(&job_id)?;
            if job.state.terminal() {
                return Ok(None);
            }
            start.store.execution_allowed(&job_id)?;
            start.validate_job_paths(&job)?;
            start
                .store
                .transition_job(&job_id, JobState::Queued, JobState::Running)
                .map(Some)
        })
        .await;
        let outcome = match started {
            Ok(Ok(Some(job))) => {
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
                        if required_nvidia {
                            #[cfg(all(windows, target_arch = "x86_64"))]
                            {
                                engine
                                    .execute_nvidia_observed(&job.plan, token, &id, observer)
                                    .await
                                    .map(|_| ())
                            }
                            #[cfg(not(all(windows, target_arch = "x86_64")))]
                            {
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
            Ok(Ok(None)) => Ok(()),
            Ok(Err(error)) => Err(error),
            Err(error) => Err(DomainError::new("WORKER_FAILED", error.to_string())),
        };
        let uncertain = required_nvidia
            && outcome
                .as_ref()
                .is_err_and(scheduler::process_lifetime_uncertain);
        if uncertain {
            service.quarantine_execution();
        }
        let finish = service.clone();
        let finish_id = id.clone();
        let _ = tokio::task::spawn_blocking(move || {
            let _guard = finish.mutation.lock().map_err(|_| lock_error())?;
            let job = finish.store.inspect_job(&finish_id)?;
            if !job.state.terminal() {
                if job.state == JobState::Publishing {
                    if !uncertain {
                        finish.reconcile(&job)?;
                    }
                } else {
                    finish.store.update_job(&finish_id, |job| {
                        match outcome {
                            Ok(()) if required_nvidia => {
                                job.state = JobState::Failed;
                                job.error = Some(DomainError::new(
                                    "VERIFICATION_REQUIRED",
                                    "NVIDIA execution produced no verified artifact",
                                ));
                            }
                            Ok(()) => {
                                job.state = JobState::Skipped;
                                job.verification =
                                    Some("Explicit no-match policy produced no artifact".into());
                            }
                            Err(error) => {
                                job.state = if error.code == "CANCELLED" {
                                    JobState::Cancelled
                                } else {
                                    JobState::Failed
                                };
                                job.error = Some(error);
                            }
                        }
                        Ok(())
                    })?;
                }
            }
            finish
                .cancellations
                .lock()
                .map_err(|_| lock_error())?
                .remove(&finish_id);
            let _ = finish.events.send(finish_id);
            Ok::<_, DomainError>(())
        })
        .await;
        uncertain
    }
    pub(super) fn cancel_revoked(&self) -> Result<()> {
        let tokens = self
            .cancellations
            .lock()
            .map_err(|_| lock_error())?
            .iter()
            .map(|(id, token)| (id.clone(), token.clone()))
            .collect::<Vec<_>>();
        for (id, token) in tokens {
            if self.store.execution_allowed(&id).is_err() {
                let job = self.store.inspect_execution(&id)?;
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
        }
        Ok(())
    }
}
