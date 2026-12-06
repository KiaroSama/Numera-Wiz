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
    destination: Option<(PathBuf, DirectoryStamp)>,
    staging: ClientStaging,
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
        let staging = ClientStaging::for_output(&parent)?;
        Ok(Self {
            destination: Some((output, parent)),
            staging,
            verifier: ProgramStreamVerifier::default(),
        })
    }

    pub fn create_playback(directory: &Path) -> Result<Self> {
        let parent = DirectoryStamp::capture_resolved(directory)?;
        let staging = ClientStaging::for_playback(&parent)?;
        Ok(Self {
            destination: None,
            staging,
            verifier: ProgramStreamVerifier::default(),
        })
    }

    pub fn write(&mut self, bytes: &[u8]) -> Result<()> {
        self.verifier.push(bytes)?;
        self.staging.writer()?.write_all(bytes).map_err(io_error)?;
        Ok(())
    }

    pub fn finish(mut self, control: &SaveControl) -> Result<()> {
        let _reader = self.verify(control)?;
        let (output, parent) = self.destination.as_ref().ok_or_else(|| {
            DomainError::new(
                "COPY_STATE_CONFLICT",
                "Program playback has no save destination",
            )
        })?;
        let destination = crate::claims::Destination::reviewed(output, &parent.object_identity()?)?;
        let claims = crate::claims::DestinationClaims::try_acquire(vec![destination])?;
        claims.revalidate()?;
        control.begin_commit()?;
        self.staging.publish(parent, output)
    }

    /// Keep the independently verified read-only descriptor without publishing a client file.
    pub fn finish_playback(mut self, control: &SaveControl) -> Result<VerifiedProgramInput> {
        let mut reader = self.verify(control)?;
        reader.rewind().map_err(io_error)?;
        if let Err(error) = self.staging.settle()
            && !(cfg!(target_os = "macos")
                && self.destination.is_none()
                && error.code == "CLIENT_STAGING_CLEANUP_PENDING")
        {
            return Err(error);
        }
        control.check()?;
        Ok(VerifiedProgramInput(reader))
    }

    fn verify(&mut self, control: &SaveControl) -> Result<File> {
        control.check()?;
        let expected = std::mem::take(&mut self.verifier).finish()?;
        self.staging.writer()?.sync_all().map_err(io_error)?;
        let mut reader = self.staging.reader()?;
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
        let file = copy.staging.writer().unwrap();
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

        let directory =
            crate::security::private_directory(&root.path().join("program-monitor")).unwrap();
        assert_eq!(std::fs::read_dir(&directory).unwrap().count(), 0);
        let mut copy = ProgramPreviewCopy::create_playback(&directory).unwrap();
        #[cfg(target_os = "linux")]
        assert!(copy.staging.preserved_name().is_none());
        #[cfg(target_os = "macos")]
        let retained = copy.staging.preserved_name().unwrap().to_owned();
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
        drop(playback);
        #[cfg(target_os = "macos")]
        {
            assert_eq!(
                std::fs::read(&retained).unwrap(),
                b"verified playback bytes"
            );
            assert_eq!(std::fs::read_dir(&directory).unwrap().count(), 1);
        }
        #[cfg(any(target_os = "linux", windows))]
        assert_eq!(std::fs::read_dir(&directory).unwrap().count(), 0);

        let mut copy = ProgramPreviewCopy::create_playback(&directory).unwrap();
        #[cfg(target_os = "macos")]
        let cancelled_stage = copy.staging.preserved_name().unwrap().to_owned();
        copy.write(b"cancelled playback bytes").unwrap();
        let control = SaveControl::default();
        assert!(control.cancel());
        assert_eq!(
            copy.finish_playback(&control).err().unwrap().code,
            "CANCELLED"
        );
        #[cfg(target_os = "macos")]
        {
            assert_ne!(retained, cancelled_stage);
            assert_eq!(
                std::fs::read(cancelled_stage).unwrap(),
                b"cancelled playback bytes"
            );
            assert_eq!(std::fs::read_dir(&directory).unwrap().count(), 2);
        }
        #[cfg(any(target_os = "linux", windows))]
        assert_eq!(std::fs::read_dir(&directory).unwrap().count(), 0);
        assert_eq!(std::fs::read(&output).unwrap(), b"initializationfragment");
        assert!(!unavailable.exists());
    }
}
