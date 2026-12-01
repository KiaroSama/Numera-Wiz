//! Reviewed Windows NVIDIA execution through the native seekable process owner.
use super::{Engine, Observer, RemuxExecutor, admission, blocking, registered_object};
use nw_domain::{
    DomainError, Result,
    avc_export::{Encode, unavailable_gpu_route},
    records::{FileIdentity, Plan},
};
use nw_platform::{
    claims::NvidiaReservationIdentity,
    files::PinnedMediaSource,
    process::{ComputeEnvironment, SeekableInvocationSpec, observe_nvidia_device},
};
use tokio_util::sync::CancellationToken;

pub(super) struct AuthorizedProcess {
    reservation: NvidiaReservationIdentity,
}

pub(crate) struct NvidiaInvocation {
    pub(crate) invocation: SeekableInvocationSpec,
    pub(crate) reservation: NvidiaReservationIdentity,
}

impl AuthorizedProcess {
    pub(super) async fn invocation(
        self,
        component: &FileIdentity,
        args: &[String],
        cancel: CancellationToken,
    ) -> Result<NvidiaInvocation> {
        let device = &self.reservation.device;
        let actual = observe_nvidia_device(device.device.as_str(), cancel)
            .await
            .map_err(|error| {
                if error.code == "COMPUTE_UNAVAILABLE" {
                    DomainError::new("GPU_ROUTE_UNAVAILABLE", error.message)
                        .field("settings.compute.device")
                } else {
                    error
                }
            })?;
        if actual.uuid != device.device.as_str()
            || actual.driver != device.driver
            || actual.memory_mib != device.memory_mib
        {
            return Err(DomainError::new(
                "GPU_DEVICE_CHANGED",
                "The NVIDIA device or driver changed. Review the export again.",
            ));
        }
        Ok(NvidiaInvocation {
            invocation: SeekableInvocationSpec {
                program: component.path.clone().into(),
                args: args.to_owned(),
                executable_sha256: self.reservation.executable_sha256,
                profile_id: NvidiaReservationIdentity::PROFILE_ID.into(),
                compute: Some(ComputeEnvironment::nvidia(device.device.as_str())?),
            },
            reservation: self.reservation,
        })
    }
}

pub(super) async fn pin_source(
    plan: &Plan,
    demuxer: &'static str,
    cancel: CancellationToken,
) -> Result<PinnedMediaSource> {
    let expected = plan.source.identity.clone();
    let object = registered_object(&plan.source)?.clone();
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
        let device = plan
            .avc_export
            .as_ref()
            .and_then(Encode::required_gpu)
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
        self.execute_validated(
            plan,
            cancel,
            job_id,
            observer,
            RemuxExecutor::Nvidia(AuthorizedProcess {
                reservation: NvidiaReservationIdentity {
                    root_id: nw_domain::plans::validate_requirements(plan)?
                        .data_root
                        .clone(),
                    job_id: job_id.to_owned(),
                    plan_sha256: plan.hash.clone(),
                    executable_sha256,
                    device: binding.clone(),
                },
            }),
        )
        .await
    }
}
