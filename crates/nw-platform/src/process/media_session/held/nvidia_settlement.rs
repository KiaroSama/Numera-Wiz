//! Keep the original NVIDIA reservation with its admitted native phase.

use super::*;
use crate::claims::NvidiaReservation;
use std::panic::{AssertUnwindSafe, catch_unwind};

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

impl Drop for Pending {
    fn drop(&mut self) {
        let Some(mut phase) = self.0.take() else {
            return;
        };
        let id = phase.client.shared.id;
        phase.client.shared.cancel.cancel();
        registry::uncertain(id);
        if let Some(charge) = phase.custody.query_charge.as_mut()
            && catch_unwind(AssertUnwindSafe(|| charge.mark_uncertain())).is_err()
        {
            tracing::error!(
                session = id.get(),
                "Retained NVIDIA query charge could not be marked"
            );
        }
        // The user-wide reservation bounds this independent settlement
        // worker. A spawn failure leaves the marker and quarantine intact.
        if let Err(cause) = std::thread::Builder::new()
            .name("nw-nvidia-settlement".into())
            .spawn(move || phase.settle_late())
        {
            tracing::error!(session = id.get(), %cause, "Could not start retained NVIDIA settlement");
        }
    }
}

impl OwnedPhase {
    fn settle_late(mut self) {
        let id = self.client.shared.id;
        let closed = loop {
            // No new application admission or caller runtime is required.
            let _ = registry::reconcile();
            match self.client.take_finished() {
                Some(Ok(done)) => break done.closed,
                Some(Err(SessionFailure {
                    settlement: Settlement::Closed(closed),
                    ..
                })) => break closed,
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
        if let Some(charge) = query_charge
            && catch_unwind(AssertUnwindSafe(|| charge.release(&closed))).is_err()
        {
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
        match removed {
            Ok(()) => tracing::info!(session = id.get(), "Settled retained NVIDIA resources"),
            Err(cause) => tracing::error!(
                session = id.get(),
                code = %cause.code,
                "NVIDIA process closed but its original marker could not be removed"
            ),
        }
    }
}
