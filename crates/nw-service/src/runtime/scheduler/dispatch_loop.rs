//! Run the owner's fixed queue without dropping accepted work during a reversible hold.
use super::*;

impl Service {
    pub(in crate::runtime) fn start_dispatcher(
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
                        service.release_dispatch_claim(&id);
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
                let outcome = match kind {
                    StoredJob::Legacy(job) => {
                        let required_nvidia = nvidia::required_device(&job.plan).is_some();
                        service
                            .with_dispatch_launch_admission(service.run_legacy_scheduled(
                                id.clone(),
                                token,
                                required_nvidia,
                                pending,
                            ))
                            .await
                    }
                    StoredJob::MediaV1(_) | StoredJob::MediaV2(_) => {
                        service
                            .run_queued_media(id.clone(), token, mixed, pending)
                            .await
                    }
                };
                match outcome {
                    DispatchOutcome::Settled => {}
                    DispatchOutcome::Quarantined => {
                        permit.forget();
                        break;
                    }
                    DispatchOutcome::Deferred(read_error) => {
                        service.release_dispatch_claim(&id);
                        drop(permit);
                        if service.heavy.is_closed() {
                            break;
                        }
                        if let Some(error) = read_error {
                            tracing::warn!(code=%error.code, job_id=%id, "Queued work read unavailable before preparation");
                            tokio::time::sleep(RETRY_DELAY).await;
                        }
                        // The native completion also requests recovery when it
                        // opens the gate. Cover a release that raced this claim.
                        if service.require_fresh_execution().is_ok() {
                            service.request_dispatch_recovery();
                        }
                    }
                }
            }
        });
    }

    fn release_dispatch_claim(&self, id: &str) {
        if let Ok(mut tokens) = self.cancellations.lock() {
            tokens.remove(id);
        }
    }

    async fn run_queued_media(
        self: &Arc<Self>,
        id: String,
        token: CancellationToken,
        mixed: bool,
        pending: Pending,
    ) -> DispatchOutcome {
        let dispatched = self
            .with_dispatch_launch_admission(async {
                if mixed {
                    self.run_mixed_job(&id, token).await
                } else {
                    self.run_media_job(&id, token).await
                }
            })
            .await;
        let outcome = match dispatched {
            Ok(MediaDispatch::Deferred) => return DispatchOutcome::Deferred(None),
            Ok(MediaDispatch::RetryRead(error)) => {
                return DispatchOutcome::Deferred(Some(error));
            }
            Ok(MediaDispatch::Completed) => Ok(()),
            Err(error) => Err(error),
        };
        let uncertain = outcome.as_ref().is_err_and(process_lifetime_uncertain);
        if uncertain {
            self.quarantine_execution_async().await;
        }
        self.finish_joined_media(id, mixed, outcome, uncertain, pending)
            .await;
        if uncertain {
            DispatchOutcome::Quarantined
        } else {
            DispatchOutcome::Settled
        }
    }
}
