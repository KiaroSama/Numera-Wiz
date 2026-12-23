//! Keep the original NVIDIA reservation with its admitted native phase.

use super::*;
use crate::{claims::NvidiaReservation, process::launch_admission::NvidiaLateProof};
use std::{
    panic::{AssertUnwindSafe, catch_unwind},
    sync::Mutex,
    time::Duration,
};
use tokio::sync::oneshot;

pub(super) struct Custody {
    pub(super) reservation: NvidiaReservation,
    pub(super) query_charge: Option<Box<dyn SessionCharge>>,
}

pub(super) struct Settled {
    pub(super) custody: Custody,
    pub(super) admitted: bool,
    pub(super) outcome: SessionResult<SessionOutput>,
}

struct OwnedPhase {
    client: Client,
    custody: Custody,
}

// The exact mailbox and reservation are armed before the first await. A
// cancelled caller can hand them off even when it never receives Retained.
struct Pending(Option<OwnedPhase>);

pub(super) async fn settle(
    client: SessionResult<Client>,
    custody: Custody,
    #[cfg(test)] admitted_signal: Option<tokio::sync::oneshot::Sender<()>>,
) -> Result<Settled> {
    let client = match client {
        Ok(client) => client,
        Err(failure) => {
            return Ok(Settled {
                custody,
                admitted: false,
                outcome: Err(failure),
            });
        }
    };
    let mut pending = Pending(Some(OwnedPhase { client, custody }));
    let phase = pending.0.as_mut().expect("armed NVIDIA phase");
    let (admitted, outcome) = match phase.client.phase(true).await {
        Ok(()) => {
            #[cfg(test)]
            if let Some(signal) = admitted_signal {
                let _ = signal.send(());
            }
            (true, phase.client.finish().await)
        }
        Err(failure) => (false, Err(failure)),
    };
    if let Err(failure) = &outcome
        && matches!(failure.settlement, Settlement::Retained(_))
    {
        return Err(error(
            "SESSION_SETTLEMENT_UNCERTAIN",
            &format!(
                "The owned NVIDIA session retained resources after {}",
                failure.cause.code
            ),
        ));
    }
    let OwnedPhase { custody, .. } = pending.0.take().expect("settled NVIDIA phase");
    Ok(Settled {
        custody,
        admitted,
        outcome,
    })
}

pub(super) fn lifetime_proved(closed: &ClosedSession) -> bool {
    (!closed.child_spawned() && closed.namespace_cleaned())
        || closed.failed_before_output_dispatch()
        || closed.native_child_settled()
}

pub(super) fn marker_proof_eligible(outcome: &SessionResult<SessionOutput>) -> bool {
    let closed = match outcome {
        Ok(done) => &done.closed,
        Err(SessionFailure {
            cause,
            settlement: Settlement::Closed(closed),
        }) if cause.code != "SESSION_CHARGE_CALLBACK_FAILED" => closed,
        Err(_) => return false,
    };
    closed.coordinator_joined() && lifetime_proved(closed)
}

pub(super) async fn settle_marker<T: Send + 'static>(
    reservation: NvidiaReservation,
    wait: Duration,
    proof_eligible: bool,
    settle: impl FnOnce(NvidiaReservation) -> Result<T> + Send + 'static,
) -> Result<T> {
    let owner = reservation.cleanup_owner();
    let (send, mut receive) = oneshot::channel();
    let late = Arc::new(Mutex::new(None));
    let worker_late = late.clone();
    owner.defer(move || {
        if let Err(outcome) = send.send(settle(reservation)) {
            finish_marker_proof(&worker_late, outcome);
        }
    });
    let uncertain = || {
        error(
            "GPU_RESERVATION_UNCERTAIN",
            "The NVIDIA reservation settlement did not finish",
        )
    };
    match tokio::time::timeout(wait, &mut receive).await {
        Ok(Ok(outcome)) => outcome,
        Ok(Err(_)) => Err(uncertain()),
        Err(_) => {
            let admission = if proof_eligible {
                launch_admission::current()
            } else {
                None
            };
            let Some(proof) = admission
                .as_ref()
                .and_then(launch_admission::OwnerLaunchAdmission::retain_nvidia_phase)
            else {
                return Err(uncertain());
            };
            *late
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner) = Some(proof);
            // If the worker delivered just before close, take that buffered
            // result here. Otherwise send returns ownership to the same worker.
            receive.close();
            if let Ok(outcome) = receive.try_recv() {
                finish_marker_proof(&late, outcome);
            }
            Err(error(
                "SESSION_SETTLEMENT_UNCERTAIN",
                "The original NVIDIA marker settlement is still retained",
            ))
        }
    }
}

fn finish_marker_proof<T>(late: &Mutex<Option<NvidiaLateProof>>, outcome: Result<T>) {
    let proof = late
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .take();
    if let Some(proof) = proof {
        match outcome {
            Ok(_) => proof.prove(Ok(())),
            Err(cause) if cause.code == "GPU_MARKER_CLEANUP_FAILED" => proof.prove(Err(cause)),
            Err(_) => (),
        }
    }
}

impl Drop for Pending {
    fn drop(&mut self) {
        let Some(mut phase) = self.0.take() else {
            return;
        };
        let id = phase.client.shared.id;
        let proof = phase
            .client
            .shared
            .launch_admission
            .as_ref()
            .and_then(launch_admission::OwnerLaunchAdmission::retain_nvidia_phase);
        phase.client.shared.cancel.cancel();
        let registry_charge_failed = registry::uncertain(id);
        let charge_retained = phase.custody.query_charge.as_mut().is_none_or(|charge| {
            catch_unwind(AssertUnwindSafe(|| charge.mark_uncertain())).is_ok()
        });
        if !charge_retained {
            tracing::error!(
                session = id.get(),
                "Retained NVIDIA query charge could not be marked"
            );
        }
        let proof = if charge_retained && !registry_charge_failed {
            proof
        } else {
            None
        };
        let owner = phase.custody.reservation.cleanup_owner();
        owner.defer(move || phase.settle_late(proof));
    }
}

impl OwnedPhase {
    fn settle_late(mut self, proof: Option<NvidiaLateProof>) {
        let id = self.client.shared.id;
        let (closed, registry_charge_released) = loop {
            // No new application admission or caller runtime is required.
            let _ = registry::reconcile();
            match self.client.take_finished() {
                Some(Ok(done)) => break (done.closed, true),
                Some(Err(SessionFailure {
                    settlement: Settlement::Closed(closed),
                    cause,
                })) => break (closed, cause.code != "SESSION_CHARGE_CALLBACK_FAILED"),
                Some(Err(_)) => {
                    tracing::error!(
                        session = id.get(),
                        "NVIDIA settlement lacked an exact closure"
                    );
                    return;
                }
                None => std::thread::sleep(Duration::from_millis(20)),
            }
        };
        if closed.id() != id || !closed.coordinator_joined() || !lifetime_proved(&closed) {
            tracing::error!(
                session = id.get(),
                "Retained NVIDIA lifetime still lacks closure proof"
            );
            return;
        }
        let Custody {
            reservation,
            query_charge,
        } = self.custody;
        let charge_released = query_charge.is_none_or(|charge| {
            catch_unwind(AssertUnwindSafe(|| charge.release(&closed))).is_ok()
        });
        if !charge_released {
            tracing::error!(
                session = id.get(),
                "Retained NVIDIA query charge could not be released"
            );
        }
        let removed = if closed.failed_before_output_dispatch() {
            reservation.discard_failed_start(&closed)
        } else {
            reservation.release(&closed).map(drop)
        };
        match &removed {
            Ok(()) => tracing::info!(session = id.get(), "Settled retained NVIDIA resources"),
            Err(cause) => tracing::error!(
                session = id.get(),
                code = %cause.code,
                "NVIDIA process closed but its original marker could not be removed"
            ),
        }
        if registry_charge_released
            && charge_released
            && let Some(proof) = proof
        {
            proof.prove(removed);
        }
    }
}
