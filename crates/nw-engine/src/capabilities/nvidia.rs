//! Run the existing fixed Windows NVENC capability fixture under the native Job.
use super::{Engine, VideoProbe};
use nw_domain::{DomainError, Result};
use nw_platform::{
    claims::{NvidiaCapabilityEncoder, NvidiaReservationRequest},
    process::{AsyncChunkSink, SeekableInvocationSpec, SessionPolicy, SinkFuture, StdoutMode},
};
use std::sync::{Arc, Mutex};
use tokio_util::sync::CancellationToken;

impl VideoProbe {
    pub(super) fn nvidia_encoder(self) -> Option<NvidiaCapabilityEncoder> {
        match self {
            Self::Ffv1 => None,
            Self::H264Nvenc => Some(NvidiaCapabilityEncoder::H264),
            Self::HevcNvenc => Some(NvidiaCapabilityEncoder::Hevc),
        }
    }
}

struct ProbeOutput(Arc<Mutex<Vec<u8>>>);

impl AsyncChunkSink for ProbeOutput {
    fn write<'a>(&'a mut self, chunk: &'a [u8]) -> SinkFuture<'a> {
        let write = self
            .0
            .try_lock()
            .map(|mut bytes| bytes.extend_from_slice(chunk))
            .map_err(|_| capture_error());
        Box::pin(std::future::ready(write))
    }

    fn finish(&mut self) -> SinkFuture<'_> {
        Box::pin(std::future::ready(Ok(())))
    }
}

fn capture_error() -> DomainError {
    DomainError::new(
        "GPU_PROBE_CAPTURE_FAILED",
        "Could not read the complete encoded NVENC capability fixture",
    )
}

impl Engine {
    pub(super) async fn encode_native_nvenc_probe(
        &self,
        encoder: NvidiaCapabilityEncoder,
        args: Vec<String>,
        limit: usize,
        cancel: CancellationToken,
    ) -> Result<Vec<u8>> {
        let mut executable_sha256 = [0; 32];
        hex::decode_to_slice(&self.ffmpeg.sha256, &mut executable_sha256).map_err(|_| {
            DomainError::new("COMPONENT_CHANGED", "Reviewed FFmpeg SHA-256 is invalid")
        })?;
        let output = Arc::new(Mutex::new(Vec::new()));
        let stdout = StdoutMode::Binary {
            sink: Box::new(ProbeOutput(output.clone())),
            byte_limit: limit as u64,
        };
        let invocation = SeekableInvocationSpec {
            program: self.ffmpeg.path.clone().into(),
            args,
            executable_sha256,
            profile_id: encoder.profile().into(),
            compute: None,
        };
        let ticket = self.process_budget.acquire(&cancel).await?;
        crate::progress::run_reserved_nvidia(
            None,
            invocation,
            stdout,
            SessionPolicy::byte_fixture(),
            NvidiaReservationRequest::CapabilityProbe {
                executable_sha256,
                encoder,
            },
            ticket,
            cancel,
        )
        .await?
        .output?;
        Arc::try_unwrap(output)
            .map_err(|_| capture_error())?
            .into_inner()
            .map_err(|_| capture_error())
    }
}
