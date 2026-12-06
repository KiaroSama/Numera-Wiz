//! Tie final publication to the bytes independently verified in staging.
use super::{RetainedStaging, filename, open_relative};
use crate::files::{DirectoryStamp, SourceStamp, io_error, native_object};
use nw_domain::{
    DomainError, Result,
    file_times::{FileTimeOutcome, FileTimePlan},
    records::FileIdentity,
};
use std::path::{Path, PathBuf};
use tokio_util::sync::CancellationToken;

pub struct VerifiedStagingContent {
    stamp: SourceStamp,
    proof: Option<PathBuf>,
    expected: FileIdentity,
    bytes: u64,
}

fn changed_content() -> DomainError {
    DomainError::new(
        "VERIFICATION_FAILED",
        "Retained staging no longer contains its verified bytes",
    )
}

impl VerifiedStagingContent {
    pub(super) fn has_proof(&self) -> bool {
        self.proof.is_some()
    }

    fn require_stamp(&self, staging: &RetainedStaging, stamp: &SourceStamp) -> Result<()> {
        if let Some(proof) = &self.proof {
            if proof.parent() != Some(staging.directory.path()) {
                return Err(changed_content());
            }
            let opened = open_relative(&staging.directory, filename(proof)?)
                .map_err(|_| changed_content())?;
            if native_object(&opened)? != staging.object {
                return Err(changed_content());
            }
        }
        stamp
            .require_object(&staging.object)
            .map_err(|_| changed_content())?;
        if stamp.byte_len().map_err(|_| changed_content())? != self.bytes {
            return Err(changed_content());
        }
        Ok(())
    }

    pub(super) fn require(&self, staging: &RetainedStaging) -> Result<()> {
        self.require_stamp(staging, &self.stamp)
    }

    fn rehash(&self, stamp: &SourceStamp, cancel: &CancellationToken) -> Result<()> {
        if stamp.identity_with_limit(cancel, self.bytes)? != self.expected {
            return Err(changed_content());
        }
        Ok(())
    }

    pub(super) fn prepare_final_link(
        &self,
        staging: &RetainedStaging,
        cancel: &CancellationToken,
        metadata: Option<(&SourceStamp, &FileTimePlan)>,
    ) -> Result<Option<FileTimeOutcome>> {
        self.require(staging)?;
        // The staging handle is writable. The stamp bounds the interval around
        // the full held digest, and cannot stand in for that digest.
        self.rehash(&self.stamp, cancel)?;
        let outcome = if let Some((source, policy)) = metadata {
            let outcome = crate::file_times::apply(source, &staging.file, policy)?;
            if matches!(policy, FileTimePlan::New) {
                self.require(staging)?;
                Some(outcome)
            } else {
                Some(self.confirm_applied_times(staging, cancel, outcome)?)
            }
        } else {
            self.require(staging)?;
            None
        };
        if cancel.is_cancelled() {
            return Err(DomainError::new(
                "CANCELLED",
                "Cancelled before final publication",
            ));
        }
        Ok(outcome)
    }

    #[cfg(target_os = "linux")]
    fn confirm_applied_times(
        &self,
        staging: &RetainedStaging,
        cancel: &CancellationToken,
        outcome: FileTimeOutcome,
    ) -> Result<FileTimeOutcome> {
        let refreshed = self.verify_timestamped_content(staging, cancel)?;
        let outcome = crate::file_times::confirm_after_verification(&staging.file, outcome)?;
        self.require_stamp(staging, &refreshed)?;
        Ok(outcome)
    }

    #[cfg(not(target_os = "linux"))]
    fn confirm_applied_times(
        &self,
        staging: &RetainedStaging,
        _cancel: &CancellationToken,
        outcome: FileTimeOutcome,
    ) -> Result<FileTimeOutcome> {
        let refreshed = staging.content_stamp()?;
        self.require_stamp(staging, &refreshed)?;
        #[cfg(windows)]
        let mut outcome = outcome;
        #[cfg(windows)]
        outcome
            .scope
            .push_str(" NTFS can defer access-time updates after the handle closes.");
        Ok(outcome)
    }

    #[cfg(target_os = "linux")]
    fn verify_timestamped_content(
        &self,
        staging: &RetainedStaging,
        cancel: &CancellationToken,
    ) -> Result<SourceStamp> {
        // A legitimate timestamp write changes the old stamp. Authenticate
        // the newly captured object with the full original content digest.
        let refreshed = staging.content_stamp_after_times()?;
        self.require_stamp(staging, &refreshed)?;
        self.rehash(&refreshed, cancel)?;
        Ok(refreshed)
    }
}

impl RetainedStaging {
    fn content_stamp(&self) -> Result<SourceStamp> {
        let file = self.file.try_clone().map_err(io_error)?;
        SourceStamp::capture_open_resolved(&self.path, file)
    }

    #[cfg(target_os = "linux")]
    fn content_stamp_after_times(&self) -> Result<SourceStamp> {
        use rustix::fs::{Mode, OFlags, openat};
        let file = openat(
            self.directory.held_file(),
            self.name.as_os_str(),
            OFlags::RDONLY | OFlags::NOFOLLOW | OFlags::CLOEXEC | OFlags::NOATIME,
            Mode::empty(),
        )
        .map_err(io_error)?;
        SourceStamp::capture_open_resolved(&self.path, std::fs::File::from(file))
    }

    /// Retain a previous readback stamp for final verification against the supplied identity.
    pub fn content_from_readback(
        &self,
        stamp: SourceStamp,
        expected: &FileIdentity,
        proof: Option<PathBuf>,
    ) -> Result<VerifiedStagingContent> {
        self.revalidate()?;
        if Path::new(&expected.path) != self.path {
            return Err(changed_content());
        }
        let bytes =
            nw_domain::artifacts::decimal(&expected.bytes).map_err(|_| changed_content())?;
        let content = VerifiedStagingContent {
            stamp,
            proof,
            expected: expected.clone(),
            bytes,
        };
        content.require(self)?;
        Ok(content)
    }

    /// Recheck the same held bytes after intentional timestamp or link changes.
    pub fn verify_content(
        &self,
        expected: &FileIdentity,
        proof: Option<PathBuf>,
        cancel: &CancellationToken,
    ) -> Result<VerifiedStagingContent> {
        let content = self.content_from_readback(self.content_stamp()?, expected, proof)?;
        content.rehash(&content.stamp, cancel)?;
        Ok(content)
    }

    pub fn publish_verified_no_replace(
        &self,
        parent: &DirectoryStamp,
        output: &Path,
        content: &VerifiedStagingContent,
    ) -> Result<()> {
        self.publish_verified_no_replace_with_metadata(
            parent,
            output,
            content,
            &CancellationToken::new(),
            None,
        )
        .map(drop)
    }

    /// Recheck held bytes, apply optional reviewed times and link in one synchronous stage.
    pub fn publish_verified_no_replace_with_metadata(
        &self,
        parent: &DirectoryStamp,
        output: &Path,
        content: &VerifiedStagingContent,
        cancel: &CancellationToken,
        metadata: Option<(&SourceStamp, &FileTimePlan)>,
    ) -> Result<Option<FileTimeOutcome>> {
        let mut outcome = None;
        self.publish_no_replace_with(parent, output, || {
            outcome = content.prepare_final_link(self, cancel, metadata)?;
            Ok(())
        })?;
        Ok(outcome)
    }
}

#[cfg(test)]
pub(super) fn exercise_standalone_cleanup(root: &Path) {
    use std::io::Write;

    let mut temporary =
        RetainedStaging::create_standalone_file(&mut tempfile::Builder::new(), root).unwrap();
    temporary.write_all(b"standalone payload").unwrap();
    let path = temporary.path().to_owned();
    let staged = RetainedStaging::new_standalone(temporary).unwrap();
    let cancel = CancellationToken::new();
    let expected = crate::files::identity(&path, &cancel).unwrap();
    cancel.cancel();
    assert_eq!(
        staged
            .verify_content(&expected, None, &cancel)
            .err()
            .unwrap()
            .code,
        "CANCELLED"
    );
    drop(staged);
    #[cfg(windows)]
    assert!(!path.exists());
    #[cfg(not(windows))]
    assert_eq!(std::fs::read(&path).unwrap(), b"standalone payload");

    let mut temporary =
        RetainedStaging::create_standalone_file(&mut tempfile::Builder::new(), root).unwrap();
    temporary.write_all(b"exact standalone bytes").unwrap();
    let path = temporary.path().to_owned();
    let displaced = root.join("moved-standalone");
    let staged = RetainedStaging::new_standalone(temporary).unwrap();
    std::fs::rename(&path, &displaced).unwrap();
    std::fs::write(&path, b"unrelated bytes").unwrap();
    assert!(staged.revalidate().is_err());
    drop(staged);
    assert_eq!(std::fs::read(path).unwrap(), b"unrelated bytes");
    assert_eq!(std::fs::read(displaced).unwrap(), b"exact standalone bytes");

    #[cfg(windows)]
    exercise_windows_standalone_adoption(root);
}

#[cfg(all(test, windows))]
fn exercise_windows_standalone_adoption(root: &Path) {
    use std::{
        io::{ErrorKind, Write},
        os::windows::fs::{MetadataExt, OpenOptionsExt},
    };
    use windows_sys::Win32::Storage::FileSystem::{
        FILE_ATTRIBUTE_HIDDEN, FILE_ATTRIBUTE_TEMPORARY,
    };

    let mut builder = tempfile::Builder::new();
    builder.prefix("standalone-before-adoption").rand_bytes(0);
    let mut temporary = RetainedStaging::create_standalone_file(&mut builder, root).unwrap();
    temporary.write_all(b"original payload bytes").unwrap();
    assert_eq!(
        temporary.as_file().metadata().unwrap().file_attributes() & FILE_ATTRIBUTE_TEMPORARY,
        0
    );
    let path = temporary.path().to_owned();
    let displaced = root.join("standalone-before-adoption-original");
    std::fs::rename(&path, &displaced).unwrap();
    let mut replacement = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .attributes(FILE_ATTRIBUTE_HIDDEN)
        .open(&path)
        .unwrap();
    replacement.write_all(b"unrelated hidden file").unwrap();
    drop(replacement);
    let attributes = std::fs::metadata(&path).unwrap().file_attributes();
    assert_ne!(attributes & FILE_ATTRIBUTE_HIDDEN, 0);

    assert_eq!(
        RetainedStaging::create_standalone_file(&mut builder, root)
            .unwrap_err()
            .kind(),
        ErrorKind::AlreadyExists
    );
    assert_eq!(
        RetainedStaging::new_standalone(temporary)
            .err()
            .unwrap()
            .code,
        "TARGET_CHANGED"
    );
    assert_eq!(
        std::fs::metadata(&path).unwrap().file_attributes(),
        attributes
    );
    assert_eq!(std::fs::read(path).unwrap(), b"unrelated hidden file");
    assert_eq!(std::fs::read(displaced).unwrap(), b"original payload bytes");
}

#[cfg(test)]
pub(super) fn exercise_final_digest(
    root: &Path,
    parent: &DirectoryStamp,
    changed: RetainedStaging,
) {
    use std::io::Write;

    let proof = changed
        .create_proof(std::ffi::OsStr::new("changed-proof"))
        .unwrap();
    let cancel = CancellationToken::new();
    let expected = crate::files::identity(changed.path(), &cancel).unwrap();
    let verified = changed
        .verify_content(&expected, Some(proof.clone()), &cancel)
        .unwrap();
    #[cfg(target_os = "linux")]
    {
        changed
            .file
            .set_times(std::fs::FileTimes::new().set_accessed(
                std::time::UNIX_EPOCH + std::time::Duration::from_secs(1_700_000_000),
            ))
            .unwrap();
        let refreshed = verified
            .verify_timestamped_content(&changed, &cancel)
            .unwrap();
        verified.require_stamp(&changed, &refreshed).unwrap();
        assert_eq!(
            crate::file_times::capture(&changed.file)
                .unwrap()
                .accessed_ns,
            "1700000000000000000",
        );
    }
    let different = vec![b'!'; expected.bytes.parse::<usize>().unwrap()];
    std::fs::OpenOptions::new()
        .write(true)
        .open(&proof)
        .unwrap()
        .write_all(&different)
        .unwrap();
    #[cfg(target_os = "linux")]
    assert_eq!(
        verified
            .verify_timestamped_content(&changed, &cancel)
            .err()
            .unwrap()
            .code,
        "VERIFICATION_FAILED",
    );
    assert!(crate::files::same_object(changed.path(), &proof).unwrap());
    let output = root.join("changed.mkv");
    assert_eq!(
        changed
            .publish_verified_no_replace(parent, &output, &verified)
            .unwrap_err()
            .code,
        "VERIFICATION_FAILED"
    );
    let stable = SourceStamp::capture_resolved(changed.path()).unwrap();
    let obsolete = changed
        .content_from_readback(stable, &expected, Some(proof))
        .unwrap();
    assert_eq!(
        changed
            .publish_verified_no_replace(parent, &output, &obsolete)
            .unwrap_err()
            .code,
        "VERIFICATION_FAILED"
    );
    assert!(!output.exists());
}
