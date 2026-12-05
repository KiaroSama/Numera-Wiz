//! Run and revoke accepted single-media jobs.
use super::*;
use nw_domain::media_execution::StoredJob;

#[cfg(test)]
pub(super) const FAIL_LEGACY_START_READ: u64 = 16;

enum LegacyStartFailure {
    ReadUnavailable(DomainError),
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
    fn start_legacy_job(&self, id: &str) -> std::result::Result<Option<Job>, LegacyStartFailure> {
        let _guard = self.mutation.lock().map_err(|_| lock_error())?;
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
            return Ok(None);
        }
        self.store.execution_allowed(id)?;
        self.validate_job_paths(&job)?;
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
    ) -> Result<Option<Job>> {
        let mut retry_read = true;
        loop {
            let start = self.clone();
            let job_id = id.to_owned();
            let attempt = tokio::task::spawn_blocking(move || start.start_legacy_job(&job_id))
                .await
                .map_err(|error| DomainError::new("WORKER_FAILED", error.to_string()))?;
            match attempt {
                Ok(started) => return Ok(started),
                Err(LegacyStartFailure::ReadUnavailable(error))
                    if retry_read && !self.execution_quarantined.load(Ordering::Acquire) =>
                {
                    retry_read = false;
                    tracing::warn!(code=%error.code, job_id=%id, "Legacy job read unavailable before start");
                    tokio::select! {
                        biased;
                        () = token.cancelled() => return Err(error),
                        () = tokio::time::sleep(scheduler::RETRY_DELAY) => {}
                    }
                    if token.is_cancelled() || self.execution_quarantined.load(Ordering::Acquire) {
                        return Err(error);
                    }
                }
                Err(
                    LegacyStartFailure::ReadUnavailable(error)
                    | LegacyStartFailure::Rejected(error),
                ) => {
                    return Err(error);
                }
            }
        }
    }

    pub(super) async fn run_legacy_scheduled(
        self: &Arc<Self>,
        id: String,
        token: CancellationToken,
        required_nvidia: bool,
        pending: Pending,
    ) -> bool {
        let service = self.clone();
        let outcome = match self.start_legacy_with_read_retry(&id, &token).await {
            Ok(Some(job)) => {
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
            Ok(None) => Ok(()),
            Err(error) => Err(error),
        };
        let uncertain = required_nvidia
            && outcome
                .as_ref()
                .is_err_and(scheduler::process_lifetime_uncertain);
        if uncertain {
            service.quarantine_execution_async().await;
        }
        service
            .finish_joined_legacy(id, required_nvidia, outcome, uncertain, pending)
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
