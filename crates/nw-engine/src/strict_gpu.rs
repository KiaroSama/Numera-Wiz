//! Reviewed Windows NVIDIA execution through the native seekable process owner.
use super::{Engine, Observer, RemuxExecutor, admission, blocking, registered_object};
use nw_domain::{
    DomainError, Result,
    avc_export::{Encode, NativeNvencProfile, unavailable_gpu_route},
    records::{Asset, FileIdentity, Plan},
};
use nw_platform::{
    claims::{NvidiaReservationIdentity, PreparedNvidiaEncode, VerifiedNvidiaAdmission},
    files::PinnedMediaSource,
    process::{ComputeEnvironment, ExecutablePin, SeekableInvocationSpec},
};
use tokio_util::sync::CancellationToken;

pub(super) struct AuthorizedProcess {
    reservation: NvidiaReservationIdentity,
    prepared: Option<Box<PreparedNvidiaEncode>>,
}

pub(crate) struct NvidiaInvocation {
    pub(crate) invocation: SeekableInvocationSpec,
    pub(crate) reservation: NvidiaReservationIdentity,
    pub(crate) prepared: Option<Box<PreparedNvidiaEncode>>,
}

impl AuthorizedProcess {
    pub(super) fn invocation(
        self,
        component: &FileIdentity,
        args: &[String],
    ) -> Result<NvidiaInvocation> {
        let device = &self.reservation.device;
        Ok(NvidiaInvocation {
            invocation: SeekableInvocationSpec {
                program: component.path.clone().into(),
                args: args.to_owned(),
                executable_sha256: self.reservation.executable_sha256,
                profile_id: self.reservation.profile.invocation_id().into_owned(),
                compute: Some(ComputeEnvironment::nvidia(device.device.as_str())?),
            },
            reservation: self.reservation,
            prepared: self.prepared,
        })
    }
}

pub(crate) async fn pin_source(
    asset: &Asset,
    demuxer: &'static str,
    cancel: CancellationToken,
) -> Result<PinnedMediaSource> {
    let expected = asset.identity.clone();
    let object = registered_object(asset)?.clone();
    let bytes = nw_domain::media_execution::exact(&expected.bytes)?;
    blocking(move || {
        let pinned = PinnedMediaSource::capture_resolved(std::path::Path::new(&expected.path))?;
        let source = pinned.stamp();
        source.require_object(&object)?;
        if source.identity_with_limit(&cancel, bytes)? != expected {
            return Err(DomainError::new(
                "SOURCE_CHANGED",
                "Pinned NVIDIA source differs from the reviewed bytes",
            ));
        }
        // Admission rewinds the shared content cursor after hashing. The native
        // Job inherits a read-only duplicate of this exact pinned file.
        let input = admission::from_file(source.try_clone_file()?, &cancel)?;
        if input.demuxer != demuxer {
            return Err(DomainError::new(
                "SOURCE_CHANGED",
                "Pinned NVIDIA source differs from the reviewed format",
            ));
        }
        Ok(pinned)
    })
    .await
}

impl Engine {
    pub async fn require_cuda_transpose_component(&self, cancel: CancellationToken) -> Result<()> {
        crate::media::identities(self, cancel.clone()).await?;
        let filters = crate::media::listing(
            self,
            "-filters",
            crate::media::Listing::Filters,
            cancel.clone(),
        )
        .await?;
        crate::media::identities(self, cancel.clone()).await?;
        if !filters.contains("transpose_cuda") {
            return Err(DomainError::new(
                "GPU_ROUTE_UNAVAILABLE",
                "This FFmpeg component does not register the required CUDA transpose filter",
            )
            .field("settings.compute.profile"));
        }
        Ok(())
    }

    pub async fn require_hevc_nvenc_component(&self, cancel: CancellationToken) -> Result<()> {
        crate::media::identities(self, cancel.clone()).await?;
        let encoders = crate::media::listing(
            self,
            "-encoders",
            crate::media::Listing::Codecs,
            cancel.clone(),
        )
        .await?;
        crate::media::identities(self, cancel).await?;
        if !encoders.contains("hevc_nvenc") {
            return Err(DomainError::new(
                "GPU_ROUTE_UNAVAILABLE",
                "This FFmpeg component does not register the required HEVC NVIDIA encoder",
            )
            .field("settings.compute.profile"));
        }
        Ok(())
    }

    pub async fn require_av1_nvenc_components(&self, cancel: CancellationToken) -> Result<()> {
        crate::media::identities(self, cancel.clone()).await?;
        let encoders = crate::media::listing(
            self,
            "-encoders",
            crate::media::Listing::Codecs,
            cancel.clone(),
        )
        .await?;
        let decoders = crate::media::listing(
            self,
            "-decoders",
            crate::media::Listing::Codecs,
            cancel.clone(),
        )
        .await?;
        crate::media::identities(self, cancel).await?;
        if !encoders.contains("av1_nvenc") || !decoders.contains("libdav1d") {
            return Err(DomainError::new(
                "GPU_ROUTE_UNAVAILABLE",
                "This FFmpeg component lacks the reviewed AV1 NVIDIA encoder or libdav1d decoder",
            )
            .field("settings.compute.profile"));
        }
        Ok(())
    }

    /// Execute a retained GPU plan once the owner admits the selected device.
    /// The caller holds its durable device charge until actual settlement.
    pub async fn execute_nvidia_observed(
        &self,
        plan: &Plan,
        cancel: CancellationToken,
        job_id: &str,
        observer: Observer,
    ) -> Result<(Option<FileIdentity>, String, Option<Vec<String>>)> {
        self.validate_plan(plan)?;
        nw_domain::projects::validate_id(job_id)?;
        let (device, profile) = plan
            .required_nvidia_encode()
            .and_then(|(device, profile)| profile.native_profile().map(|profile| (device, profile)))
            .ok_or_else(unavailable_gpu_route)?;
        let binding = plan
            .nvidia_binding
            .as_ref()
            .ok_or_else(unavailable_gpu_route)?;
        binding.validate_for(device)?;
        if plan
            .execution_limits
            .clone()
            .unwrap_or_default()
            .operation
            .disabled()
        {
            return Err(DomainError::new(
                "VALIDATION_ERROR",
                "The required NVIDIA export needs a finite execution deadline",
            ));
        }
        let mut executable_sha256 = [0; 32];
        hex::decode_to_slice(&plan.ffmpeg.sha256, &mut executable_sha256).map_err(|_| {
            DomainError::new("COMPONENT_CHANGED", "Reviewed FFmpeg SHA-256 is invalid")
        })?;
        let mut profile = profile;
        let pins = if plan
            .avc_export
            .as_ref()
            .is_some_and(Encode::gpu_verified_quality)
        {
            profile = NativeNvencProfile::H264Cqp18VerifiedMirror;
            let source = pin_source(&plan.source, "matroska", cancel.clone()).await?;
            let (ffmpeg, ffprobe, token) =
                (plan.ffmpeg.clone(), plan.ffprobe.clone(), cancel.clone());
            let tools = blocking(move || {
                Ok((
                    ExecutablePin::capture_verified(&ffmpeg, &token)?,
                    ExecutablePin::capture_verified(&ffprobe, &token)?,
                ))
            })
            .await?;
            Some((source, tools))
        } else {
            None
        };
        let reservation = NvidiaReservationIdentity {
            root_id: nw_domain::plans::validate_requirements(plan)?
                .data_root
                .clone(),
            job_id: job_id.to_owned(),
            plan_sha256: plan.hash.clone(),
            executable_sha256,
            device: binding.clone(),
            profile,
        };
        let prepared = if profile == NativeNvencProfile::H264Cqp18VerifiedMirror {
            match PreparedNvidiaEncode::acquire(reservation.clone(), &cancel).await? {
                VerifiedNvidiaAdmission::Ready(prepared) => Some(prepared),
                VerifiedNvidiaAdmission::Contended => {
                    let mut busy = DomainError::new(
                        "GPU_DEVICE_BUSY",
                        "Another Numera Wiz owner is using the NVIDIA reservation before staging",
                    );
                    busy.retryable = true;
                    return Err(busy);
                }
            }
        } else {
            None
        };
        let outcome = self
            .execute_validated(
                plan,
                cancel,
                Some(job_id),
                observer,
                RemuxExecutor::Nvidia(AuthorizedProcess {
                    reservation,
                    prepared,
                }),
            )
            .await;
        drop(pins);
        outcome
    }
}
