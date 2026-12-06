//! Keep the original user-wide reservation until verified Windows deletion completes.
use super::*;
use nw_domain::records::NativeObjectIdentity;
use sha2::{Digest, Sha256};
use std::{
    io::{self, Read},
    thread,
    time::Duration,
};
use windows_sys::Win32::Foundation::{
    ERROR_LOCK_VIOLATION, ERROR_SHARING_VIOLATION, ERROR_USER_MAPPED_FILE,
};

const MARKER_REMOVAL_ATTEMPTS: usize = 4;
const RETAINED_RETRY: Duration = Duration::from_millis(250);

fn marker_delete_error(cause: io::Error) -> DomainError {
    let retryable = cause.raw_os_error().is_some_and(|code| {
        matches!(
            code as u32,
            ERROR_SHARING_VIOLATION | ERROR_LOCK_VIOLATION | ERROR_USER_MAPPED_FILE
        )
    });
    let mut error = crate::files::io_error(cause);
    error.retryable = retryable;
    error
}

fn remove_original(path: &Path, object: &NativeObjectIdentity, digest: &str) -> Result<()> {
    crate::generation_restoration::remove_windows_with_delete_error(
        path,
        object,
        digest,
        marker_delete_error,
    )
}

// Stamp helpers collapse some I/O failures to a domain identity error. Keep
// them unconfirmed, and bound retries that cannot show native contention.
enum MarkerFailure {
    Verification(DomainError),
    Removal(DomainError),
    Rejected(DomainError),
}

type MarkerResult<T> = std::result::Result<T, MarkerFailure>;

impl MarkerFailure {
    fn verification(error: DomainError) -> Self {
        if error.retryable
            || matches!(
                error.code.as_str(),
                "SOURCE_CHANGED"
                    | "TARGET_CHANGED"
                    | "FILESYSTEM_ERROR"
                    | "NATIVE_IDENTITY_UNAVAILABLE"
            )
        {
            Self::Verification(error)
        } else {
            Self::Rejected(error)
        }
    }

    fn can_defer(&self) -> bool {
        match self {
            Self::Verification(_) => true,
            Self::Removal(error) => error.retryable,
            Self::Rejected(_) => false,
        }
    }

    fn uncertain(self) -> DomainError {
        match self {
            Self::Verification(error) | Self::Removal(error) | Self::Rejected(error) => {
                uncertain(error)
            }
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum CleanupWait {
    Deferred,
    Attached,
}

impl NvidiaReservation {
    pub(super) fn remove_verified_marker(self) -> Result<Scope> {
        self.remove_marker_with_check(CleanupWait::Deferred, Self::marker_object, remove_original)
    }

    /// Keep marker proof on the same cleanup worker that owns the settled run.
    pub(super) fn settle_verified_marker(self) -> Result<Scope> {
        self.remove_marker_with_check(CleanupWait::Attached, Self::marker_object, remove_original)
    }

    #[cfg(test)]
    pub(super) fn remove_marker_with(
        self,
        remove: impl FnMut(&Path, &NativeObjectIdentity, &str) -> Result<()> + Send + 'static,
    ) -> Result<Scope> {
        self.remove_marker_with_check(CleanupWait::Deferred, Self::marker_object, remove)
    }

    fn remove_marker_with_check(
        self,
        wait: CleanupWait,
        mut verify: impl FnMut(&Self) -> MarkerResult<NativeObjectIdentity> + Send + 'static,
        mut remove: impl FnMut(&Path, &NativeObjectIdentity, &str) -> Result<()> + Send + 'static,
    ) -> Result<Scope> {
        let digest = hex::encode(Sha256::digest(&self.record));
        for attempt in 1..=MARKER_REMOVAL_ATTEMPTS {
            match self.verified_removal(&digest, &mut verify, &mut remove) {
                Ok(object) => return self.confirm_deletion(object, wait),
                Err(cause @ MarkerFailure::Rejected(_)) => return Err(cause.uncertain()),
                Err(cause) if attempt == MARKER_REMOVAL_ATTEMPTS => {
                    if cause.can_defer() {
                        if wait == CleanupWait::Attached {
                            return self.retry_retained_deletion(&digest, wait, verify, remove);
                        }
                        let owner = self.cleanup_owner();
                        owner.defer(move || {
                            report(
                                self.retry_retained_deletion(&digest, wait, verify, remove)
                                    .map(drop),
                            )
                        });
                    }
                    return Err(cause.uncertain());
                }
                Err(_) => thread::sleep(Duration::from_millis(25)),
            }
        }
        unreachable!("The fixed marker retry range is nonempty")
    }

    fn retry_retained_deletion(
        self,
        digest: &str,
        wait: CleanupWait,
        mut verify: impl FnMut(&Self) -> MarkerResult<NativeObjectIdentity>,
        mut remove: impl FnMut(&Path, &NativeObjectIdentity, &str) -> Result<()>,
    ) -> Result<Scope> {
        let mut unresolved_checks = 0;
        loop {
            match self.verified_removal(digest, &mut verify, &mut remove) {
                Ok(object) => return self.confirm_deletion(object, wait),
                Err(MarkerFailure::Verification(cause) | MarkerFailure::Removal(cause))
                    if cause.retryable => {}
                Err(MarkerFailure::Verification(cause)) => {
                    unresolved_checks += 1;
                    if unresolved_checks == MARKER_REMOVAL_ATTEMPTS {
                        return Err(uncertain(cause));
                    }
                }
                Err(cause) => return Err(cause.uncertain()),
            }
            thread::sleep(RETAINED_RETRY);
        }
    }

    fn verified_removal(
        &self,
        digest: &str,
        verify: &mut impl FnMut(&Self) -> MarkerResult<NativeObjectIdentity>,
        remove: &mut impl FnMut(&Path, &NativeObjectIdentity, &str) -> Result<()>,
    ) -> MarkerResult<NativeObjectIdentity> {
        let object = verify(self)?;
        remove(&self.marker, &object, digest).map_err(MarkerFailure::Removal)?;
        Ok(object)
    }

    fn marker_object(&self) -> MarkerResult<NativeObjectIdentity> {
        use std::os::windows::fs::OpenOptionsExt;
        use windows_sys::Win32::Storage::FileSystem::FILE_FLAG_OPEN_REPARSE_POINT;

        self.directory
            .revalidate()
            .map_err(MarkerFailure::verification)?;
        security::verify_private_file(&self.marker, MAX_RECORD_BYTES)
            .map_err(MarkerFailure::verification)?;
        let file = fs::OpenOptions::new()
            .read(true)
            .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT)
            .security_qos_flags(0)
            .open(&self.marker)
            .map_err(observe_failure)?;
        let current = SourceStamp::capture_open_resolved(
            &self.marker,
            file.try_clone().map_err(observe_failure)?,
        )
        .map_err(MarkerFailure::verification)?;
        let object = current
            .object_identity()
            .map_err(MarkerFailure::verification)?;
        if object != self.object {
            return Err(replacement());
        }
        let mut record = Vec::with_capacity(self.record.len());
        file.take(MAX_RECORD_BYTES + 1)
            .read_to_end(&mut record)
            .map_err(observe_failure)?;
        if record != self.record {
            return Err(MarkerFailure::Rejected(uncertain(
                "NVIDIA reservation record changed before removal",
            )));
        }
        self.stamp
            .revalidate()
            .map_err(MarkerFailure::verification)?;
        current.revalidate().map_err(MarkerFailure::verification)?;
        self.directory
            .revalidate()
            .map_err(MarkerFailure::verification)?;
        Ok(object)
    }

    fn confirm_deletion(self, object: NativeObjectIdentity, wait: CleanupWait) -> Result<Scope> {
        let Self {
            directory,
            marker,
            stamp,
            scope,
            cleanup,
            _guard: guard,
            ..
        } = self;
        // A successful file disposition can stay pending until a shared reader exits.
        drop(stamp);
        let cause = match absent(&directory, &marker, &object) {
            Ok(true) => return Ok(scope),
            Ok(false) => uncertain("NVIDIA reservation marker remains after verified deletion"),
            Err(cause @ MarkerFailure::Rejected(_)) => return Err(cause.uncertain()),
            Err(cause) => cause.uncertain(),
        };
        if wait == CleanupWait::Attached {
            wait_until_missing(&directory, &marker, &object)?;
            return Ok(scope);
        }
        cleanup.defer(move || {
            let result = wait_until_missing(&directory, &marker, &object);
            drop(guard);
            report(result);
        });
        Err(cause)
    }
}

fn observe_failure(error: io::Error) -> MarkerFailure {
    let cause = marker_delete_error(error);
    if cause.retryable {
        MarkerFailure::Verification(cause)
    } else {
        MarkerFailure::Rejected(cause)
    }
}

fn replacement() -> MarkerFailure {
    MarkerFailure::Rejected(uncertain("NVIDIA reservation marker identity changed"))
}

fn absent(
    directory: &DirectoryStamp,
    marker: &Path,
    object: &NativeObjectIdentity,
) -> MarkerResult<bool> {
    directory
        .revalidate()
        .map_err(MarkerFailure::verification)?;
    match marker.symlink_metadata() {
        Err(cause) if cause.kind() == io::ErrorKind::NotFound => Ok(true),
        Err(cause) if cause.kind() == io::ErrorKind::PermissionDenied => Ok(false),
        Err(cause) => Err(MarkerFailure::Verification(marker_delete_error(cause))),
        Ok(metadata) if !metadata.is_file() || metadata.file_type().is_symlink() => {
            Err(replacement())
        }
        Ok(_) => {
            let current =
                SourceStamp::capture_resolved(marker).map_err(MarkerFailure::verification)?;
            let current = current
                .object_identity()
                .map_err(MarkerFailure::verification)?;
            if &current != object {
                return Err(replacement());
            }
            Ok(false)
        }
    }
}

fn wait_until_missing(
    directory: &DirectoryStamp,
    marker: &Path,
    object: &NativeObjectIdentity,
) -> Result<()> {
    let mut reported = false;
    loop {
        match absent(directory, marker, object) {
            Ok(true) => return Ok(()),
            Err(cause @ MarkerFailure::Rejected(_)) => return Err(cause.uncertain()),
            Err(cause) if !reported => {
                let error = cause.uncertain();
                tracing::error!(code=%error.code, "Retaining NVIDIA reservation because deletion remains unconfirmed");
                reported = true;
            }
            Ok(false) | Err(_) => {}
        }
        thread::sleep(RETAINED_RETRY);
    }
}

fn report(result: Result<()>) {
    match result {
        Ok(()) => tracing::info!("Removed the settled NVIDIA reservation marker"),
        Err(cause) => {
            tracing::error!(code=%cause.code, "Could not confirm removal of the retained NVIDIA marker")
        }
    }
}

#[cfg(test)]
pub(super) fn exercise_deferred_marker_retry(
    temp: &tempfile::TempDir,
    request: impl Fn() -> NvidiaReservationRequest,
    cancel: &CancellationToken,
) {
    use std::{
        os::windows::fs::OpenOptionsExt,
        sync::{
            Arc,
            atomic::{AtomicUsize, Ordering},
            mpsc,
        },
    };
    use windows_sys::Win32::Storage::FileSystem::FILE_SHARE_READ;

    assert!(
        marker_delete_error(io::Error::from_raw_os_error(ERROR_USER_MAPPED_FILE as i32)).retryable
    );
    assert!(!marker_delete_error(io::Error::from_raw_os_error(5)).retryable);
    for raw_contention in [false, true] {
        let name = if raw_contention {
            "verify-lock"
        } else {
            "verify-stamp"
        };
        let path = security::private_directory(&temp.path().join(name)).unwrap();
        let claim = NvidiaReservation::acquire_in_directory(request(), cancel, &path).unwrap();
        let owner = claim.cleanup_owner();
        let marker = claim.marker.clone();
        let checked = Arc::new(AtomicUsize::new(0));
        let owned = checked.clone();
        let removed = Arc::new(AtomicUsize::new(0));
        let deletions = removed.clone();
        let (release, resume) = mpsc::channel();
        let outcome = claim.remove_marker_with_check(
            CleanupWait::Deferred,
            move |claim| {
                let index = owned.fetch_add(1, Ordering::AcqRel);
                if index == MARKER_REMOVAL_ATTEMPTS {
                    resume.recv_timeout(Duration::from_secs(3)).unwrap();
                }
                if index < MARKER_REMOVAL_ATTEMPTS + 2 {
                    let error = if raw_contention {
                        marker_delete_error(io::Error::from_raw_os_error(
                            ERROR_LOCK_VIOLATION as i32,
                        ))
                    } else {
                        DomainError::new("SOURCE_CHANGED", "Fixture stamp observation failed")
                    };
                    return Err(MarkerFailure::verification(error));
                }
                claim.marker_object()
            },
            move |path, object, digest| {
                deletions.fetch_add(1, Ordering::AcqRel);
                remove_original(path, object, digest)
            },
        );
        assert_eq!(outcome.err().unwrap().code, "GPU_RESERVATION_UNCERTAIN");
        assert_eq!(removed.load(Ordering::Acquire), 0);
        assert!(marker.is_file());
        assert_eq!(
            NvidiaReservation::acquire_in_directory(request(), cancel, &path)
                .err()
                .unwrap()
                .code,
            "GPU_DEVICE_BUSY"
        );
        release.send(()).unwrap();
        let (done, observed) = mpsc::channel();
        owner.defer(move || done.send(()).unwrap());
        observed.recv_timeout(Duration::from_secs(5)).unwrap();
        assert_eq!(checked.load(Ordering::Acquire), MARKER_REMOVAL_ATTEMPTS + 3);
        assert_eq!(removed.load(Ordering::Acquire), 1);
        assert!(!marker.exists());
        NvidiaReservation::acquire_in_directory(request(), cancel, &path)
            .unwrap()
            .discard_unsubmitted()
            .unwrap();
    }

    for lock_contention in [false, true] {
        let directory = if lock_contention {
            "deferred-marker-lock"
        } else {
            "deferred-marker-sharing"
        };
        let path = security::private_directory(&temp.path().join(directory)).unwrap();
        let claim = NvidiaReservation::acquire_in_directory(request(), cancel, &path).unwrap();
        let owner = claim.cleanup_owner();
        let marker = claim.marker.clone();
        let reader = fs::OpenOptions::new()
            .read(true)
            .share_mode(FILE_SHARE_READ)
            .open(&marker)
            .unwrap();
        let retries = Arc::new(AtomicUsize::new(0));
        if lock_contention {
            let count = retries.clone();
            assert_eq!(
                claim
                    .remove_marker_with(move |path, object, digest| {
                        let index = count.fetch_add(1, Ordering::AcqRel);
                        if index < MARKER_REMOVAL_ATTEMPTS + 2 {
                            return Err(marker_delete_error(io::Error::from_raw_os_error(
                                ERROR_LOCK_VIOLATION as i32,
                            )));
                        }
                        remove_original(path, object, digest)
                    })
                    .err()
                    .unwrap()
                    .code,
                "GPU_RESERVATION_UNCERTAIN"
            );
        } else {
            assert_eq!(
                claim.discard_unsubmitted().unwrap_err().code,
                "GPU_MARKER_CLEANUP_FAILED"
            );
        }
        assert_eq!(
            NvidiaReservation::acquire_in_directory(request(), cancel, &path)
                .err()
                .unwrap()
                .code,
            "GPU_DEVICE_BUSY"
        );
        drop(reader);
        let (done, observed) = mpsc::channel();
        owner.defer(move || done.send(()).unwrap());
        observed.recv_timeout(Duration::from_secs(5)).unwrap();
        if lock_contention {
            assert!(retries.load(Ordering::Acquire) >= MARKER_REMOVAL_ATTEMPTS + 3);
        }
        assert!(!marker.exists());
        NvidiaReservation::acquire_in_directory(request(), cancel, &path)
            .unwrap()
            .discard_unsubmitted()
            .unwrap();
    }
}
