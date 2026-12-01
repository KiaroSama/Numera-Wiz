//! Observe the reviewed device inside the existing encode reservation.
use super::*;
use crate::{
    files::DirectoryStamp,
    process::gpu_device::{device_arguments, parse_observation, system_nvidia_smi},
};
use nw_domain::{avc_export::NvidiaBinding, execution::DeadlinePolicy};
use std::ffi::OsStr;

const OUTPUT_LIMIT: usize = 4096;
const MAX_EXECUTABLE_BYTES: u64 = 16 * 1024 * 1024;

struct QueryCharge;

impl SessionCharge for QueryCharge {
    // The enclosing encode attempt retains the real scheduler ticket until
    // this query settles, then transfers it only to the actual encode.
    fn mark_uncertain(&mut self) {}
    fn release(self: Box<Self>, _: &ClosedSession) {}
}

pub(super) fn before_launch(cause: DomainError) -> SessionFailure {
    SessionFailure {
        cause,
        settlement: Settlement::Closed(ClosedSession::empty(SessionId(0))),
    }
}

fn unavailable() -> DomainError {
    error(
        "GPU_ROUTE_UNAVAILABLE",
        "The native System32 NVIDIA utility could not verify the selected device",
    )
    .field("settings.compute.device")
}

async fn checked_invocation(
    device: &str,
    cancel: &CancellationToken,
) -> Result<SeekableInvocationSpec> {
    let args = device_arguments(device).into();
    let token = cancel.child_token();
    let worker_token = token.clone();
    let work = tokio::task::spawn_blocking(move || {
        let os_program = system_nvidia_smi().map_err(|_| unavailable())?;
        let system = os_program.parent().ok_or_else(unavailable)?;
        let system = std::fs::canonicalize(system).map_err(|_| unavailable())?;
        let directory = DirectoryStamp::capture_resolved(&system).map_err(|_| unavailable())?;
        let child = OsStr::new("nvidia-smi.exe");
        let executable = directory
            .open_child_source(child)
            .map_err(|_| unavailable())?;
        let identity = executable
            .identity_with_limit(&worker_token, MAX_EXECUTABLE_BYTES)
            .map_err(|cause| {
                if cause.code == "CANCELLED" {
                    cause
                } else {
                    unavailable()
                }
            })?;
        directory.revalidate().map_err(|_| unavailable())?;
        let mut executable_sha256 = [0; 32];
        hex::decode_to_slice(identity.sha256, &mut executable_sha256).map_err(|_| unavailable())?;
        Ok(SeekableInvocationSpec {
            program: directory.path().join(child),
            args,
            executable_sha256,
            profile_id: "nvidia-system-device-query-v1".into(),
            compute: None,
        })
    });
    let outcome =
        tokio::time::timeout(SessionPolicy::byte_fixture().preparation_deadline(), work).await;
    token.cancel();
    match outcome {
        Ok(Ok(result)) => result,
        Ok(Err(_)) | Err(_) => Err(unavailable()),
    }
}

impl MediaProcessSession {
    pub(super) async fn observe_reserved_device(
        expected: &NvidiaBinding,
        cancel: CancellationToken,
    ) -> SessionResult<()> {
        let invocation = checked_invocation(expected.device.as_str(), &cancel)
            .await
            .map_err(before_launch)?;
        let policy = SessionPolicy::byte_fixture()
            .with_stage_deadline(DeadlinePolicy::Finite { seconds: 8 })
            .map_err(before_launch)?;
        let session = Self::spawn_native(
            None,
            invocation,
            StdoutMode::Capture {
                limit: OUTPUT_LIMIT,
            },
            policy,
            Box::new(QueryCharge),
            cancel,
            false,
        )
        .await?;
        let result = session.finish().await.map_err(|mut failure| {
            if failure.cause.code == "PROCESS_FAILED" {
                failure.cause = unavailable();
            }
            failure
        })?;
        let closed = result.closed;
        if !(closed.child_spawned()
            && closed.child_reaped()
            && closed.outputs_joined()
            && closed.namespace_cleaned()
            && closed.coordinator_joined())
        {
            return Err(SessionFailure {
                cause: error(
                    "SESSION_SETTLEMENT_UNCERTAIN",
                    "The selected NVIDIA device query lacks native process-tree settlement",
                ),
                settlement: Settlement::Retained(closed.id()),
            });
        }
        let observation = parse_observation(expected.device.as_str(), &result.output.stdout)
            .map_err(|_| unavailable())
            .and_then(|actual| {
                if actual.driver != expected.driver || actual.memory_mib != expected.memory_mib {
                    return Err(error(
                        "GPU_DEVICE_CHANGED",
                        "The NVIDIA device or driver changed. Review the export again.",
                    ));
                }
                Ok(())
            });
        observation.map_err(|cause| SessionFailure {
            cause,
            settlement: Settlement::Closed(closed),
        })
    }
}
