//! Reviewed Windows NVIDIA execution through the native seekable process owner.
use super::{Engine, Observer, RemuxExecutor};
use nw_domain::{
    DomainError, Result,
    avc_export::{Encode, NvidiaBinding, unavailable_gpu_route},
    records::{FileIdentity, Plan},
};
use nw_platform::process::{ComputeEnvironment, SeekableInvocationSpec, observe_nvidia_device};
use tokio_util::sync::CancellationToken;

pub(super) struct AuthorizedProcess {
    device: NvidiaBinding,
    executable_sha256: [u8; 32],
}

impl AuthorizedProcess {
    pub(super) async fn invocation(
        self,
        component: &FileIdentity,
        args: &[String],
        cancel: CancellationToken,
    ) -> Result<SeekableInvocationSpec> {
        let actual = observe_nvidia_device(self.device.device.as_str(), cancel).await?;
        if actual.uuid != self.device.device.as_str()
            || actual.driver != self.device.driver
            || actual.memory_mib != self.device.memory_mib
        {
            return Err(DomainError::new(
                "GPU_DEVICE_CHANGED",
                "The NVIDIA device or driver changed. Review the export again.",
            ));
        }
        Ok(SeekableInvocationSpec {
            program: component.path.clone().into(),
            args: args.to_owned(),
            executable_sha256: self.executable_sha256,
            profile_id: "h264-nvenc-cqp18-v1".into(),
            compute: Some(ComputeEnvironment::nvidia(self.device.device.as_str())?),
        })
    }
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
                device: binding.clone(),
                executable_sha256,
            }),
        )
        .await
    }
}
