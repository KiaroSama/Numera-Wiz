//! Retain the original reservation worker when its foreground wait ends.
use super::{
    NvidiaReservation, NvidiaReservationIdentity, NvidiaReservationRequest, marker_cleanup_failed,
    uncertain,
};
use nw_domain::{DomainError, Result, avc_export::NativeNvencProfile};
use std::time::Duration;
use tokio::{runtime::Handle, task::JoinHandle};
use tokio_util::sync::CancellationToken;

impl NvidiaReservationIdentity {
    pub const PROFILE_ID: &str = NativeNvencProfile::H264Cqp18.id();
}

impl NvidiaReservation {
    /// The coordination namespace has a bounded initialization wait of five seconds.
    pub const PREPARATION_DEADLINE: Duration = Duration::from_secs(8);

    /// Retain custody of a late, unsubmitted claim after a deadline or dropped waiter.
    pub async fn acquire_bounded(
        request: NvidiaReservationRequest,
        cancel: &CancellationToken,
        timeout: Duration,
    ) -> Result<Self> {
        Preparation::start(cancel, move |cancel| Self::acquire(request, cancel))
            .wait(timeout)
            .await
    }

    pub(crate) fn discard_unsubmitted(self) -> Result<()> {
        self.remove_verified_marker()
            .map(drop)
            .map_err(marker_cleanup_failed)
    }
}

/// Local admission for the exact verified mirror, before the engine stages any output.
pub enum VerifiedNvidiaAdmission {
    Ready(Box<PreparedNvidiaEncode>),
    Contended,
}

/// A claim that this owner has never submitted to a process.
pub struct PreparedNvidiaEncode {
    reservation: Option<NvidiaReservation>,
}

impl PreparedNvidiaEncode {
    pub async fn acquire(
        identity: NvidiaReservationIdentity,
        cancel: &CancellationToken,
    ) -> Result<VerifiedNvidiaAdmission> {
        if identity.profile != NativeNvencProfile::H264Cqp18VerifiedMirror {
            return Err(DomainError::new(
                "INVOCATION_DENIED",
                "Early NVIDIA admission requires the reviewed mirror profile",
            ));
        }
        let prepared = NvidiaReservation::acquire_bounded(
            NvidiaReservationRequest::Encode(identity),
            cancel,
            NvidiaReservation::PREPARATION_DEADLINE,
        )
        .await;
        // Only a returned lock collision precedes all marker writes. A timed-out
        // worker remains uncertain under Preparation's already owned disposition.
        match prepared {
            Ok(reservation) => Ok(VerifiedNvidiaAdmission::Ready(Box::new(Self {
                reservation: Some(reservation),
            }))),
            Err(error) if error.code == "GPU_DEVICE_BUSY" => {
                if cancel.is_cancelled() {
                    return Err(DomainError::new("CANCELLED", "NVIDIA admission cancelled"));
                }
                Ok(VerifiedNvidiaAdmission::Contended)
            }
            Err(error) => Err(error),
        }
    }

    pub(crate) fn into_reservation(mut self) -> NvidiaReservation {
        self.reservation
            .take()
            .expect("Unsubmitted NVIDIA reservation")
    }
}

impl Drop for PreparedNvidiaEncode {
    fn drop(&mut self) {
        if let Some(reservation) = self.reservation.take() {
            reservation.cleanup_owner().defer(move || {
                if let Err(error) = reservation.discard_unsubmitted() {
                    tracing::error!(code = %error.code, "Unsubmitted NVIDIA reservation could not be cleaned up");
                }
            });
        }
    }
}

struct Preparation {
    runtime: Handle,
    cancel: CancellationToken,
    worker: Option<JoinHandle<Result<NvidiaReservation>>>,
}

impl Preparation {
    fn start(
        cancel: &CancellationToken,
        acquire: impl FnOnce(&CancellationToken) -> Result<NvidiaReservation> + Send + 'static,
    ) -> Self {
        let runtime = Handle::current();
        let cancel = cancel.child_token();
        let worker_cancel = cancel.clone();
        let worker = runtime.spawn_blocking(move || acquire(&worker_cancel));
        Self {
            runtime,
            cancel,
            worker: Some(worker),
        }
    }

    async fn wait(mut self, timeout: Duration) -> Result<NvidiaReservation> {
        let worker = self
            .worker
            .as_mut()
            .ok_or_else(|| uncertain("The NVIDIA reservation preparation is missing"))?;
        match tokio::time::timeout(timeout, worker).await {
            Ok(joined) => {
                drop(self.worker.take());
                joined
                    .map_err(|_| uncertain("The NVIDIA reservation preparation did not settle"))?
            }
            Err(_) => Err(uncertain(
                "The NVIDIA reservation preparation did not settle",
            )),
        }
    }
}

impl Drop for Preparation {
    fn drop(&mut self) {
        let Some(worker) = self.worker.take() else {
            return;
        };
        self.cancel.cancel();
        drop(self.runtime.spawn(async move {
            match worker.await {
                Ok(Ok(claim)) => {
                    match tokio::task::spawn_blocking(move || claim.discard_unsubmitted()).await {
                        Ok(Ok(())) => {}
                        Ok(Err(error)) => tracing::error!(
                            code = %error.code,
                            "The late NVIDIA reservation could not be disposed of"
                        ),
                        Err(_) => {
                            tracing::error!("The late NVIDIA reservation disposer did not settle")
                        }
                    }
                }
                Ok(Err(error)) if error.code == "GPU_RESERVATION_UNCERTAIN" => tracing::error!(
                    code = %error.code,
                    "The abandoned NVIDIA acquisition returned no verified claim"
                ),
                Ok(Err(_)) => {}
                Err(_) => tracing::error!("The abandoned NVIDIA reservation worker did not settle"),
            }
        }));
    }
}

#[cfg(test)]
pub(super) fn exercise_abandoned_acquisition(
    temporary: &tempfile::TempDir,
    request: impl Fn() -> NvidiaReservationRequest,
    cancel: &CancellationToken,
) {
    use crate::{files, security};
    use std::{
        fs,
        future::{Future, poll_fn},
        sync::mpsc,
        task::Poll,
    };
    use tokio::{sync::oneshot, time};

    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    runtime.block_on(async {
        let path = security::private_directory(&temporary.path().join("prepare-current")).unwrap();
        let claim_request = request();
        let worker_path = path.clone();
        let current = Preparation::start(cancel, move |worker_cancel| {
            NvidiaReservation::acquire_in_directory(claim_request, worker_cancel, &worker_path)
        })
        .wait(Duration::from_secs(5))
        .await
        .unwrap();
        assert_eq!(
            NvidiaReservation::acquire_in_directory(request(), cancel, &path)
                .err()
                .unwrap()
                .code,
            "GPU_DEVICE_BUSY"
        );
        drop(PreparedNvidiaEncode {
            reservation: Some(current),
        });
        let next = time::timeout(Duration::from_secs(5), async {
            loop {
                match NvidiaReservation::acquire_in_directory(request(), cancel, &path) {
                    Ok(claim) => break claim,
                    Err(error) if error.code == "GPU_DEVICE_BUSY" => {
                        time::sleep(Duration::from_millis(10)).await;
                    }
                    Err(error) => panic!("Dropped unsubmitted NVIDIA claim: {}", error.code),
                }
            }
        })
        .await
        .unwrap();
        next.discard_unsubmitted().unwrap();

        for (directory, abandon) in [("prepare-timeout", false), ("prepare-drop", true)] {
            let path = security::private_directory(&temporary.path().join(directory)).unwrap();
            let claim_request = request();
            let worker_path = path.clone();
            let (acquired, ready) = oneshot::channel();
            let (return_claim, hold) = mpsc::channel();
            let preparation = Preparation::start(cancel, move |worker_cancel| {
                let claim = NvidiaReservation::acquire_in_directory(
                    claim_request,
                    worker_cancel,
                    &worker_path,
                )?;
                acquired.send(()).unwrap();
                hold.recv_timeout(Duration::from_secs(5)).unwrap();
                Ok(claim)
            });
            time::timeout(Duration::from_secs(5), ready)
                .await
                .unwrap()
                .unwrap();
            if abandon {
                let mut waiting = Box::pin(preparation.wait(Duration::from_secs(30)));
                poll_fn(|context| {
                    assert!(waiting.as_mut().poll(context).is_pending());
                    Poll::Ready(())
                })
                .await;
                drop(waiting);
            } else {
                let error = preparation.wait(Duration::ZERO).await.err().unwrap();
                assert_eq!(error.code, "GPU_RESERVATION_UNCERTAIN");
            }

            return_claim.send(()).unwrap();
            let next = time::timeout(Duration::from_secs(5), async {
                loop {
                    match NvidiaReservation::acquire_in_directory(request(), cancel, &path) {
                        Ok(claim) => break claim,
                        Err(error) if error.code == "GPU_DEVICE_BUSY" => {
                            time::sleep(Duration::from_millis(10)).await;
                        }
                        Err(error) => {
                            panic!("Late reservation retained its marker: {}", error.code)
                        }
                    }
                }
            })
            .await
            .unwrap();
            next.discard_unsubmitted().unwrap();
        }
    });

    let path = security::private_directory(&temporary.path().join("prepare-replaced")).unwrap();
    let claim = NvidiaReservation::acquire_in_directory(request(), cancel, &path).unwrap();
    let marker = claim.marker.clone();
    let original = files::source_object(&marker).unwrap();
    fs::rename(&marker, path.join("former-marker")).unwrap();
    security::write_private(&marker, &claim.record, false).unwrap();
    let replacement = files::source_object(&marker).unwrap();
    assert_ne!(replacement, original);
    let cleanup = claim.discard_unsubmitted().unwrap_err();
    assert_eq!(cleanup.code, "GPU_MARKER_CLEANUP_FAILED");
    assert!(!nw_domain::execution::process_lifetime_uncertain(&cleanup));
    assert_eq!(files::source_object(&marker).unwrap(), replacement);
    let unrecognized = NvidiaReservation::acquire_in_directory(request(), cancel, &path)
        .map(drop)
        .unwrap_err();
    assert_eq!(unrecognized.code, "GPU_RESERVATION_UNCERTAIN");
    assert!(nw_domain::execution::process_lifetime_uncertain(
        &unrecognized
    ));
}
