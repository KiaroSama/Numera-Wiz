//! Existing-file-only growth-bounded backend for accepted restoration control work.
use crate::{Store, generations::RootLease, storage, versions};
use nw_domain::{DomainError, Result, records::NativeObjectIdentity};
use nw_platform::files::SourceStamp;
use redb::{BackendError, StorageBackend};
use std::{
    io,
    ops::Bound,
    path::{Path, PathBuf},
};

#[derive(Debug)]
struct BoundedBackend {
    inner: redb::backends::FileBackend,
    maximum: u64,
}
impl BoundedBackend {
    fn range(&self, length: u64) -> io::Result<()> {
        if length == 0 || length > self.maximum {
            return Err(io::Error::other(
                "Existing generation exceeds its physical growth ceiling",
            ));
        }
        Ok(())
    }
}
impl StorageBackend for BoundedBackend {
    fn len(&self) -> std::result::Result<u64, BackendError> {
        let length = self.inner.len()?;
        self.range(length)?;
        Ok(length)
    }
    fn read(&self, offset: u64, out: &mut [u8]) -> std::result::Result<(), BackendError> {
        self.inner.read(offset, out)
    }
    fn set_len(&self, length: u64) -> std::result::Result<(), BackendError> {
        self.range(length)?;
        self.inner.set_len(length)
    }
    fn sync_data(&self) -> std::result::Result<(), BackendError> {
        self.inner.sync_data()
    }
    fn write(&self, offset: u64, data: &[u8]) -> std::result::Result<(), BackendError> {
        let end = offset
            .checked_add(data.len() as u64)
            .ok_or_else(|| io::Error::other("Generation write offset overflow"))?;
        self.range(end)?;
        self.inner.write(offset, data)
    }
    fn close(&self) -> std::result::Result<(), BackendError> {
        self.inner.close()
    }
    fn try_lock_range(
        &self,
        start: Bound<u64>,
        end: Bound<u64>,
    ) -> std::result::Result<bool, BackendError> {
        self.inner.try_lock_range(start, end)
    }
    fn try_lock_shared_range(
        &self,
        start: Bound<u64>,
        end: Bound<u64>,
    ) -> std::result::Result<bool, BackendError> {
        self.inner.try_lock_shared_range(start, end)
    }
    fn lock_range(
        &self,
        start: Bound<u64>,
        end: Bound<u64>,
    ) -> std::result::Result<(), BackendError> {
        self.inner.lock_range(start, end)
    }
    fn lock_shared_range(
        &self,
        start: Bound<u64>,
        end: Bound<u64>,
    ) -> std::result::Result<(), BackendError> {
        self.inner.lock_shared_range(start, end)
    }
    fn unlock_range(
        &self,
        start: Bound<u64>,
        end: Bound<u64>,
    ) -> std::result::Result<(), BackendError> {
        self.inner.unlock_range(start, end)
    }
    fn query_lock_range(
        &self,
        start: Bound<u64>,
        end: Bound<u64>,
    ) -> std::result::Result<bool, BackendError> {
        self.inner.query_lock_range(start, end)
    }
}
impl Store {
    pub(super) fn open_retained_control(
        &self,
        lease: &RootLease,
        path: &Path,
        expected: &NativeObjectIdentity,
    ) -> Result<redb::Database> {
        lease.revalidate()?;
        if !path.starts_with(lease.state())
            || !path.join("store.redb").try_exists().map_err(storage)?
        {
            return Err(DomainError::new(
                "STORE_RECOVERY_REQUIRED",
                "Accepted generation is absent or outside this owned root",
            ));
        }
        self.db.retain_existing_lock(path)?;
        open_validated_backend(path, expected, self.root_id(), None, |_| Ok(()))
    }
    pub(crate) fn open_restoration_control(
        &self,
        lease: &RootLease,
        path: &Path,
        expected: &NativeObjectIdentity,
        authority: &crate::restorations::Authority,
    ) -> Result<redb::Database> {
        lease.revalidate()?;
        let source = crate::generations::location_path(lease.root(), &authority.source_location)?;
        let overlay = lease
            .state()
            .join("generation-workspaces")
            .join(&authority.record.id)
            .join("restoration");
        if (path != source && path != overlay)
            || (path == source && *expected != authority.barrier.source_object)
        {
            return Err(DomainError::new(
                "RESTORATION_REFUSED",
                "Control attachment differs from the accepted source or overlay",
            ));
        }
        self.db.retain_existing_lock(path)?;
        open_validated_backend(path, expected, self.root_id(), None, |snapshot| {
            crate::restorations::validate_source_snapshot(lease, authority, snapshot)
        })
    }
}
fn open_backend(path: &Path, expected: &NativeObjectIdentity) -> Result<redb::Database> {
    let file = nw_platform::generation_restoration::open_existing_control_file(
        &path.join("store.redb"),
        expected,
    )?;
    let backend = BoundedBackend {
        inner: redb::backends::FileBackend::new(file),
        maximum: versions::MAX_GENERATION_BYTES,
    };
    backend.len().map_err(storage)?;
    // The verified existing handle and nonzero-length backend rule out the
    // shared create/open entry point's empty-file initialization path.
    redb::Database::builder()
        .set_cache_size(8 * 1024 * 1024)
        .create_with_backend(backend)
        .map_err(versions::database_error)
}
pub(crate) struct SourceInspection {
    path: PathBuf,
    stamp: SourceStamp,
    root_id: String,
    snapshot: PathBuf,
    probe_stamp: Option<SourceStamp>,
}
impl SourceInspection {
    pub(crate) fn capture(path: &Path, expected: Option<&NativeObjectIdentity>) -> Result<Self> {
        let stamp = SourceStamp::capture_resolved(&path.join("store.redb"))?;
        if let Some(expected) = expected {
            stamp.require_object(expected)?;
        }
        let (facts, snapshot) = versions::existing_snapshot(path)?;
        let probe_stamp = (snapshot != path)
            .then(|| SourceStamp::capture_resolved(&snapshot.join("store.redb")))
            .transpose()?;
        let inspection = Self {
            path: path.to_owned(),
            stamp,
            root_id: facts.root_id,
            snapshot,
            probe_stamp,
        };
        inspection.revalidate()?;
        Ok(inspection)
    }
    pub(super) fn open_selected(self, expected_root: &str) -> Result<redb::Database> {
        if self.root_id != expected_root {
            return Err(DomainError::new(
                "OWNER_IDENTITY_CONFLICT",
                "Selected generation root differs",
            ));
        }
        let file = nw_platform::generation_restoration::open_existing_control_file(
            &self.path.join("store.redb"),
            &self.stamp.object_identity()?,
        )?;
        self.revalidate()?;
        redb::Database::builder()
            .set_cache_size(8 * 1024 * 1024)
            .create_with_backend(redb::backends::FileBackend::new(file))
            .map_err(versions::database_error)
    }

    pub(crate) fn observed(&self) -> (&str, &Path) {
        (&self.root_id, &self.snapshot)
    }
    pub(crate) fn revalidate(&self) -> Result<()> {
        if let Some(probe) = &self.probe_stamp {
            probe.revalidate()?;
        }
        self.stamp.revalidate()
    }
}

fn open_validated_backend(
    path: &Path,
    expected: &NativeObjectIdentity,
    root_id: &str,
    inspection: Option<SourceInspection>,
    validate: impl FnOnce(&Path) -> Result<()>,
) -> Result<redb::Database> {
    let mut timing = crate::media_generations::LifecycleTiming::start(
        "Capture existing control source identity and bounded snapshot",
    );
    let inspection = match inspection {
        Some(inspection) => inspection,
        None => SourceInspection::capture(path, Some(expected))?,
    };
    if inspection.path != path {
        return Err(DomainError::new(
            "SOURCE_CHANGED",
            "Accepted source differs from the inspected generation",
        ));
    }
    inspection.stamp.require_object(expected)?;
    if inspection.root_id != root_id {
        return Err(DomainError::new(
            "OWNER_IDENTITY_CONFLICT",
            "Accepted generation has another root",
        ));
    }
    // Full logical eligibility precedes any writable open of the original object.
    timing.advance("Validate exact control source eligibility");
    validate(&inspection.snapshot)?;
    timing.advance("Revalidate held source and open bounded control backend");
    inspection.revalidate()?;
    open_backend(path, expected)
}

/// Test fault capture uses the very backend that owns redb's byte-range locks.
/// A separately opened Windows handle cannot read those exclusively locked bytes.
#[cfg(test)]
#[derive(Debug)]
struct CaptureBackend(std::sync::Arc<BoundedBackend>);
#[cfg(test)]
impl StorageBackend for CaptureBackend {
    fn len(&self) -> std::result::Result<u64, BackendError> {
        self.0.len()
    }
    fn read(&self, offset: u64, out: &mut [u8]) -> std::result::Result<(), BackendError> {
        self.0.read(offset, out)
    }
    fn set_len(&self, length: u64) -> std::result::Result<(), BackendError> {
        self.0.set_len(length)
    }
    fn sync_data(&self) -> std::result::Result<(), BackendError> {
        self.0.sync_data()
    }
    fn write(&self, offset: u64, data: &[u8]) -> std::result::Result<(), BackendError> {
        self.0.write(offset, data)
    }
    fn close(&self) -> std::result::Result<(), BackendError> {
        self.0.close()
    }
    fn try_lock_range(
        &self,
        start: Bound<u64>,
        end: Bound<u64>,
    ) -> std::result::Result<bool, BackendError> {
        self.0.try_lock_range(start, end)
    }
    fn try_lock_shared_range(
        &self,
        start: Bound<u64>,
        end: Bound<u64>,
    ) -> std::result::Result<bool, BackendError> {
        self.0.try_lock_shared_range(start, end)
    }
    fn lock_range(
        &self,
        start: Bound<u64>,
        end: Bound<u64>,
    ) -> std::result::Result<(), BackendError> {
        self.0.lock_range(start, end)
    }
    fn lock_shared_range(
        &self,
        start: Bound<u64>,
        end: Bound<u64>,
    ) -> std::result::Result<(), BackendError> {
        self.0.lock_shared_range(start, end)
    }
    fn unlock_range(
        &self,
        start: Bound<u64>,
        end: Bound<u64>,
    ) -> std::result::Result<(), BackendError> {
        self.0.unlock_range(start, end)
    }
    fn query_lock_range(
        &self,
        start: Bound<u64>,
        end: Bound<u64>,
    ) -> std::result::Result<bool, BackendError> {
        self.0.query_lock_range(start, end)
    }
}

#[cfg(test)]
impl Store {
    pub(crate) fn capture_dirty_restoration_source(
        &self,
        lease: &RootLease,
        path: &Path,
        authority: &crate::restorations::Authority,
        destination: &Path,
        mutate: impl FnOnce(&redb::Database),
    ) {
        use std::io::Write;
        let expected = &authority.barrier.source_object;
        // Establish the real accepted B/continuity and held-generation authority
        // through the production seam before opening this test-only adapter.
        let validated = self
            .open_restoration_control(lease, path, expected, authority)
            .unwrap();
        drop(validated);
        let file = nw_platform::generation_restoration::open_existing_control_file(
            &path.join("store.redb"),
            expected,
        )
        .unwrap();
        let backend = std::sync::Arc::new(BoundedBackend {
            inner: redb::backends::FileBackend::new(file),
            maximum: 32 * 1024 * 1024,
        });
        assert!(
            backend.len().unwrap() > 0,
            "Empty initialization is unreachable"
        );
        let database = redb::Database::builder()
            .create_with_backend(CaptureBackend(backend.clone()))
            .unwrap();
        mutate(&database);
        backend.sync_data().unwrap();
        let length = backend.len().unwrap();
        let mut output = std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(destination)
            .unwrap();
        let mut buffer = [0u8; 8192];
        let mut offset = 0;
        while offset < length {
            let count = (length - offset).min(buffer.len() as u64) as usize;
            backend.read(offset, &mut buffer[..count]).unwrap();
            output.write_all(&buffer[..count]).unwrap();
            offset += count as u64;
        }
        output.sync_all().unwrap();
        drop(output);
        drop(database);
        drop(backend);
    }
}

pub(crate) fn repair_accepted_source(
    lease: &RootLease,
    path: &Path,
    authority: &crate::restorations::Authority,
    inspection: Option<SourceInspection>,
) -> Result<()> {
    lease.retain_existing_generation(path)?;
    let database = open_validated_backend(
        path,
        &authority.barrier.source_object,
        &authority.record.plan.root_id,
        inspection,
        |snapshot| crate::restorations::validate_source_snapshot(lease, authority, snapshot),
    )?;
    drop(database);
    lease.revalidate()
}

#[cfg(test)]
pub(crate) fn exercise_bounded_existing_backend() {
    use std::io::{Read, Seek, SeekFrom, Write};
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("existing.bin");
    let mut file = std::fs::OpenOptions::new()
        .read(true)
        .write(true)
        .create_new(true)
        .open(&path)
        .unwrap();
    file.write_all(&[7u8; 16]).unwrap();
    let backend = BoundedBackend {
        inner: redb::backends::FileBackend::new(file.try_clone().unwrap()),
        maximum: 32,
    };
    assert_eq!(backend.len().unwrap(), 16);
    assert!(backend.set_len(0).is_err());
    assert!(backend.set_len(33).is_err());
    assert!(backend.write(31, &[1, 2]).is_err());
    assert!(backend.write(u64::MAX, &[1, 2]).is_err());
    assert_eq!(file.metadata().unwrap().len(), 16);
    let mut unchanged = [0u8; 16];
    file.seek(SeekFrom::Start(0)).unwrap();
    file.read_exact(&mut unchanged).unwrap();
    assert_eq!(
        unchanged, [7u8; 16],
        "Rejected operations must not delegate any bytes"
    );
    backend.write(4, &[1, 2]).unwrap();
    backend.sync_data().unwrap();
    let mut written = [0u8; 2];
    backend.read(4, &mut written).unwrap();
    assert_eq!(written, [1, 2]);
    assert!(
        backend
            .try_lock_range(Bound::Included(0), Bound::Included(0))
            .unwrap()
    );
    backend
        .unlock_range(Bound::Included(0), Bound::Included(0))
        .unwrap();
    drop(backend);
    let empty = std::fs::OpenOptions::new()
        .read(true)
        .write(true)
        .create_new(true)
        .open(directory.path().join("empty.bin"))
        .unwrap();
    let empty = BoundedBackend {
        inner: redb::backends::FileBackend::new(empty),
        maximum: 32,
    };
    assert!(
        empty.len().is_err(),
        "redb empty-file initialization must be unreachable"
    );
}
