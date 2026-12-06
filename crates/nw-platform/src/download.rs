//! A user-selected artifact transfer is a client copy, never a new producer job.
mod program;
mod staging;
use crate::files::{DirectoryStamp, io_error, output_path, path_text};
use nw_domain::{
    DomainError, Result,
    artifacts::ArtifactManifest,
    download::{DownloadVerifier, SaveControl, SaveReceipt},
};
pub use program::{ProgramPreviewCopy, VerifiedProgramInput};
use sha2::{Digest, Sha256};
use staging::ClientStaging;
use std::{
    io::{Read, Seek, SeekFrom, Write},
    path::{Path, PathBuf},
};

/// Save a bounded client document after checking its digest and the flushed bytes.
pub fn save_verified_document(output: &Path, bytes: &[u8], sha256: &str) -> Result<()> {
    save_verified_bytes(
        output,
        bytes,
        sha256,
        nw_domain::commands::MAX_RESULT_BYTES,
        None,
    )
}

/// Save a complete retained preview using its owner-recorded SHA-256.
pub fn save_verified_preview(
    output: &Path,
    bytes: &[u8],
    sha256: &str,
    control: &SaveControl,
) -> Result<()> {
    control.check()?;
    save_verified_bytes(
        output,
        bytes,
        sha256,
        nw_domain::preview::MAX_SOURCE_SEGMENT_BYTES,
        Some(control),
    )
}

fn save_verified_bytes(
    output: &Path,
    bytes: &[u8],
    sha256: &str,
    limit: usize,
    control: Option<&SaveControl>,
) -> Result<()> {
    if bytes.is_empty() || bytes.len() > limit || hex::encode(Sha256::digest(bytes)) != sha256 {
        return Err(DomainError::new(
            "ARTIFACT_CHANGED",
            "Client file differs from its accepted digest or byte limit",
        ));
    }
    let output = output_path(output)?;
    let parent =
        DirectoryStamp::capture_resolved(output.parent().expect("Resolved output parent"))?;
    let mut staging = ClientStaging::for_output(&parent)?;
    let file = staging.writer()?;
    file.write_all(bytes).map_err(io_error)?;
    file.sync_all().map_err(io_error)?;
    file.rewind().map_err(io_error)?;
    let mut checked = Vec::new();
    file.take((bytes.len() + 1) as u64)
        .read_to_end(&mut checked)
        .map_err(io_error)?;
    if checked != bytes {
        return Err(DomainError::new(
            "ARTIFACT_CHANGED",
            "Flushed client file differs from its accepted bytes",
        ));
    }
    let destination = crate::claims::Destination::reviewed(&output, &parent.object_identity()?)?;
    let claims = crate::claims::DestinationClaims::try_acquire(vec![destination])?;
    claims.revalidate()?;
    if let Some(control) = control {
        control.begin_commit()?;
    }
    staging.publish(&parent, &output)
}

pub struct ClientCopy {
    output: PathBuf,
    parent: DirectoryStamp,
    staging: ClientStaging,
    verifier: Option<DownloadVerifier>,
    copied: u64,
}
impl ClientCopy {
    pub fn create(output: &Path, manifest: &ArtifactManifest) -> Result<Self> {
        let verifier = DownloadVerifier::new(manifest)?;
        let output = output_path(output)?;
        let parent = DirectoryStamp::capture_resolved(output.parent().ok_or_else(|| {
            DomainError::new("PATH_DENIED", "A client destination parent is required")
        })?)?;
        let staging = ClientStaging::for_output(&parent)?;
        Ok(Self {
            output,
            parent,
            staging,
            verifier: Some(verifier),
            copied: 0,
        })
    }
    pub fn write(&mut self, bytes: &[u8]) -> Result<()> {
        let verifier = self.verifier.as_mut().ok_or_else(|| {
            DomainError::new(
                "COPY_STATE_CONFLICT",
                "Client verification is already finished",
            )
        })?;
        verifier.push(bytes)?;
        self.staging.writer()?.write_all(bytes).map_err(io_error)?;
        self.copied = verifier.received_bytes();
        Ok(())
    }
    pub fn copied(&self) -> u64 {
        self.copied
    }
    pub fn finish(mut self, control: &SaveControl) -> Result<SaveReceipt> {
        control.check()?;
        let verifier = self.verifier.take().ok_or_else(|| {
            DomainError::new(
                "COPY_STATE_CONFLICT",
                "Client verification is already finished",
            )
        })?;
        let mut receipt = verifier.finish(path_text(&self.output)?)?;
        let file = self.staging.writer()?;
        file.flush().map_err(io_error)?;
        file.sync_all().map_err(io_error)?;
        // Verify the flushed file independently of the network digest before publishing it.
        file.seek(SeekFrom::Start(0)).map_err(io_error)?;
        let mut hash = Sha256::new();
        let mut total = 0u64;
        let mut buffer = vec![0; nw_domain::artifacts::ARTIFACT_CHUNK_BYTES];
        loop {
            control.check()?;
            let count = file.read(&mut buffer).map_err(io_error)?;
            if count == 0 {
                break;
            }
            hash.update(&buffer[..count]);
            total = total.checked_add(count as u64).ok_or_else(|| {
                DomainError::new("ARTIFACT_CHANGED", "Client staging byte count overflowed")
            })?;
        }
        if total.to_string() != receipt.encoded_byte_count
            || hex::encode(hash.finalize()) != receipt.sha256
        {
            return Err(DomainError::new(
                "ARTIFACT_CHANGED",
                "Flushed client staging did not match the selected artifact",
            ));
        }
        self.parent.revalidate()?;
        let destination =
            crate::claims::Destination::reviewed(&self.output, &self.parent.object_identity()?)?;
        // Client copies participate in the same cross-root writer namespace.
        // Contention is explicit and nonblocking; no held filesystem write is dropped.
        let claims = crate::claims::DestinationClaims::try_acquire(vec![destination])?;
        claims.revalidate()?;
        control.check()?;
        // Once this wins, cancellation reports that publication is already underway.
        control.begin_commit()?;
        self.staging.publish(&self.parent, &self.output)?;
        if self.staging.settle().is_err() {
            receipt
                .warnings
                .push("CLIENT_STAGING_CLEANUP_PENDING".into());
        }
        Ok(receipt)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use nw_domain::artifacts::ARTIFACT_CHUNK_BYTES;
    use std::sync::Mutex;

    // Separate temp destinations can still collide in the user-wide publication
    // stripes. The copy-integrity fixtures require uncontended publication.
    static PUBLICATION_FIXTURE: Mutex<()> = Mutex::new(());

    fn manifest(bytes: &[u8]) -> ArtifactManifest {
        ArtifactManifest {
            schema_version: 1,
            suggested_name: Some("test-copy.mkv".into()),
            artifact_id: "job-copy-test".into(),
            manifest_uri: "numera://artifact/job-copy-test/manifest".into(),
            job_id: "copy-test".into(),
            plan_id: "plan".into(),
            mime_type: "application/octet-stream".into(),
            encoded_byte_count: bytes.len().to_string(),
            sha256: hex::encode(Sha256::digest(bytes)),
            availability: "retained_published_object".into(),
            expires_at: None,
            retrieval_methods: vec!["authenticated_http_when_enabled".into()],
            bytes_route: Some("/api/v1/artifacts/job-copy-test/bytes".into()),
            max_chunk_bytes: ARTIFACT_CHUNK_BYTES as u32,
        }
    }
    fn fixture_copy(output: &Path, manifest: &ArtifactManifest, named: bool) -> ClientCopy {
        let mut copy = ClientCopy::create(output, manifest).unwrap();
        if named && copy.staging.preserved_name().is_none() {
            copy.staging = ClientStaging::named(&copy.parent).unwrap();
        }
        copy
    }

    fn retained_after_settlement(copy: &ClientCopy) -> Option<PathBuf> {
        copy.staging
            .preserved_name()
            .filter(|_| !cfg!(windows))
            .map(Path::to_owned)
    }

    fn assert_failed_stage(retained: Option<PathBuf>, bytes: &[u8], expected: &mut Vec<PathBuf>) {
        if let Some(stage) = retained {
            assert_eq!(std::fs::read(&stage).unwrap(), bytes);
            expected.push(stage);
        }
    }

    fn assert_entries(directory: &Path, expected: &[PathBuf]) {
        let names = std::fs::read_dir(directory)
            .unwrap()
            .map(|entry| entry.unwrap().file_name())
            .collect::<std::collections::BTreeSet<_>>();
        assert_eq!(
            names,
            expected
                .iter()
                .map(|path| path.file_name().unwrap().to_owned())
                .collect(),
        );
    }

    #[test]
    fn real_client_copy_verifies_flushed_bytes_and_preserves_a_late_collision() {
        let _fixture = PUBLICATION_FIXTURE.lock().unwrap();
        verify_copy_and_collision(false);
        #[cfg(target_os = "linux")]
        verify_copy_and_collision(true);
    }

    fn verify_copy_and_collision(named: bool) {
        let root = tempfile::tempdir().unwrap();
        let bytes = vec![37; ARTIFACT_CHUNK_BYTES * 2 + 17];
        let m = manifest(&bytes);
        let output = root.path().join("saved.bin");
        let mut copy = fixture_copy(&output, &m, named);
        let stage = retained_after_settlement(&copy);
        for chunk in bytes.chunks(ARTIFACT_CHUNK_BYTES) {
            copy.write(chunk).unwrap();
        }
        let receipt = copy.finish(&SaveControl::default()).unwrap();
        assert_eq!(receipt.sha256, m.sha256);
        assert_eq!(receipt.encoded_byte_count, bytes.len().to_string());
        assert_eq!(std::fs::read(&output).unwrap(), bytes);
        let mut entries = vec![output.clone()];
        if let Some(retained) = stage {
            assert_eq!(receipt.warnings, ["CLIENT_STAGING_CLEANUP_PENDING"]);
            assert!(crate::files::same_object(&retained, &output).unwrap());
            entries.push(retained);
        } else {
            assert!(receipt.warnings.is_empty());
        }
        assert_entries(root.path(), &entries);

        let collision = root.path().join("collision.bin");
        let mut copy = fixture_copy(&collision, &m, named);
        let stage = retained_after_settlement(&copy);
        for chunk in bytes.chunks(ARTIFACT_CHUNK_BYTES) {
            copy.write(chunk).unwrap();
        }
        std::fs::write(&collision, b"original").unwrap();
        assert_eq!(
            copy.finish(&SaveControl::default()).unwrap_err().code,
            "OUTPUT_COLLISION"
        );
        assert_eq!(std::fs::read(&collision).unwrap(), b"original");
        entries.push(collision);
        assert_failed_stage(stage, &bytes, &mut entries);
        assert_entries(root.path(), &entries);
    }

    #[test]
    fn truncated_changed_disk_and_cancelled_copies_never_publish() {
        let _fixture = PUBLICATION_FIXTURE.lock().unwrap();
        verify_failed_copies(false);
        #[cfg(target_os = "linux")]
        verify_failed_copies(true);
        super::program::tests::verify_program_copy();
    }

    fn verify_failed_copies(named: bool) {
        let root = tempfile::tempdir().unwrap();
        let m = manifest(b"abc");
        let mut entries = Vec::new();

        let truncated = root.path().join("truncated");
        let mut copy = fixture_copy(&truncated, &m, named);
        let stage = retained_after_settlement(&copy);
        copy.write(b"ab").unwrap();
        assert_eq!(
            copy.finish(&SaveControl::default()).unwrap_err().code,
            "ARTIFACT_CHANGED"
        );
        assert!(!truncated.exists());
        assert_failed_stage(stage, b"ab", &mut entries);

        let changed = root.path().join("changed");
        let mut copy = fixture_copy(&changed, &m, named);
        let stage = retained_after_settlement(&copy);
        copy.write(b"abc").unwrap();
        let file = copy.staging.writer().unwrap();
        file.seek(SeekFrom::Start(0)).unwrap();
        file.write_all(b"abd").unwrap();
        assert_eq!(
            copy.finish(&SaveControl::default()).unwrap_err().code,
            "ARTIFACT_CHANGED"
        );
        assert!(!changed.exists());
        assert_failed_stage(stage, b"abd", &mut entries);

        let cancelled = root.path().join("cancelled");
        let mut copy = fixture_copy(&cancelled, &m, named);
        let stage = retained_after_settlement(&copy);
        copy.write(b"abc").unwrap();
        let control = SaveControl::default();
        assert!(control.cancel());
        assert_eq!(copy.finish(&control).unwrap_err().code, "CANCELLED");
        assert!(!cancelled.exists());
        assert_failed_stage(stage, b"abc", &mut entries);
        assert_entries(root.path(), &entries);
    }
    #[cfg(target_os = "linux")]
    #[test]
    fn failed_cleanup_is_not_retried_against_a_redirected_empty_directory() {
        let _fixture = PUBLICATION_FIXTURE.lock().unwrap();
        let root = tempfile::tempdir().unwrap();
        let parent = root.path().join("selected");
        let moved = root.path().join("moved");
        let outside = root.path().join("outside");
        std::fs::create_dir(&parent).unwrap();
        std::fs::create_dir(&outside).unwrap();
        let unrelated = outside.join("preserve");
        std::fs::write(&unrelated, b"unrelated").unwrap();
        let mut copy = ClientCopy::create(&parent.join("saved"), &manifest(b"abc")).unwrap();
        copy.write(b"abc").unwrap();
        assert!(copy.staging.preserved_name().is_none());
        std::fs::rename(&parent, &moved).unwrap();
        std::os::unix::fs::symlink(&outside, &parent).unwrap();
        assert_eq!(
            copy.finish(&SaveControl::default()).unwrap_err().code,
            "TARGET_CHANGED"
        );
        assert_eq!(std::fs::read(&unrelated).unwrap(), b"unrelated");
        assert_eq!(std::fs::read_dir(&outside).unwrap().count(), 1);
        assert_eq!(std::fs::read_dir(&moved).unwrap().count(), 0);
    }
    #[test]
    fn cleanup_removes_only_the_owned_payload_and_preserves_unknown_entries() {
        let _fixture = PUBLICATION_FIXTURE.lock().unwrap();
        let root = tempfile::tempdir().unwrap();
        let output = root.path().join("saved");
        let copy = ClientCopy::create(&output, &manifest(b"abc")).unwrap();
        let name = copy.staging.preserved_name().map(Path::to_owned);
        let unknown = root.path().join("unrelated");
        std::fs::write(&unknown, b"preserve").unwrap();
        drop(copy);
        assert!(!output.exists());
        assert_eq!(std::fs::read(&unknown).unwrap(), b"preserve");
        #[cfg(windows)]
        assert!(!name.unwrap().exists());
        #[cfg(target_os = "linux")]
        {
            assert!(name.is_none());
            let expected = manifest(b"abc");
            let mut copy = ClientCopy::create(&output, &expected).unwrap();
            // Cover the named compatibility lifetime on the usual anonymous-capable runner.
            copy.staging = ClientStaging::named(&copy.parent).unwrap();
            let retained = copy.staging.preserved_name().unwrap().to_owned();
            copy.write(b"abc").unwrap();
            let receipt = copy.finish(&SaveControl::default()).unwrap();
            assert_eq!(receipt.sha256, expected.sha256);
            assert_eq!(receipt.warnings, ["CLIENT_STAGING_CLEANUP_PENDING"]);
            assert_eq!(std::fs::read(&output).unwrap(), b"abc");
            assert_eq!(std::fs::read(&unknown).unwrap(), b"preserve");
            assert!(crate::files::same_object(&retained, &output).unwrap());
        }
        #[cfg(not(any(target_os = "linux", windows)))]
        assert!(name.unwrap().exists());
    }
}
