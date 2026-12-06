//! Tie final publication to the bytes independently verified in staging.
use super::{RetainedStaging, filename, open_relative};
use crate::files::{DirectoryStamp, SourceStamp, io_error, native_object};
use nw_domain::{DomainError, Result, records::FileIdentity};
use std::path::{Path, PathBuf};
use tokio_util::sync::CancellationToken;

pub struct VerifiedStagingContent {
    stamp: SourceStamp,
    proof: Option<PathBuf>,
}

fn changed_content() -> DomainError {
    DomainError::new(
        "VERIFICATION_FAILED",
        "Retained staging no longer contains its verified bytes",
    )
}

impl VerifiedStagingContent {
    pub(super) fn require(&self, staging: &RetainedStaging) -> Result<()> {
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
        self.stamp
            .require_object(&staging.object)
            .map_err(|_| changed_content())
    }
}

impl RetainedStaging {
    /// Recheck the same held bytes after intentional timestamp or link changes.
    pub fn verify_content(
        &self,
        expected: &FileIdentity,
        proof: Option<PathBuf>,
        cancel: &CancellationToken,
    ) -> Result<VerifiedStagingContent> {
        self.revalidate()?;
        let expected_len = expected
            .bytes
            .parse::<u64>()
            .map_err(|_| changed_content())?;
        let file = self.file.try_clone().map_err(io_error)?;
        let stamp = SourceStamp::capture_open_resolved(&self.path, file)?;
        let content = VerifiedStagingContent { stamp, proof };
        content.require(self)?;
        if content.stamp.byte_len()? != expected_len
            || content.stamp.identity_with_limit(cancel, expected_len)? != *expected
        {
            return Err(changed_content());
        }
        Ok(content)
    }

    pub fn publish_verified_no_replace(
        &self,
        parent: &DirectoryStamp,
        output: &Path,
        content: &VerifiedStagingContent,
    ) -> Result<()> {
        self.publish_no_replace_with(parent, output, || content.require(self))
    }
}
