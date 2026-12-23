//! Required NVDEC for a bounded original source frame.
use super::{identities, motion_scale, presentation_filters};
use crate::{Engine, admission, blocking, progress, strict_gpu};
use nw_domain::{
    DomainError, Result,
    avc_export::NvidiaBinding,
    execution::DeadlinePolicy,
    preview::{self, nvdec},
    projects::hash,
    records::Asset,
};
use nw_platform::{
    claims::{NvidiaDecodeReservationIdentity, NvidiaReservationRequest},
    files::SourceStamp,
    process::{ComputeEnvironment, SeekableInvocationSpec, SessionPolicy, StdoutMode},
};
use std::path::Path;
use tokio_util::sync::CancellationToken;

const DEMUXER: &str = "matroska";
const DECODE_SECONDS: u32 = 7;

fn arguments(index: u32, profile: nvdec::Profile) -> Vec<String> {
    let pixel_limit = nvdec::MAX_PIXELS.to_string();
    let mut args = [
        "-hide_banner",
        "-nostdin",
        "-v",
        "error",
        "-xerror",
        "-max_alloc",
        "67108864",
        "-max_pixels",
        &pixel_limit,
        "-noautorotate",
        "-filter_threads",
        "1",
        "-init_hw_device",
        "cuda=qualified:0",
        "-hwaccel",
        "cuda",
        "-hwaccel_device",
        "qualified",
        "-hwaccel_output_format",
        "cuda",
        "-threads",
        "2",
        "-c:v",
        profile.decoder(),
    ]
    .map(str::to_owned)
    .to_vec();
    args.extend(admission::options(DEMUXER));
    let surface = profile.decoded_surface();
    let presentation = presentation_filters(&motion_scale(), "");
    args.extend([
        "-i".into(),
        "fd:".into(),
        "-map".into(),
        format!("0:{index}"),
        "-vf".into(),
        format!(
            "hwdownload,format={},format={},trim=start_frame=0:end_frame=1,{presentation}",
            surface.download_pixel_format(),
            surface.planar_pixel_format(),
        ),
    ]);
    args.extend(
        [
            "-an",
            "-frames:v",
            "1",
            "-fps_mode",
            "passthrough",
            "-c:v",
            "rawvideo",
            "-threads",
            "1",
            "-pix_fmt",
            "rgba",
            "-f",
            "rawvideo",
            "pipe:1",
        ]
        .map(str::to_owned),
    );
    args
}

impl Engine {
    pub async fn preview_required_nvdec(
        &self,
        asset: &Asset,
        input: &preview::FrameInput,
        binding: NvidiaBinding,
        root_id: &str,
        observation_id: &str,
        cancel: CancellationToken,
    ) -> Result<(Vec<u8>, nvdec::Receipt)> {
        let compute = input.compute.as_ref().ok_or_else(nvdec::unavailable)?;
        let profile = compute.profile();
        let bytes = profile.source_bytes(asset, input.stream_index)?;
        binding.validate_for(compute.device())?;
        identities(self, cancel.clone()).await?;
        let source = strict_gpu::pin_source(asset, DEMUXER, cancel.clone()).await?;
        let stamp = source.stamp();
        let held = SourceStamp::capture_open_resolved(
            Path::new(&asset.identity.path),
            stamp.try_clone_file()?,
        )?;
        let args = arguments(input.stream_index, profile);
        let graph_sha256 = profile.graph_sha256(&args)?;
        let mut executable_sha256 = [0; 32];
        hex::decode_to_slice(&self.ffmpeg.sha256, &mut executable_sha256).map_err(|_| {
            DomainError::new("COMPONENT_CHANGED", "Reviewed FFmpeg SHA-256 is invalid")
        })?;
        let snapshot = serde_json::to_vec(&binding).map_err(|_| {
            DomainError::new(
                "INVALID_PLAN",
                "Could not identify the reviewed NVIDIA device",
            )
        })?;
        let device = binding.device.clone();
        let invocation = SeekableInvocationSpec {
            program: self.ffmpeg.path.clone().into(),
            args,
            executable_sha256,
            profile_id: profile.id().into(),
            compute: Some(ComputeEnvironment::nvidia(device.as_str())?),
        };
        let request = NvidiaReservationRequest::DecodePreview(NvidiaDecodeReservationIdentity {
            root_id: root_id.into(),
            observation_id: observation_id.into(),
            graph_sha256: graph_sha256.clone(),
            executable_sha256,
            device: binding,
            profile,
        });
        let policy = SessionPolicy::byte_fixture().with_stage_deadline(DeadlinePolicy::Finite {
            seconds: DECODE_SECONDS,
        })?;
        let ticket = self.process_budget.acquire(&cancel).await?;
        let result = progress::run_reserved_nvidia(
            Some(source),
            invocation,
            StdoutMode::Capture {
                limit: preview::RGBA_BYTES,
            },
            policy,
            request,
            ticket,
            cancel.clone(),
        )
        .await?;
        let pixels = result.output?.stdout;
        let closure = result
            .decode_closure
            .filter(|proof| proof.matches(observation_id, &graph_sha256))
            .ok_or_else(|| {
                DomainError::new(
                    "SESSION_SETTLEMENT_UNCERTAIN",
                    "Required NVIDIA decode has no same-session closure evidence",
                )
            })?;
        if pixels.len() != preview::RGBA_BYTES {
            return Err(DomainError::new(
                "FRAME_UNAVAILABLE",
                "Required NVIDIA decode returned no complete presentation frame",
            ));
        }
        identities(self, cancel.clone()).await?;
        let expected = asset.identity.clone();
        blocking(move || {
            if held.identity_with_limit(&cancel, bytes)? != expected {
                return Err(DomainError::new(
                    "SOURCE_CHANGED",
                    "Registered original changed during required NVIDIA decode",
                ));
            }
            held.revalidate()
        })
        .await?;
        let receipt = nvdec::Receipt {
            profile,
            device,
            device_snapshot_sha256: hash(&snapshot),
            component_sha256: self.ffmpeg.sha256.clone(),
            decoded_surface: profile.decoded_surface(),
            rgba_sha256: hash(&pixels),
            closure,
        };
        Ok((pixels, receipt))
    }
}
