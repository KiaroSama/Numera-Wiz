//! Reviewed copying, independent byte verification and no-replace publication.
use super::{
    directory::{DirectoryStamp, output_path},
    io_error, path_text,
    source::{SourceStamp, identity, identity_observed},
};
use nw_domain::{
    DomainError, Result,
    records::{FileIdentity, NativeObjectIdentity},
};
use std::{
    io::{Read, Write},
    path::Path,
};
use tokio_util::sync::CancellationToken;

pub fn verified_copy(
    source: &Path,
    destination: &Path,
    cancel: &CancellationToken,
) -> Result<FileIdentity> {
    let expected = identity(source, cancel)?;
    verified_copy_expected(&expected, destination, cancel)
}
pub fn verified_copy_expected(
    expected: &FileIdentity,
    destination: &Path,
    cancel: &CancellationToken,
) -> Result<FileIdentity> {
    let output = output_path(destination)?;
    let parent = DirectoryStamp::capture_resolved(output.parent().expect("validated parent"))?;
    let (staging, actual) = prepare_verified_copy(expected, &output, cancel)?;
    if cancel.is_cancelled() {
        return Err(DomainError::new(
            "CANCELLED",
            "Copy cancelled before publication fence",
        ));
    }
    let staging = crate::publication::RetainedStaging::new(staging)?;
    staging.publish_no_replace(&parent, &output)?;
    Ok(FileIdentity {
        path: path_text(&output)?,
        bytes: actual.bytes,
        sha256: actual.sha256,
    })
}
pub fn prepare_verified_copy(
    expected: &FileIdentity,
    destination: &Path,
    cancel: &CancellationToken,
) -> Result<(tempfile::NamedTempFile, FileIdentity)> {
    let output = output_path(destination)?;
    let parent = output.parent().expect("validated parent");
    let staging = tempfile::NamedTempFile::new_in(parent).map_err(io_error)?;
    copy_into_staging(expected, staging, cancel)
}

pub fn copy_into_staging(
    expected: &FileIdentity,
    staging: tempfile::NamedTempFile,
    cancel: &CancellationToken,
) -> Result<(tempfile::NamedTempFile, FileIdentity)> {
    let source_stamp = SourceStamp::capture_resolved(Path::new(&expected.path))?;
    copy_from_held(expected, source_stamp, staging, cancel)
        .map(|(staging, actual, _)| (staging, actual))
}
pub fn copy_into_staging_bound(
    expected: &FileIdentity,
    object: &NativeObjectIdentity,
    staging: tempfile::NamedTempFile,
    cancel: &CancellationToken,
) -> Result<(tempfile::NamedTempFile, FileIdentity)> {
    copy_into_staging_bound_held(expected, object, staging, cancel)
        .map(|(staging, actual, _)| (staging, actual))
}
/// Retain the exact source lease through post-verification metadata and publication.
pub fn copy_into_staging_bound_held(
    expected: &FileIdentity,
    object: &NativeObjectIdentity,
    staging: tempfile::NamedTempFile,
    cancel: &CancellationToken,
) -> Result<(tempfile::NamedTempFile, FileIdentity, SourceStamp)> {
    let source_stamp = SourceStamp::capture_resolved(Path::new(&expected.path))?;
    source_stamp.require_object(object)?;
    copy_from_held(expected, source_stamp, staging, cancel)
}
/// Copy and independent full-byte verification share one explicit operation budget.
/// Checks run between bounded filesystem calls; admitted synchronous I/O is drained.
pub fn copy_into_staging_observed(
    expected: &FileIdentity,
    object: &NativeObjectIdentity,
    staging: tempfile::NamedTempFile,
    cancel: &CancellationToken,
    deadline: nw_domain::execution::DeadlinePolicy,
    observer: &mut dyn FnMut(nw_domain::execution::StageProgress) -> Result<()>,
) -> Result<(tempfile::NamedTempFile, FileIdentity, SourceStamp)> {
    let source = SourceStamp::capture_resolved(Path::new(&expected.path))?;
    source.require_object(object)?;
    copy_from_held_observed(expected, source, staging, cancel, deadline, observer)
}
struct CopyProgress<'a> {
    started: std::time::Instant,
    sent: std::time::Instant,
    deadline: Option<std::time::Duration>,
    total: u64,
    stage: Option<nw_domain::execution::ProgressStage>,
    coalesced: u64,
    observer: &'a mut dyn FnMut(nw_domain::execution::StageProgress) -> Result<()>,
}
impl CopyProgress<'_> {
    fn report(
        &mut self,
        stage: nw_domain::execution::ProgressStage,
        completed: u64,
        force: bool,
    ) -> Result<()> {
        if self
            .deadline
            .is_some_and(|limit| self.started.elapsed() >= limit)
        {
            return Err(DomainError::new(
                "COPY_TIMEOUT",
                "Reviewed copy/byte-verification deadline expired; admitted I/O drained and no output published",
            ));
        }
        if !force
            && self.stage == Some(stage)
            && self.sent.elapsed()
                < std::time::Duration::from_millis(nw_domain::execution::PROGRESS_INTERVAL_MS)
        {
            self.coalesced = self.coalesced.saturating_add(1);
            return Ok(());
        }
        let progress = nw_domain::execution::StageProgress {
            stage,
            completed_bytes: completed.to_string(),
            total_bytes: self.total.to_string(),
            elapsed_ms: self
                .started
                .elapsed()
                .as_millis()
                .min(u128::from(u64::MAX))
                .to_string(),
            coalesced_updates: self.coalesced.to_string(),
        };
        progress.validate()?;
        (self.observer)(progress)?;
        if self
            .deadline
            .is_some_and(|limit| self.started.elapsed() >= limit)
        {
            return Err(DomainError::new(
                "COPY_TIMEOUT",
                "Reviewed copy deadline expired after its admitted progress boundary drained",
            ));
        }
        self.stage = Some(stage);
        self.sent = std::time::Instant::now();
        Ok(())
    }
}
fn copy_from_held(
    expected: &FileIdentity,
    source_stamp: SourceStamp,
    staging: tempfile::NamedTempFile,
    cancel: &CancellationToken,
) -> Result<(tempfile::NamedTempFile, FileIdentity, SourceStamp)> {
    copy_from_held_observed(
        expected,
        source_stamp,
        staging,
        cancel,
        nw_domain::execution::DeadlinePolicy::Disabled,
        &mut |_| Ok(()),
    )
}
fn copy_from_held_observed(
    expected: &FileIdentity,
    source_stamp: SourceStamp,
    mut staging: tempfile::NamedTempFile,
    cancel: &CancellationToken,
    deadline: nw_domain::execution::DeadlinePolicy,
    observer: &mut dyn FnMut(nw_domain::execution::StageProgress) -> Result<()>,
) -> Result<(tempfile::NamedTempFile, FileIdentity, SourceStamp)> {
    let expected_bytes = expected
        .bytes
        .parse::<u64>()
        .map_err(|_| DomainError::new("INVALID_IDENTITY", "Invalid reviewed byte length"))?;
    use nw_domain::execution::ProgressStage as Stage;
    let started = std::time::Instant::now();
    let mut progress = CopyProgress {
        started,
        sent: started,
        deadline: deadline.duration()?,
        total: expected_bytes,
        stage: None,
        coalesced: 0,
        observer,
    };
    progress.report(Stage::CopyBytes, 0, true)?;
    let mut input = source_stamp.held_file().try_clone().map_err(io_error)?;
    let mut buffer = vec![0; nw_domain::execution::COPY_BUFFER_BYTES];
    let mut copied = 0u64;
    loop {
        if cancel.is_cancelled() {
            return Err(DomainError::new(
                "CANCELLED",
                "Copy cancelled before publication",
            ));
        }
        progress.report(Stage::CopyBytes, copied, false)?;
        let n = input.read(&mut buffer).map_err(io_error)?;
        if n == 0 {
            break;
        }
        copied = copied
            .checked_add(n as u64)
            .ok_or_else(|| DomainError::new("SOURCE_CHANGED", "Copy length overflow"))?;
        if copied > expected_bytes {
            return Err(DomainError::new(
                "SOURCE_CHANGED",
                "Source exceeds its reviewed byte length",
            ));
        }
        staging.write_all(&buffer[..n]).map_err(io_error)?;
    }
    progress.report(Stage::CopyBytes, copied, true)?;
    staging.as_file().sync_all().map_err(io_error)?;
    progress.report(Stage::VerifyStagingBytes, 0, true)?;
    let actual = identity_observed(staging.path(), cancel, |count| {
        progress.report(Stage::VerifyStagingBytes, count, false)
    })?;
    progress.report(Stage::VerifyStagingBytes, expected_bytes, true)?;
    if actual.sha256 != expected.sha256 || actual.bytes != expected.bytes {
        return Err(DomainError::new(
            "VERIFICATION_FAILED",
            "Full source and staging byte digests differ",
        ));
    }
    source_stamp.revalidate()?;
    progress.report(Stage::VerifySourceBytes, 0, true)?;
    let source_identity = identity_observed(Path::new(&expected.path), cancel, |count| {
        progress.report(Stage::VerifySourceBytes, count, false)
    })?;
    if source_identity != *expected {
        return Err(DomainError::new(
            "SOURCE_CHANGED",
            "Source changed during observed copy verification",
        ));
    }
    progress.report(Stage::VerifySourceBytes, expected_bytes, true)?;
    source_stamp.revalidate()?;
    if cancel.is_cancelled() {
        return Err(DomainError::new(
            "CANCELLED",
            "Copy cancelled before publication fence",
        ));
    }
    Ok((staging, actual, source_stamp))
}
