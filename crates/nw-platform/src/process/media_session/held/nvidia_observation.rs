//! Observe the reviewed device inside the existing encode reservation.
use super::*;
#[cfg(feature = "wddm-preflight")]
use crate::process::gpu_device::{NvidiaFreeMemory, parse_free_memory};
use crate::{
    files::DirectoryStamp,
    process::gpu_device::{
        NvidiaDeviceObservation, device_arguments, parse_observation, system_nvidia_smi,
    },
};
use nw_domain::{avc_export::NvidiaBinding, execution::DeadlinePolicy};
use std::ffi::OsStr;

const OUTPUT_LIMIT: usize = 4096;
const MAX_EXECUTABLE_BYTES: u64 = 16 * 1024 * 1024;

struct QueryCharge;

impl SessionCharge for QueryCharge {
    // A reserved caller retains its own charge. Unreserved observation reports
    // uncertain native settlement to the service without an encode ticket.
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
        "COMPUTE_UNAVAILABLE",
        "The native System32 NVIDIA utility could not verify the selected device",
    )
}

fn uncertain() -> DomainError {
    error(
        "SESSION_SETTLEMENT_UNCERTAIN",
        "The selected NVIDIA device query lacks native process-tree settlement",
    )
}

fn query_error(failure: SessionFailure) -> DomainError {
    match failure.settlement {
        Settlement::Closed(_) => failure.cause,
        Settlement::Retained(_) => uncertain(),
    }
}

async fn checked_invocation(
    args: [String; 3],
    cancel: &CancellationToken,
) -> Result<SeekableInvocationSpec> {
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
            args: args.into(),
            executable_sha256,
            profile_id: "nvidia-system-device-query-v1".into(),
            compute: None,
        })
    });
    let outcome =
        tokio::time::timeout(SessionPolicy::byte_fixture().preparation_deadline(), work).await;
    token.cancel();
    if cancel.is_cancelled() {
        return Err(error("CANCELLED", "Device observation cancelled"));
    }
    match outcome {
        Ok(Ok(result)) => result,
        Ok(Err(_)) | Err(_) => Err(unavailable()),
    }
}

impl MediaProcessSession {
    pub(in crate::process) async fn query_nvidia_device(
        device: &str,
        cancel: CancellationToken,
    ) -> Result<NvidiaDeviceObservation> {
        Self::observe_device(device, cancel)
            .await
            .map(|(device, _)| device)
            .map_err(query_error)
    }

    #[cfg(feature = "wddm-preflight")]
    pub(in crate::process) async fn query_nvidia_free_memory(
        expected: &NvidiaBinding,
        cancel: CancellationToken,
    ) -> Result<NvidiaFreeMemory> {
        let mut args = device_arguments(expected.device.as_str());
        args[1] = "--query-gpu=uuid,driver_version,memory.total,memory.free".into();
        let (stdout, _) = Self::run_device_query(args, cancel)
            .await
            .map_err(query_error)?;
        parse_free_memory(expected, &stdout)
    }

    pub(super) async fn observe_reserved_device(
        expected: &NvidiaBinding,
        cancel: CancellationToken,
    ) -> SessionResult<()> {
        let (actual, closed) = Self::observe_device(expected.device.as_str(), cancel)
            .await
            .map_err(|mut failure| {
                if failure.cause.code == "COMPUTE_UNAVAILABLE" {
                    failure.cause = error("GPU_ROUTE_UNAVAILABLE", &failure.cause.message)
                        .field("settings.compute.device");
                }
                failure
            })?;
        if actual.driver != expected.driver || actual.memory_mib != expected.memory_mib {
            return Err(SessionFailure {
                cause: error(
                    "GPU_DEVICE_CHANGED",
                    "The NVIDIA device or driver changed. Review the export again.",
                ),
                settlement: Settlement::Closed(closed),
            });
        }
        Ok(())
    }

    async fn observe_device(
        device: &str,
        cancel: CancellationToken,
    ) -> SessionResult<(NvidiaDeviceObservation, ClosedSession)> {
        let (stdout, closed) = Self::run_device_query(device_arguments(device), cancel).await?;
        match parse_observation(device, &stdout) {
            Ok(observation) => Ok((observation, closed)),
            Err(cause) => Err(SessionFailure {
                cause,
                settlement: Settlement::Closed(closed),
            }),
        }
    }

    async fn run_device_query(
        args: [String; 3],
        cancel: CancellationToken,
    ) -> SessionResult<(Vec<u8>, ClosedSession)> {
        let invocation = checked_invocation(args, &cancel)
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
                cause: uncertain(),
                settlement: Settlement::Retained(closed.id()),
            });
        }
        Ok((result.output.stdout, closed))
    }

    #[cfg(test)]
    pub(in crate::process) fn query_settlement_cases() {
        let cancelled = error("CANCELLED", "Device observation cancelled");
        let retained = SessionFailure {
            cause: cancelled.clone(),
            settlement: Settlement::Retained(SessionId(1)),
        };
        assert_eq!(query_error(retained).code, "SESSION_SETTLEMENT_UNCERTAIN");
        assert_eq!(query_error(before_launch(cancelled)).code, "CANCELLED");
        assert_eq!(
            query_error(before_launch(unavailable())).code,
            "COMPUTE_UNAVAILABLE"
        );
    }
}
