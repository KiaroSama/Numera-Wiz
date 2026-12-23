//! Publish an original marker only after preparing its independent cleanup owner.
use super::{
    CleanupOwner, MAX_RECORD_BYTES, NvidiaReservation, NvidiaReservationRequest, unavailable,
    uncertain,
};
use crate::{
    claims::{contended, namespace, open_lock},
    files::{DirectoryStamp, SourceStamp},
    security,
};
use nw_domain::{DomainError, Result};
use std::path::Path;
use tokio_util::sync::CancellationToken;

impl NvidiaReservation {
    /// A fixed, private OS-user slot covers separate Numera Wiz data roots.
    /// A surviving marker blocks all new GPU submissions even after a crash.
    pub fn acquire(request: NvidiaReservationRequest, cancel: &CancellationToken) -> Result<Self> {
        Self::acquire_in_directory(request, cancel, &namespace().map_err(unavailable)?)
    }

    pub(super) fn acquire_in_directory(
        request: NvidiaReservationRequest,
        cancel: &CancellationToken,
        path: &Path,
    ) -> Result<Self> {
        Self::acquire_with_cleanup(request, cancel, path, CleanupOwner::prepare)
    }

    fn acquire_with_cleanup(
        request: NvidiaReservationRequest,
        cancel: &CancellationToken,
        path: &Path,
        prepare_cleanup: impl FnOnce() -> std::io::Result<CleanupOwner>,
    ) -> Result<Self> {
        let (scope, record) = request.into_record()?;
        let directory = DirectoryStamp::capture_resolved(path).map_err(unavailable)?;
        let guard =
            open_lock(&directory.path().join("nvidia-device-v1.guard")).map_err(unavailable)?;
        fs2::FileExt::try_lock_exclusive(&guard).map_err(|error| {
            if contended(&error) {
                let mut busy = DomainError::new(
                    "GPU_DEVICE_BUSY",
                    "Another Numera Wiz owner is using the NVIDIA reservation",
                );
                busy.retryable = true;
                busy
            } else {
                unavailable(error)
            }
        })?;
        if cancel.is_cancelled() {
            return Err(DomainError::new(
                "CANCELLED",
                "NVIDIA reservation cancelled before preparing a process",
            ));
        }
        directory.revalidate().map_err(unavailable)?;
        let marker = directory.path().join("nvidia-device-v1.active");
        match marker.symlink_metadata() {
            Ok(_) => {
                return Err(uncertain(
                    "A prior NVIDIA reservation still needs closure proof",
                ));
            }
            Err(problem) if problem.kind() == std::io::ErrorKind::NotFound => {}
            Err(problem) => return Err(unavailable(problem)),
        }
        let cleanup = prepare_cleanup().map_err(unavailable)?;
        security::write_private(&marker, &record, false).map_err(uncertain)?;
        let stamp = SourceStamp::capture_resolved(&marker).map_err(uncertain)?;
        if security::read_private(&marker, MAX_RECORD_BYTES).map_err(uncertain)? != record {
            return Err(uncertain(
                "NVIDIA reservation record changed during creation",
            ));
        }
        let object = stamp.object_identity().map_err(uncertain)?;
        Ok(Self {
            directory,
            marker,
            stamp,
            object,
            record,
            scope,
            cleanup,
            _guard: guard,
        })
    }
}

#[cfg(test)]
pub(super) fn exercise_cleanup_start_failure(
    temp: &tempfile::TempDir,
    request: NvidiaReservationRequest,
    cancel: &CancellationToken,
) {
    let path = security::private_directory(&temp.path().join("cleanup-start-failure")).unwrap();
    let failure = NvidiaReservation::acquire_with_cleanup(request, cancel, &path, || {
        CleanupOwner::start(|_| {
            Err(std::io::Error::other(
                "injected cleanup thread startup failure",
            ))
        })
    })
    .map(drop)
    .unwrap_err();
    assert_eq!(failure.code, "GPU_RESERVATION_UNAVAILABLE");
    assert!(!path.join("nvidia-device-v1.active").exists());
}
