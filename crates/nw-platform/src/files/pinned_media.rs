//! Keep the reviewed Windows media object read-only until its native Job closes.
use super::{SourceStamp, diagnostic_io_error, source_path};
use nw_domain::{DomainError, Result};
use std::{fs::OpenOptions, os::windows::fs::OpenOptionsExt, path::Path};
use windows_sys::Win32::{
    Foundation::ERROR_SHARING_VIOLATION,
    Storage::FileSystem::{FILE_FLAG_OPEN_REPARSE_POINT, FILE_SHARE_READ},
};

pub struct PinnedMediaSource(SourceStamp);

impl PinnedMediaSource {
    pub fn capture_resolved(path: &Path) -> Result<Self> {
        if source_path(path)? != path {
            return Err(DomainError::new(
                "SOURCE_CHANGED",
                "The NVIDIA input no longer names its reviewed source path",
            ));
        }
        // Deny existing and new write/delete handles, including through aliases.
        let file = OpenOptions::new()
            .read(true)
            .share_mode(FILE_SHARE_READ)
            .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT)
            .security_qos_flags(0)
            .open(path)
            .map_err(|error| {
                if error.raw_os_error() == Some(ERROR_SHARING_VIOLATION as i32) {
                    let mut busy = DomainError::new(
                        "SOURCE_BUSY",
                        "Close the process writing or replacing the reviewed NVIDIA input and retry",
                    );
                    busy.retryable = true;
                    busy
                } else {
                    diagnostic_io_error("gpu_source.open", error)
                }
            })?;
        Ok(Self(SourceStamp::capture_open_resolved(path, file)?))
    }

    pub fn stamp(&self) -> &SourceStamp {
        &self.0
    }
}

#[cfg(test)]
pub(super) fn exercise_sharing() {
    let root = tempfile::tempdir().unwrap();
    let parent = std::fs::canonicalize(root.path()).unwrap();
    let source = parent.join("reviewed.bin");
    let renamed = parent.join("renamed.bin");
    std::fs::write(&source, b"frozen media").unwrap();
    let writer = OpenOptions::new().write(true).open(&source).unwrap();
    let denied = PinnedMediaSource::capture_resolved(&source).err().unwrap();
    assert_eq!(denied.code, "SOURCE_BUSY");
    assert!(denied.retryable);
    drop(writer);

    let pinned = PinnedMediaSource::capture_resolved(&source).unwrap();
    assert!(OpenOptions::new().write(true).open(&source).is_err());
    assert!(std::fs::rename(&source, &renamed).is_err());
    let expected = nw_domain::projects::hash(b"frozen media");
    let token = tokio_util::sync::CancellationToken::new();
    let actual = pinned.stamp().identity_with_limit(&token, 12).unwrap();
    assert_eq!(actual.sha256, expected);
    pinned.stamp().revalidate().unwrap();
    drop(pinned);
    std::fs::rename(&source, &renamed).unwrap();
}
