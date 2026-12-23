//! Bound executable identity validation without coupling it to report storage.
use nw_domain::{DomainError, Result, capabilities::CapabilityReport};
use std::sync::Arc;
use tokio::sync::{Mutex, Semaphore};
use tokio_util::sync::CancellationToken;

#[derive(Default)]
pub(super) struct CacheState {
    pub(super) report: Option<CapabilityReport>,
    pub(super) epoch: Arc<()>,
}

pub(crate) struct ComponentCapabilities {
    pub(super) cache: Mutex<CacheState>,
    pub(super) refresh: Mutex<()>,
    identity_slots: Arc<Semaphore>,
}
impl Default for ComponentCapabilities {
    fn default() -> Self {
        Self {
            cache: Mutex::default(),
            refresh: Mutex::default(),
            identity_slots: Arc::new(Semaphore::new(2)),
        }
    }
}

pub(super) fn cancelled() -> DomainError {
    DomainError::new("CANCELLED", "Capability request cancelled")
}

impl ComponentCapabilities {
    pub(super) async fn verify_identity(
        &self,
        cancel: &CancellationToken,
        verify: impl FnOnce() -> Result<()> + Send + 'static,
    ) -> Result<()> {
        if cancel.is_cancelled() {
            return Err(cancelled());
        }
        let permit = self
            .identity_slots
            .clone()
            .try_acquire_owned()
            .map_err(|_| {
                DomainError::new(
                    "RESOURCE_LIMIT",
                    "Component identity verification capacity is busy",
                )
            })?;
        let worker = tokio::task::spawn_blocking(move || {
            // A blocked native read must retain capacity even after its async waiter exits.
            let _permit = permit;
            verify()
        });
        tokio::select! {
            biased;
            () = cancel.cancelled() => Err(cancelled()),
            result = worker => result.map_err(|error| DomainError::new("WORKER_FAILED", error.to_string()))?,
        }
    }
}

#[cfg(test)]
pub(crate) async fn verify_cancelled_identity_keeps_worker_charged() {
    use std::time::Duration;

    let cache = Arc::new(ComponentCapabilities::default());
    let cancel = CancellationToken::new();
    let (started, active) = tokio::sync::oneshot::channel();
    let (release, held) = tokio::sync::oneshot::channel();
    let validating = cache.clone();
    let worker_cancel = cancel.clone();
    let waiter = tokio::spawn(async move {
        validating
            .verify_identity(&worker_cancel, move || {
                started.send(()).unwrap();
                let _ = held.blocking_recv();
                Ok(())
            })
            .await
    });
    let deadline = Duration::from_secs(5);
    tokio::time::timeout(deadline, active)
        .await
        .unwrap()
        .unwrap();
    let before = cache.cache.lock().await.epoch.clone();
    cache.cache.lock().await.epoch = Arc::default();
    cancel.cancel();
    assert_eq!(
        tokio::time::timeout(deadline, waiter)
            .await
            .unwrap()
            .unwrap()
            .unwrap_err()
            .code,
        "CANCELLED"
    );
    assert_eq!(cache.identity_slots.available_permits(), 1);
    assert!(!Arc::ptr_eq(&before, &cache.cache.lock().await.epoch));
    cache
        .verify_identity(&CancellationToken::new(), || Ok(()))
        .await
        .unwrap();
    assert_eq!(cache.identity_slots.available_permits(), 1);
    let _ = release.send(());
    tokio::time::timeout(deadline, async {
        while cache.identity_slots.available_permits() != 2 {
            tokio::task::yield_now().await;
        }
    })
    .await
    .unwrap();
}
