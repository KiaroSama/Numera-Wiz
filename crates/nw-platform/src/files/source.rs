//! Retained source identity, content verification and reviewed pathname binding.
use super::{
    diagnostic_io_error, io_error,
    native::{native_change_time, native_object, open_regular_handle},
    path_text,
};
use nw_domain::{
    DomainError, Result,
    records::{FileIdentity, NativeObjectIdentity},
};
use sha2::{Digest, Sha256};
use std::{
    fs::{self, File},
    io::{Read, Seek, SeekFrom},
    path::{Path, PathBuf},
};
use tokio_util::sync::CancellationToken;

pub fn source_path(path: &Path) -> Result<PathBuf> {
    let meta = fs::symlink_metadata(path)
        .map_err(|error| diagnostic_io_error("source_path.metadata", error))?;
    if meta.file_type().is_symlink() || !meta.is_file() {
        return Err(DomainError::new(
            "PATH_DENIED",
            "Source must be an admitted regular file; symbolic links are not followed",
        ));
    }
    fs::canonicalize(path).map_err(|error| diagnostic_io_error("source_path.canonicalize", error))
}
/// Open the checked native input without following a final link or waiting on a FIFO.
pub fn open_regular_read(path: &Path) -> Result<File> {
    let canonical = source_path(path)?;
    if path.is_absolute() && canonical != path {
        return Err(DomainError::new(
            "SOURCE_CHANGED",
            "Admitted source pathname now resolves to another object location",
        ));
    }
    open_regular_handle(&canonical)
}

pub fn identity(path: &Path, cancel: &CancellationToken) -> Result<FileIdentity> {
    identity_observed(path, cancel, |_| Ok(()))
}
pub(super) fn identity_observed(
    path: &Path,
    cancel: &CancellationToken,
    mut on_bytes: impl FnMut(u64) -> Result<()>,
) -> Result<FileIdentity> {
    on_bytes(0)?;
    let canonical = source_path(path)?;
    let mut file = open_regular_handle(&canonical)?;
    identity_opened_observed(
        canonical,
        &mut file,
        cancel,
        256 * 1024 * 1024 * 1024,
        on_bytes,
    )
}
fn identity_opened_observed(
    canonical: PathBuf,
    file: &mut File,
    cancel: &CancellationToken,
    maximum_bytes: u64,
    mut on_bytes: impl FnMut(u64) -> Result<()>,
) -> Result<FileIdentity> {
    file.seek(SeekFrom::Start(0))
        .map_err(|error| diagnostic_io_error("identity.seek", error))?;
    let before = file
        .metadata()
        .map_err(|error| diagnostic_io_error("identity.metadata_before", error))?;
    if before.len() > 256 * 1024 * 1024 * 1024 {
        return Err(DomainError::new(
            "RESOURCE_LIMIT",
            "Source exceeds the development adapter's 256 GiB bound",
        ));
    }
    if before.len() > maximum_bytes {
        return Err(DomainError::new(
            "RESOURCE_LIMIT",
            "Opened source exceeds its admitted identity byte budget",
        ));
    }
    let mut hash = Sha256::new();
    let mut buffer = vec![0; 1024 * 1024];
    let mut count = 0u64;
    loop {
        if cancel.is_cancelled() {
            return Err(DomainError::new("CANCELLED", "Identity read cancelled"));
        }
        if count == before.len() {
            break;
        }
        let read_bytes = (before.len() - count).min(buffer.len() as u64) as usize;
        let n = file
            .read(&mut buffer[..read_bytes])
            .map_err(|error| diagnostic_io_error("identity.read", error))?;
        if n == 0 {
            break;
        }
        hash.update(&buffer[..n]);
        count += n as u64;
        on_bytes(count)?;
        if count > before.len() {
            return Err(DomainError::new(
                "SOURCE_CHANGED",
                "Source grew while hashing",
            ));
        }
    }
    let after = file
        .metadata()
        .map_err(|error| diagnostic_io_error("identity.metadata_after", error))?;
    if before.len() != after.len()
        || count != before.len()
        || before.modified().ok() != after.modified().ok()
    {
        return Err(DomainError::new(
            "SOURCE_CHANGED",
            "Source changed while hashing",
        ));
    }
    Ok(FileIdentity {
        path: path_text(&canonical)?,
        bytes: count.to_string(),
        sha256: hex::encode(hash.finalize()),
    })
}
pub fn revalidate(expected: &FileIdentity, cancel: &CancellationToken) -> Result<()> {
    let bytes = expected.bytes.parse::<u64>().map_err(|_| {
        DomainError::new(
            "INVALID_IDENTITY",
            "Expected source length must be a decimal string",
        )
    })?;
    if bytes.to_string() != expected.bytes {
        return Err(DomainError::new(
            "INVALID_IDENTITY",
            "Expected source length must be canonical",
        ));
    }
    // A frozen path is already canonical. Do not normalize a new alias and read
    // another location before discovering that its identity differs.
    let stamp = SourceStamp::capture_resolved(Path::new(&expected.path))?;
    if stamp.byte_len()? != bytes || &stamp.identity_with_limit(cancel, bytes)? != expected {
        return Err(DomainError::new(
            "SOURCE_CHANGED",
            "Reviewed bytes no longer match their identity",
        ));
    }
    Ok(())
}

/// Hold physical identity and a cheap change stamp across expensive preflight and acceptance.
/// This supplements the full content digest; metadata is never a replacement for that digest.
pub struct SourceStamp {
    path: PathBuf,
    handle: same_file::Handle,
    object: NativeObjectIdentity,
    bytes: u64,
    modified: std::time::SystemTime,
    change_time: (i64, i64),
}
impl SourceStamp {
    pub fn capture_resolved(path: &Path) -> Result<Self> {
        let canonical = source_path(path)?;
        if canonical != path {
            return Err(DomainError::new(
                "SOURCE_CHANGED",
                "Preflight source no longer matches its admitted canonical path",
            ));
        }
        let file = open_regular_handle(&canonical)?;
        Self::capture_open_resolved(&canonical, file)
    }
    /// Bind an already opened regular input to its canonical physical path.
    pub fn capture_open_resolved(path: &Path, file: File) -> Result<Self> {
        let canonical = source_path(path)?;
        if canonical != path {
            return Err(DomainError::new(
                "SOURCE_CHANGED",
                "Preflight source no longer matches its admitted canonical path",
            ));
        }
        let path = canonical;
        let handle = same_file::Handle::from_file(file).map_err(io_error)?;
        let metadata = handle.as_file().metadata().map_err(io_error)?;
        if !metadata.is_file() {
            return Err(DomainError::new(
                "INPUT_DENIED",
                "A regular held source is required",
            ));
        }
        let object = native_object(handle.as_file())?;
        let change_time = native_change_time(handle.as_file())?;
        let stamp = Self {
            path,
            handle,
            object,
            bytes: metadata.len(),
            modified: metadata.modified().map_err(io_error)?,
            change_time,
        };
        stamp.revalidate()?;
        Ok(stamp)
    }
    pub fn object_identity(&self) -> Result<NativeObjectIdentity> {
        self.revalidate()?;
        Ok(self.object.clone())
    }
    /// Size of the held, still-current source; metadata is not a content identity.
    pub fn byte_len(&self) -> Result<u64> {
        self.revalidate()?;
        Ok(self.bytes)
    }
    /// Clone the held content handle for a sequential consumer, which must rewind before reading.
    pub fn try_clone_file(&self) -> Result<File> {
        self.revalidate()?;
        self.handle.as_file().try_clone().map_err(io_error)
    }
    /// Hash only the retained source handle. Path checks never select the content reader.
    pub fn identity_with_limit(
        &self,
        cancel: &CancellationToken,
        maximum_bytes: u64,
    ) -> Result<FileIdentity> {
        let mut file = self.try_clone_file()?;
        let identity =
            identity_opened_observed(self.path.clone(), &mut file, cancel, maximum_bytes, |_| {
                Ok(())
            })?;
        self.revalidate()?;
        Ok(identity)
    }
    pub fn require_object(&self, expected: &NativeObjectIdentity) -> Result<()> {
        if &self.object_identity()? != expected {
            return Err(DomainError::new(
                "SOURCE_CHANGED",
                "Registered native object no longer matches its original physical identity",
            ));
        }
        Ok(())
    }
    pub(crate) fn held_file(&self) -> &File {
        self.handle.as_file()
    }
    pub(crate) fn same_as(&self, other: &Self) -> bool {
        self.object == other.object
    }
    pub fn revalidate(&self) -> Result<()> {
        let changed = || {
            DomainError::new(
                "SOURCE_CHANGED",
                "Source physical identity or change stamp no longer matches preflight",
            )
        };
        let path = source_path(&self.path).map_err(|_| changed())?;
        let current =
            same_file::Handle::from_file(open_regular_handle(&path).map_err(|_| changed())?)
                .map_err(|_| changed())?;
        let metadata = current.as_file().metadata().map_err(|_| changed())?;
        if path != self.path
            || current != self.handle
            || native_object(current.as_file()).map_err(|_| changed())? != self.object
            || metadata.len() != self.bytes
            || metadata.modified().map_err(|_| changed())? != self.modified
            || native_change_time(current.as_file()).map_err(|_| changed())? != self.change_time
        {
            return Err(changed());
        }
        Ok(())
    }
}

pub fn source_object(path: &Path) -> Result<NativeObjectIdentity> {
    SourceStamp::capture_resolved(&source_path(path)?)?.object_identity()
}
pub fn revalidate_source_object(path: &Path, expected: &NativeObjectIdentity) -> Result<()> {
    SourceStamp::capture_resolved(path)?.require_object(expected)
}

pub fn same_object(first: &Path, second: &Path) -> Result<bool> {
    let first = SourceStamp::capture_resolved(&source_path(first)?)?;
    let second = SourceStamp::capture_resolved(&source_path(second)?)?;
    let same = first.same_as(&second);
    first.revalidate()?;
    second.revalidate()?;
    Ok(same)
}
