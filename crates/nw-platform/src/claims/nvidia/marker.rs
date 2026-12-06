//! Keep the original user-wide reservation until verified Windows deletion completes.
use super::*;
use nw_domain::records::NativeObjectIdentity;
use sha2::{Digest, Sha256};
use std::{io, thread, time::Duration};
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

impl NvidiaReservation {
    pub(super) fn remove_verified_marker(self) -> Result<Scope> {
        self.remove_marker_with(remove_original)
    }

    pub(super) fn remove_marker_with(
        self,
        mut remove: impl FnMut(&Path, &NativeObjectIdentity, &str) -> Result<()> + Send + 'static,
    ) -> Result<Scope> {
        let digest = hex::encode(Sha256::digest(&self.record));
        for attempt in 1..=MARKER_REMOVAL_ATTEMPTS {
            let object = self.marker_object()?;
            match remove(&self.marker, &object, &digest) {
                Ok(()) => return self.confirm_deletion(object),
                Err(cause) if attempt == MARKER_REMOVAL_ATTEMPTS => {
                    if cause.retryable {
                        let owner = self.cleanup_owner();
                        owner.defer(move || report(self.retry_retained_deletion(&digest, remove)));
                    }
                    return Err(uncertain(cause));
                }
                Err(_) => thread::sleep(Duration::from_millis(25)),
            }
        }
        unreachable!("The fixed marker retry range is nonempty")
    }

    fn retry_retained_deletion(
        self,
        digest: &str,
        mut remove: impl FnMut(&Path, &NativeObjectIdentity, &str) -> Result<()>,
    ) -> Result<()> {
        loop {
            let object = self.marker_object()?;
            match remove(&self.marker, &object, digest) {
                Ok(()) => return self.confirm_deletion(object).map(drop),
                Err(cause) if cause.retryable => thread::sleep(RETAINED_RETRY),
                Err(cause) => return Err(uncertain(cause)),
            }
        }
    }

    fn marker_object(&self) -> Result<NativeObjectIdentity> {
        self.directory.revalidate().map_err(uncertain)?;
        self.stamp.revalidate().map_err(uncertain)?;
        if security::read_private(&self.marker, MAX_RECORD_BYTES).map_err(uncertain)? != self.record
        {
            return Err(uncertain(
                "NVIDIA reservation record changed before removal",
            ));
        }
        self.stamp.revalidate().map_err(uncertain)?;
        let object = self.stamp.object_identity().map_err(uncertain)?;
        self.directory.revalidate().map_err(uncertain)?;
        Ok(object)
    }

    fn confirm_deletion(self, object: NativeObjectIdentity) -> Result<Scope> {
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
            Err(cause) => cause,
        };
        cleanup.defer(move || {
            wait_until_missing(&directory, &marker, &object);
            drop(guard);
            report(Ok(()));
        });
        Err(cause)
    }
}

fn absent(
    directory: &DirectoryStamp,
    marker: &Path,
    object: &NativeObjectIdentity,
) -> Result<bool> {
    directory.revalidate().map_err(uncertain)?;
    match marker.symlink_metadata() {
        Err(cause) if cause.kind() == io::ErrorKind::NotFound => Ok(true),
        Err(cause) if cause.kind() == io::ErrorKind::PermissionDenied => Ok(false),
        Err(cause) => Err(uncertain(cause)),
        Ok(_) => {
            let current = SourceStamp::capture_resolved(marker).map_err(uncertain)?;
            current.require_object(object).map_err(uncertain)?;
            Ok(false)
        }
    }
}

fn wait_until_missing(directory: &DirectoryStamp, marker: &Path, object: &NativeObjectIdentity) {
    let mut reported = false;
    loop {
        match absent(directory, marker, object) {
            Ok(true) => return,
            Err(cause) if !reported => {
                tracing::error!(code=%cause.code, "Retaining NVIDIA reservation because deletion remains unconfirmed");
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
