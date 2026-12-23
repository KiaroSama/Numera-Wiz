//! Run the accepted Legacy work under its original queued admission.
use super::*;

impl Service {
    pub(in crate::runtime) async fn run_legacy_scheduled(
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
        #[cfg(any(target_os = "linux", windows))]
        let mut joined_progress = None;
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
                let fence_service = service.clone();
                let fence_job = id.clone();
                let fencer: nw_engine::ReviewedReplacementFencer =
                    Arc::new(move |publication, plan_sha256, target| {
                        let service = fence_service.clone();
                        let job = fence_job.clone();
                        Box::pin(async move {
                            tokio::task::spawn_blocking(move || {
                                service.commit_reviewed_replacement_fence(
                                    &job,
                                    &publication,
                                    &plan_sha256,
                                    &target,
                                )
                            })
                            .await
                            .map_err(|error| DomainError::new("WORKER_FAILED", error.to_string()))?
                        })
                    });
                let execution = nw_engine::with_reviewed_replacement_fence(
                    fencer,
                    Box::pin(async {
                        match service.engine() {
                            Ok(engine) => {
                                if let Some(late) = late.as_ref() {
                                    #[cfg(all(windows, target_arch = "x86_64"))]
                                    {
                                        service
                                            .owner_launch_admission()
                                            .with_nvidia_late_settlement(late.clone())
                                            .scope(Box::pin(engine.execute_nvidia_observed(
                                                &job.plan, token, &id, observer,
                                            )))
                                            .await
                                            .map(|_| ())
                                    }
                                    #[cfg(not(all(windows, target_arch = "x86_64")))]
                                    {
                                        let _ = late;
                                        Err(nw_domain::avc_export::unavailable_gpu_route())
                                    }
                                } else {
                                    #[cfg(any(target_os = "linux", windows))]
                                    {
                                        let (outcome, late) =
                                            Box::pin(engine.execute_queued_legacy_software(
                                                &job.plan, token, &id, observer,
                                            ))
                                            .await;
                                        joined_progress =
                                            late.map(|proof| (job.plan.hash.clone(), proof));
                                        outcome
                                    }
                                    #[cfg(not(any(target_os = "linux", windows)))]
                                    {
                                        Box::pin(
                                            engine
                                                .execute_observed(&job.plan, token, &id, observer),
                                        )
                                        .await
                                        .map(|_| ())
                                    }
                                }
                            }
                            Err(error) => Err(error),
                        }
                    }),
                );
                #[cfg(target_os = "linux")]
                {
                    let rollback_service = self.clone();
                    let rollback_job = id.clone();
                    let recorder: nw_engine::ReviewedReplacementRollbackRecorder =
                        Arc::new(move |publication, plan_sha256, target, staged| {
                            if publication.job_id != rollback_job {
                                return Err(DomainError::new(
                                    "PUBLICATION_UNCONFIRMED",
                                    "Rollback intent belongs to another queued job",
                                ));
                            }
                            rollback_service.store.begin_reviewed_replacement_rollback(
                                publication,
                                plan_sha256,
                                target,
                                staged,
                            )
                        });
                    nw_engine::with_reviewed_replacement_rollback(recorder, execution).await
                }
                #[cfg(not(target_os = "linux"))]
                {
                    execution.await
                }
            }
            Ok(None) => Ok(()),
            Err(LegacyStartFailure::Deferred) => return DispatchOutcome::Deferred(None),
            Err(LegacyStartFailure::ReadUnavailable(error)) => {
                return DispatchOutcome::Deferred(Some(error));
            }
            Err(LegacyStartFailure::Rejected(error)) => Err(error),
        };
        #[cfg(any(target_os = "linux", windows))]
        if let Some((reviewed, proof)) = joined_progress {
            return service
                .finish_joined_software_progress(id, reviewed, proof, pending)
                .await;
        }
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
    #[cfg(any(target_os = "linux", windows))]
    async fn finish_joined_software_progress(
        self: &Arc<Self>,
        id: String,
        reviewed: String,
        proof: nw_engine::JoinedQueuedProgress,
        pending: Pending,
    ) -> DispatchOutcome {
        let failure = proof.into_failure();
        let terminal = if failure.code == "CANCELLED" {
            JobState::Cancelled
        } else {
            JobState::Failed
        };
        let reversible = self.hold_late_nvidia_quarantine().await;
        let settled = self
            .finish_joined_legacy_progress(id.clone(), reviewed.clone(), failure.clone(), pending)
            .await;
        if reversible
            && settled
            && self
                .confirm_late_failure(&id, &reviewed, &failure, terminal)
                .await
            && self.release_late_nvidia_quarantine().await
        {
            self.request_dispatch_recovery();
            DispatchOutcome::Settled
        } else {
            self.quarantine_execution_async().await;
            DispatchOutcome::Quarantined
        }
    }
}
