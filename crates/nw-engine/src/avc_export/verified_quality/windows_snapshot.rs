//! Verify one application-owned Windows snapshot through read-only child input.
use super::{MEDIA_BYTES, failed};
use crate::{Engine, admission, blocking, intake::metadata_probe_arguments};
use nw_domain::{
    DomainError, Result,
    execution::DeadlinePolicy,
    projects::hash,
    records::{FileIdentity, MediaProbe, NativeObjectIdentity},
};
use nw_platform::{
    files::{DirectoryStamp, held_file_object, io_error},
    process::{
        AsyncChunkSink, MediaProcessSession, SeekableInvocationSpec, SessionFailure, SessionPolicy,
        Settlement, SinkFuture, StdoutMode,
    },
};
use std::{
    fs::File,
    io::{Read, Seek, Write},
    path::Path,
    sync::{Arc, Mutex},
};
use tokio_util::sync::CancellationToken;

const DEMUXER: &str = "matroska";

pub(super) struct Snapshot {
    file: File,
    object: NativeObjectIdentity,
    parents: Vec<Arc<DirectoryStamp>>,
    bytes: u64,
    sha256: String,
}

impl Snapshot {
    pub(super) fn capture(
        mut stage: File,
        workspace: &Path,
        token: &CancellationToken,
    ) -> Result<Self> {
        let ancestors = workspace
            .ancestors()
            .take_while(|path| path.file_name().is_some())
            .take(65)
            .collect::<Vec<_>>();
        if ancestors.is_empty() || ancestors.len() > 64 {
            return Err(failed(
                "Verified mirror staging exceeds permitted directory ancestry",
            ));
        }
        let parents = ancestors
            .into_iter()
            .rev()
            .map(|path| DirectoryStamp::capture_resolved(path).map(Arc::new))
            .collect::<Result<Vec<_>>>()?;
        let content = read_bounded(&mut stage, token)?;
        let bytes = content.len() as u64;
        if bytes == 0 {
            return Err(failed("Verified mirror staging is empty"));
        }

        // tempfile creates this exact object exclusively, without sharing and
        // with delete-on-close. Its name never enters an invocation.
        let mut file = tempfile::tempfile_in(workspace).map_err(io_error)?;
        let object = held_file_object(&file)?;
        file.write_all(&content).map_err(io_error)?;
        file.sync_all().map_err(io_error)?;
        let snapshot = Self {
            file,
            object,
            parents,
            bytes,
            sha256: hash(&content),
        };
        snapshot.check(token)?;
        Ok(snapshot)
    }

    pub(super) fn digest(&self) -> &str {
        &self.sha256
    }

    fn check(&self, token: &CancellationToken) -> Result<()> {
        for parent in &self.parents {
            parent.revalidate()?;
        }
        let mut file = self.file.try_clone().map_err(io_error)?;
        if held_file_object(&file)? != self.object {
            return Err(failed("Verified mirror snapshot object changed"));
        }
        let content = read_bounded(&mut file, token)?;
        if content.len() as u64 != self.bytes || hash(&content) != self.sha256 {
            return Err(failed("Verified mirror snapshot bytes changed"));
        }
        Ok(())
    }

    pub(super) async fn probe(
        self: &Arc<Self>,
        engine: &Engine,
        deadline: DeadlinePolicy,
        cancel: &CancellationToken,
    ) -> Result<MediaProbe> {
        let args = metadata_probe_arguments(DEMUXER);
        let output = self
            .run(
                engine,
                &engine.ffprobe,
                &args,
                4 * 1024 * 1024,
                deadline,
                cancel,
            )
            .await?;
        let value = serde_json::from_slice(&output)
            .map_err(|_| failed("Verified mirror metadata report is incomplete"))?;
        crate::parse_probe(value)
    }

    pub(super) async fn run(
        self: &Arc<Self>,
        engine: &Engine,
        tool: &FileIdentity,
        args: &[String],
        limit: usize,
        deadline: DeadlinePolicy,
        cancel: &CancellationToken,
    ) -> Result<Vec<u8>> {
        let policy = SessionPolicy::byte_fixture().with_stage_deadline(deadline)?;
        let mut executable_sha256 = [0; 32];
        hex::decode_to_slice(&tool.sha256, &mut executable_sha256)
            .map_err(|_| failed("Verified mirror tool SHA-256 is invalid"))?;
        let input = blocking({
            let snapshot = Arc::clone(self);
            let token = cancel.clone();
            move || {
                snapshot.check(&token)?;
                let file = snapshot.file.try_clone().map_err(io_error)?;
                let input = admission::from_file(file, &token)?;
                if input.demuxer != DEMUXER {
                    return Err(failed("Verified mirror snapshot is not Matroska"));
                }
                Ok(input.file)
            }
        })
        .await?;
        let spec = SeekableInvocationSpec {
            program: tool.path.clone().into(),
            args: args.to_owned(),
            executable_sha256,
            profile_id: "h264-mirror-readback-v1".into(),
            compute: None,
        };
        let ticket = engine.process_budget.acquire(cancel).await?;
        let captured = Arc::new(Mutex::new(Vec::new()));
        let stdout = StdoutMode::Binary {
            sink: Box::new(ReadbackOutput(Arc::clone(&captured))),
            byte_limit: limit as u64,
        };
        // The native Windows launcher duplicates this parent File with only
        // FILE_GENERIC_READ and inherits only that audited standard handle.
        let session = MediaProcessSession::spawn_seekable_readback(
            input,
            self.parents.clone(),
            spec,
            stdout,
            policy,
            Box::new(ticket),
            cancel.clone(),
        )
        .await
        .map_err(settlement_error)?;
        let result = session.finish().await.map_err(settlement_error)?;
        blocking({
            let snapshot = Arc::clone(self);
            let token = cancel.clone();
            move || snapshot.check(&token)
        })
        .await?;
        if result.output.diagnostic_bytes != 0 {
            return Err(failed(
                "Decoder reported diagnostics during verified mirror",
            ));
        }
        let mut captured = captured
            .try_lock()
            .map_err(|_| failed("Verified mirror readback capture did not settle"))?;
        Ok(std::mem::take(&mut *captured))
    }
}

struct ReadbackOutput(Arc<Mutex<Vec<u8>>>);

impl AsyncChunkSink for ReadbackOutput {
    fn write<'a>(&'a mut self, chunk: &'a [u8]) -> SinkFuture<'a> {
        let written = self
            .0
            .try_lock()
            .map(|mut bytes| bytes.extend_from_slice(chunk))
            .map_err(|_| failed("Could not collect verified mirror readback"));
        Box::pin(std::future::ready(written))
    }

    fn finish(&mut self) -> SinkFuture<'_> {
        Box::pin(std::future::ready(Ok(())))
    }
}

fn read_bounded(file: &mut File, token: &CancellationToken) -> Result<Vec<u8>> {
    if token.is_cancelled() {
        return Err(DomainError::new(
            "CANCELLED",
            "Mirror verification cancelled",
        ));
    }
    file.rewind().map_err(io_error)?;
    let mut content = Vec::new();
    file.take(MEDIA_BYTES + 1)
        .read_to_end(&mut content)
        .map_err(io_error)?;
    if content.len() as u64 > MEDIA_BYTES {
        return Err(failed("Verified mirror exceeded the staging byte limit"));
    }
    Ok(content)
}

fn settlement_error(failure: SessionFailure) -> DomainError {
    match failure.settlement {
        Settlement::Closed(_) => failure.cause,
        Settlement::Retained(_) => DomainError::new(
            "SESSION_SETTLEMENT_UNCERTAIN",
            "The native mirror readback has not settled",
        ),
    }
}
