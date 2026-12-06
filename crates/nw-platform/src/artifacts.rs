//! Bounded verified reads from a retained publication object, never a caller path.
use crate::files::{self, DirectoryStamp, SourceStamp};
use nw_domain::{DomainError, Result, artifacts::ARTIFACT_CHUNK_BYTES, records::FileIdentity};
use sha2::{Digest, Sha256};
use std::{
    fs::File,
    io::{Read, Seek, SeekFrom, Write},
    path::Path,
    time::{Duration, Instant},
};
use tokio_util::sync::CancellationToken;

const MAX_ARTIFACT_BYTES: u64 = 256 * 1024 * 1024 * 1024;
const TRANSFER_TIMEOUT: Duration = Duration::from_secs(120);
const VERIFICATION_BYTES_PER_SECOND: u64 = 16 * 1024 * 1024;
const TRANSFER_DEADLINE_MESSAGE: &str = "Artifact transfer exceeded its 120 second deadline";

fn verification_timeout(bytes: u64) -> Duration {
    TRANSFER_TIMEOUT + Duration::from_secs(bytes.div_ceil(VERIFICATION_BYTES_PER_SECOND))
}

fn changed() -> DomainError {
    DomainError::new(
        "ARTIFACT_CHANGED",
        "Published artifact physical identity or verified bytes changed",
    )
}
/// A held publication whose complete SHA-256 and length matched the recorded identity.
pub struct VerifiedArtifact {
    public: SourceStamp,
    proof: SourceStamp,
    file: File,
    bytes: u64,
    cancel: CancellationToken,
    deadline: Instant,
    deadline_message: &'static str,
}

impl VerifiedArtifact {
    pub fn verify(
        identity: &FileIdentity,
        proof_path: &Path,
        cancel: CancellationToken,
    ) -> Result<Self> {
        let mut source = Self::capture(identity, proof_path, cancel, None)?;
        source.verify_bytes(&identity.sha256, None)?;
        Ok(source)
    }

    /// Recover an installed artifact through the already held destination directory.
    pub fn verify_recovery(
        identity: &FileIdentity,
        proof_path: &Path,
        parent: &DirectoryStamp,
        cancel: CancellationToken,
    ) -> Result<Self> {
        let mut source = Self::capture(identity, proof_path, cancel, Some(parent))?;
        source.verify_bytes(&identity.sha256, None)?;
        Ok(source)
    }

    fn capture(
        identity: &FileIdentity,
        proof_path: &Path,
        cancel: CancellationToken,
        recovery_parent: Option<&DirectoryStamp>,
    ) -> Result<Self> {
        let bytes = nw_domain::artifacts::decimal(&identity.bytes).map_err(|_| changed())?;
        if bytes > MAX_ARTIFACT_BYTES {
            return Err(DomainError::new(
                "RESOURCE_LIMIT",
                "Artifact exceeds the 256 GiB admitted file bound",
            ));
        }
        let output = Path::new(&identity.path);
        let (public, deadline_message) = if let Some(parent) = recovery_parent {
            if output.parent() != Some(parent.path()) {
                return Err(changed());
            }
            let name = output.file_name().ok_or_else(changed)?;
            (
                parent.open_child_source(name).map_err(|_| changed())?,
                "Publication recovery exceeded its artifact verification deadline",
            )
        } else {
            (
                SourceStamp::capture_resolved(output).map_err(|_| changed())?,
                "Artifact manifest exceeded its verification deadline",
            )
        };
        let proof = SourceStamp::capture_resolved(proof_path).map_err(|_| changed())?;
        if !public.same_as(&proof) {
            return Err(changed());
        }
        let file = proof.held_file().try_clone().map_err(files::io_error)?;
        if file.metadata().map_err(files::io_error)?.len() != bytes {
            return Err(changed());
        }
        Ok(Self {
            public,
            proof,
            file,
            bytes,
            cancel,
            deadline: Instant::now() + verification_timeout(bytes),
            deadline_message,
        })
    }

    fn verify_bytes(&mut self, sha256: &str, mut index: Option<&mut File>) -> Result<()> {
        let mut buffer = vec![0; ARTIFACT_CHUNK_BYTES];
        let mut full = Sha256::new();
        let mut offset = 0u64;
        while offset < self.bytes {
            self.check()?;
            let n = ((self.bytes - offset).min(ARTIFACT_CHUNK_BYTES as u64)) as usize;
            self.file
                .read_exact(&mut buffer[..n])
                .map_err(|_| changed())?;
            full.update(&buffer[..n]);
            if let Some(file) = index.as_mut() {
                file.write_all(&Sha256::digest(&buffer[..n]))
                    .map_err(files::io_error)?;
            }
            offset += n as u64;
        }
        let mut extra = [0u8; 1];
        if self.file.read(&mut extra).map_err(files::io_error)? != 0
            || hex::encode(full.finalize()) != sha256
        {
            return Err(changed());
        }
        if let Some(file) = index {
            file.flush().map_err(files::io_error)?;
        }
        self.check()
    }

    pub fn bytes(&self) -> u64 {
        self.bytes
    }

    /// Check cancellation and the reader deadline while waiting for authority.
    pub fn check_budget(&self) -> Result<()> {
        if self.cancel.is_cancelled() {
            return Err(DomainError::new("CANCELLED", "Artifact transfer cancelled"));
        }
        if Instant::now() >= self.deadline {
            return Err(DomainError::new("RESOURCE_LIMIT", self.deadline_message));
        }
        Ok(())
    }
    pub fn check(&self) -> Result<()> {
        self.check_budget()?;
        self.public.revalidate().map_err(|_| changed())?;
        self.proof.revalidate().map_err(|_| changed())?;
        Ok(())
    }
}

/// Each delivered block must match the scan's private digest index.
/// The 256 GiB file limit bounds the index to 64 MiB of temporary disk.
pub struct ArtifactReader {
    source: VerifiedArtifact,
    index: tempfile::NamedTempFile,
}

impl ArtifactReader {
    pub fn open(
        identity: &FileIdentity,
        proof_path: &Path,
        cancel: CancellationToken,
    ) -> Result<Self> {
        let mut source = VerifiedArtifact::capture(identity, proof_path, cancel, None)?;
        source.deadline = Instant::now() + verification_timeout(source.bytes);
        source.deadline_message = "Artifact opening exceeded its verification deadline";
        let parent = proof_path.parent().ok_or_else(changed)?;
        let mut index = tempfile::NamedTempFile::new_in(parent).map_err(files::io_error)?;
        source.verify_bytes(&identity.sha256, Some(index.as_file_mut()))?;
        source.deadline = Instant::now() + TRANSFER_TIMEOUT;
        source.deadline_message = TRANSFER_DEADLINE_MESSAGE;
        Ok(Self { source, index })
    }

    pub fn bytes(&self) -> u64 {
        self.source.bytes()
    }

    pub fn check_budget(&self) -> Result<()> {
        self.source.check_budget()
    }

    pub fn check(&self) -> Result<()> {
        self.source.check()
    }

    pub fn read_range(&mut self, offset: u64, length: usize) -> Result<Vec<u8>> {
        if length == 0
            || length > ARTIFACT_CHUNK_BYTES
            || offset > self.source.bytes
            || offset.checked_add(length as u64).is_none()
        {
            return Err(DomainError::new(
                "INVALID_RANGE",
                "Requested artifact range is outside its bounded byte contract",
            ));
        }
        self.check()?;
        let end = self.source.bytes.min(offset + length as u64);
        let mut position = offset;
        let mut result = Vec::with_capacity((end - offset) as usize);
        let mut buffer = vec![0; ARTIFACT_CHUNK_BYTES];
        while position < end {
            self.check()?;
            let block = position / ARTIFACT_CHUNK_BYTES as u64;
            let start = block * ARTIFACT_CHUNK_BYTES as u64;
            let n = ((self.source.bytes - start).min(ARTIFACT_CHUNK_BYTES as u64)) as usize;
            let mut digest = [0u8; 32];
            self.index
                .as_file_mut()
                .seek(SeekFrom::Start(block * 32))
                .map_err(files::io_error)?;
            self.index
                .as_file_mut()
                .read_exact(&mut digest)
                .map_err(files::io_error)?;
            self.source
                .file
                .seek(SeekFrom::Start(start))
                .map_err(files::io_error)?;
            self.source
                .file
                .read_exact(&mut buffer[..n])
                .map_err(|_| changed())?;
            let actual: [u8; 32] = Sha256::digest(&buffer[..n]).into();
            if actual != digest {
                return Err(changed());
            }
            let from = (position - start) as usize;
            let to = ((end - start).min(n as u64)) as usize;
            result.extend_from_slice(&buffer[from..to]);
            position = start + to as u64;
        }
        self.check()?;
        Ok(result)
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    fn fixture() -> (tempfile::TempDir, FileIdentity, std::path::PathBuf, Vec<u8>) {
        let root = tempfile::tempdir().unwrap();
        let output = root.path().join("published.bin");
        let proof = root.path().join("proof.bin");
        let bytes = (0..ARTIFACT_CHUNK_BYTES * 3 + 19)
            .map(|n| (n % 251) as u8)
            .collect::<Vec<_>>();
        std::fs::write(&output, &bytes).unwrap();
        std::fs::hard_link(&output, &proof).unwrap();
        let identity = files::identity(&output, &CancellationToken::new()).unwrap();
        let proof = files::source_path(&proof).unwrap();
        (root, identity, proof, bytes)
    }
    #[test]
    fn exact_cross_block_final_and_rejected_ranges_use_bounded_buffers() {
        let (_root, identity, proof, expected) = fixture();
        let parent =
            DirectoryStamp::capture_resolved(Path::new(&identity.path).parent().unwrap()).unwrap();
        let cancel = CancellationToken::new();
        let recovery =
            VerifiedArtifact::verify_recovery(&identity, &proof, &parent, cancel.clone()).unwrap();
        assert_eq!(recovery.bytes(), expected.len() as u64);
        assert!(
            verification_timeout(100 * 1024 * 1024 * 1024) > Duration::from_secs(60 * 60),
            "An admitted large recovery gets its own bounded allowance"
        );
        assert!(verification_timeout(MAX_ARTIFACT_BYTES) < Duration::from_secs(5 * 60 * 60));
        recovery.check().unwrap();

        let manifest_started = Instant::now();
        let manifest = VerifiedArtifact::verify(&identity, &proof, cancel.clone()).unwrap();
        let manifest_timeout = verification_timeout(manifest.bytes());
        assert_eq!(manifest.bytes(), expected.len() as u64);
        assert_eq!(
            manifest.deadline_message,
            "Artifact manifest exceeded its verification deadline"
        );
        assert!(manifest.deadline >= manifest_started + manifest_timeout);
        assert!(manifest.deadline <= Instant::now() + manifest_timeout);
        manifest.check().unwrap();

        let wrong_identity = FileIdentity {
            sha256: "0".repeat(64),
            ..identity.clone()
        };
        let wrong = VerifiedArtifact::verify_recovery(&wrong_identity, &proof, &parent, cancel);
        assert_eq!(wrong.err().unwrap().code, "ARTIFACT_CHANGED");
        let opened_at = Instant::now();
        let mut reader = ArtifactReader::open(&identity, &proof, CancellationToken::new()).unwrap();
        assert_eq!(reader.source.deadline_message, TRANSFER_DEADLINE_MESSAGE);
        assert!(reader.source.deadline >= opened_at + TRANSFER_TIMEOUT);
        assert!(reader.source.deadline <= Instant::now() + TRANSFER_TIMEOUT);
        for (offset, length) in [
            (0, 1),
            (ARTIFACT_CHUNK_BYTES - 7, 31),
            (expected.len() - 7, 30),
            (expected.len(), 1),
        ] {
            assert_eq!(
                reader.read_range(offset as u64, length).unwrap(),
                expected[offset..expected.len().min(offset + length)]
            );
        }
        assert_eq!(
            reader
                .read_range(expected.len() as u64 + 1, 1)
                .unwrap_err()
                .code,
            "INVALID_RANGE"
        );
        assert_eq!(
            reader
                .read_range(0, ARTIFACT_CHUNK_BYTES + 1)
                .unwrap_err()
                .code,
            "INVALID_RANGE"
        );
    }
    #[test]
    fn substituted_identical_content_and_in_place_mutation_do_not_return_bytes() {
        let (root, identity, proof, expected) = fixture();
        let mut reader = ArtifactReader::open(&identity, &proof, CancellationToken::new()).unwrap();
        std::fs::rename(&identity.path, root.path().join("original.bin")).unwrap();
        std::fs::write(&identity.path, &expected).unwrap();
        assert_eq!(
            reader.read_range(0, 1).unwrap_err().code,
            "ARTIFACT_CHANGED"
        );
        assert!(ArtifactReader::open(&identity, &proof, CancellationToken::new()).is_err());
        let (_root, identity, proof, mut expected) = fixture();
        let mut reader = ArtifactReader::open(&identity, &proof, CancellationToken::new()).unwrap();
        expected[0] ^= 0xff;
        std::fs::write(&identity.path, expected).unwrap();
        assert_eq!(
            reader.read_range(0, 1).unwrap_err().code,
            "ARTIFACT_CHANGED"
        );
    }
    #[test]
    fn wrong_digest_and_cancellation_fail_without_byte_delivery() {
        let (_root, mut identity, proof, _) = fixture();
        identity.sha256 = "0".repeat(64);
        assert!(ArtifactReader::open(&identity, &proof, CancellationToken::new()).is_err());
        let token = CancellationToken::new();
        token.cancel();
        assert_eq!(
            ArtifactReader::open(&identity, &proof, token)
                .err()
                .unwrap()
                .code,
            "CANCELLED"
        );
    }
}
