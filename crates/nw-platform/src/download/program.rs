//! Verified client publication for a program stream without a predeclared digest.
use super::*;
use nw_domain::{
    artifacts::ARTIFACT_CHUNK_BYTES, preview::program_delivery::ProgramStreamVerifier,
};
use std::fs::File;

pub struct VerifiedProgramInput(File);

impl VerifiedProgramInput {
    pub fn into_file(self) -> File {
        self.0
    }
}

pub struct ProgramPreviewCopy {
    output: PathBuf,
    parent: DirectoryStamp,
    staging: Option<RetainedStaging>,
    verifier: ProgramStreamVerifier,
}

impl ProgramPreviewCopy {
    pub fn create(output: &Path) -> Result<Self> {
        let output = output_path(output)?;
        let parent = DirectoryStamp::capture_resolved(output.parent().ok_or_else(|| {
            DomainError::new(
                "PATH_DENIED",
                "A program preview destination parent is required",
            )
        })?)?;
        let file = tempfile::Builder::new()
            .prefix(".numera-wiz-program-")
            .tempfile_in(parent.path())
            .map_err(io_error)?;
        let staging = RetainedStaging::new(file)?;
        Ok(Self {
            output,
            parent,
            staging: Some(staging),
            verifier: ProgramStreamVerifier::default(),
        })
    }

    pub fn write(&mut self, bytes: &[u8]) -> Result<()> {
        self.verifier.push(bytes)?;
        let staging = self.staging.as_mut().ok_or_else(staging_unavailable)?;
        staging
            .client_write_handle()
            .write_all(bytes)
            .map_err(io_error)?;
        Ok(())
    }

    pub fn finish(mut self, control: &SaveControl) -> Result<()> {
        let _reader = self.verify(control)?;
        let staging = self.staging.as_ref().ok_or_else(staging_unavailable)?;
        let destination =
            crate::claims::Destination::reviewed(&self.output, &self.parent.object_identity()?)?;
        let claims = crate::claims::DestinationClaims::try_acquire(vec![destination])?;
        claims.revalidate()?;
        control.begin_commit()?;
        staging.publish_no_replace(&self.parent, &self.output)
    }

    /// Keep the independently verified read-only descriptor without publishing a client file.
    pub fn finish_playback(mut self, control: &SaveControl) -> Result<VerifiedProgramInput> {
        let mut reader = self.verify(control)?;
        reader.rewind().map_err(io_error)?;
        self.staging
            .take()
            .ok_or_else(staging_unavailable)?
            .remove_owned_name()?;
        control.check()?;
        Ok(VerifiedProgramInput(reader))
    }

    fn verify(&mut self, control: &SaveControl) -> Result<File> {
        control.check()?;
        let expected = std::mem::take(&mut self.verifier).finish()?;
        let staging = self.staging.as_mut().ok_or_else(staging_unavailable)?;
        staging.client_write_handle().sync_all().map_err(io_error)?;
        let mut reader = staging.client_read_handle()?;
        let mut file = (&mut reader).take(expected.bytes + 1);
        let mut read_back = ProgramStreamVerifier::default();
        let mut buffer = vec![0; ARTIFACT_CHUNK_BYTES];
        loop {
            control.check()?;
            let count = file.read(&mut buffer).map_err(io_error)?;
            if count == 0 {
                break;
            }
            read_back.push(&buffer[..count])?;
        }
        if read_back.finish()? != expected {
            return Err(DomainError::new(
                "ARTIFACT_CHANGED",
                "Flushed program preview differs from the delivered bytes",
            ));
        }
        Ok(reader)
    }
}

fn staging_unavailable() -> DomainError {
    DomainError::new(
        "COPY_STATE_CONFLICT",
        "Program preview staging is unavailable",
    )
}

impl Drop for ProgramPreviewCopy {
    fn drop(&mut self) {
        let Some(staging) = self.staging.take() else {
            return;
        };
        if staging.remove_owned_name().is_err() {
            tracing::warn!("Program preview staging cleanup pending");
        }
    }
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;

    pub(in crate::download) fn verify_program_copy() {
        let root = tempfile::tempdir().unwrap();
        let output = root.path().join("captured.mp4");
        let mut copy = ProgramPreviewCopy::create(&output).unwrap();
        copy.write(b"initialization").unwrap();
        copy.write(b"fragment").unwrap();
        assert!(!output.exists());
        copy.finish(&SaveControl::default()).unwrap();
        assert_eq!(std::fs::read(&output).unwrap(), b"initializationfragment");
        assert!(ProgramPreviewCopy::create(&output).is_err());

        let unavailable = root.path().join("unavailable.mp4");
        let mut copy = ProgramPreviewCopy::create(&unavailable).unwrap();
        assert!(copy.write(&vec![0; ARTIFACT_CHUNK_BYTES + 1]).is_err());
        drop(copy);
        assert!(!unavailable.exists());

        let mut copy = ProgramPreviewCopy::create(&unavailable).unwrap();
        copy.write(b"validated").unwrap();
        let file = copy.staging.as_mut().unwrap().client_write_handle();
        file.rewind().unwrap();
        file.write_all(b"invalid!!").unwrap();
        assert!(copy.finish(&SaveControl::default()).is_err());
        assert!(!unavailable.exists());

        let mut copy = ProgramPreviewCopy::create(&unavailable).unwrap();
        copy.write(b"complete bytes").unwrap();
        let control = SaveControl::default();
        assert!(control.cancel());
        assert_eq!(copy.finish(&control).unwrap_err().code, "CANCELLED");
        assert!(!unavailable.exists());

        let mut copy = ProgramPreviewCopy::create(&unavailable).unwrap();
        copy.write(b"verified playback bytes").unwrap();
        let mut playback = copy
            .finish_playback(&SaveControl::default())
            .unwrap()
            .into_file();
        assert!(!unavailable.exists());
        let mut bytes = Vec::new();
        playback.read_to_end(&mut bytes).unwrap();
        assert_eq!(bytes, b"verified playback bytes");
        assert!(playback.write_all(b"not writable").is_err());
    }
}
