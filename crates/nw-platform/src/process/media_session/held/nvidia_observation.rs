//! Observe the reviewed device inside the existing encode reservation.
#[cfg(test)]
mod settlement_fixture;
use super::*;
#[cfg(feature = "wddm-preflight")]
use crate::process::gpu_device::{NvidiaFreeMemory, parse_free_memory};
use crate::{
    files::DirectoryStamp,
    process::gpu_device::{
        NvidiaDeviceObservation, device_arguments, parse_ada_observation, parse_observation,
        system_nvidia_smi,
    },
};
use nw_domain::{avc_export::NvidiaBinding, execution::DeadlinePolicy};
use std::{
    ffi::OsStr,
    panic::{AssertUnwindSafe, catch_unwind},
};

const OUTPUT_LIMIT: usize = 4096;
const MAX_EXECUTABLE_BYTES: u64 = 16 * 1024 * 1024;

struct QueryCharge;

impl SessionCharge for QueryCharge {
    // The native slot owns the observation. A reserved phase additionally
    // keeps its application charge with the same admitted client.
    fn mark_uncertain(&mut self) {}
    fn release(self: Box<Self>, _: &ClosedSession) {}
}

type ReservationCharge = (crate::claims::NvidiaReservation, Box<dyn SessionCharge>);

struct Unsubmitted(Option<ReservationCharge>);

impl Unsubmitted {
    fn into_parts(mut self) -> Result<ReservationCharge> {
        self.0.take().ok_or_else(|| {
            error(
                "SESSION_STATE_FAILED",
                "The unsubmitted NVIDIA reservation is missing",
            )
        })
    }
}

impl Drop for Unsubmitted {
    fn drop(&mut self) {
        let Some((reservation, mut charge)) = self.0.take() else {
            return;
        };
        if catch_unwind(AssertUnwindSafe(|| charge.mark_uncertain())).is_err() {
            tracing::error!("The unsubmitted NVIDIA charge could not be marked");
        }
        let owner = reservation.cleanup_owner();
        owner.defer(move || {
            if catch_unwind(AssertUnwindSafe(|| {
                charge.release(&ClosedSession::empty(SessionId(0)));
            }))
            .is_err()
            {
                tracing::error!("The unsubmitted NVIDIA charge could not be released");
            }
            if let Err(cause) = reservation.discard_unsubmitted() {
                tracing::error!(
                    code = %cause.code,
                    "Could not remove the unsubmitted NVIDIA marker"
                );
            }
        });
    }
}

async fn prepare_reserved_custody<T>(
    parts: ReservationCharge,
    prepare: impl std::future::Future<Output = T>,
) -> Result<(ReservationCharge, T)> {
    let custody = Unsubmitted(Some(parts));
    let prepared = prepare.await;
    Ok((custody.into_parts()?, prepared))
}

async fn prepare_query(
    args: [String; 3],
    cancel: &CancellationToken,
) -> SessionResult<(Preparation, SessionPolicy)> {
    let invocation = checked_invocation(args, cancel)
        .await
        .map_err(before_launch)?;
    let policy = SessionPolicy::byte_fixture()
        .with_stage_deadline(DeadlinePolicy::Finite { seconds: 8 })
        .map_err(before_launch)?;
    let preparation = native_preparation(
        None,
        invocation,
        StdoutMode::Capture {
            limit: OUTPUT_LIMIT,
        },
        false,
    );
    Ok((preparation, policy))
}

fn observation_output(
    outcome: SessionResult<SessionOutput>,
) -> SessionResult<(Vec<u8>, ClosedSession)> {
    let result = outcome.map_err(|mut failure| {
        if failure.cause.code == "PROCESS_FAILED" {
            failure.cause = unavailable();
        }
        failure
    })?;
    let closed = result.closed;
    if !closed.native_child_settled() {
        // The slot is already joined. These facts cannot be repaired by
        // looking for a live retained session with the same numeric ID.
        return Err(SessionFailure {
            cause: uncertain(),
            settlement: Settlement::Closed(closed),
        });
    }
    Ok((result.output.stdout, closed))
}

fn reviewed_failure(mut failure: SessionFailure) -> SessionFailure {
    if failure.cause.code == "COMPUTE_UNAVAILABLE" {
        failure.cause =
            error("GPU_ROUTE_UNAVAILABLE", &failure.cause.message).field("settings.compute.device");
    }
    failure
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
    let _cancel_worker = token.drop_guard();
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
        require_ada: bool,
        cancel: CancellationToken,
    ) -> Result<NvidiaDeviceObservation> {
        Self::observe_device(device, require_ada, cancel)
            .await
            .map(|(device, _)| device)
            .map_err(query_error)
    }

    #[cfg(feature = "wddm-preflight")]
    pub(in crate::process) async fn query_nvidia_free_memory(
        expected: &NvidiaBinding,
        cancel: CancellationToken,
    ) -> Result<NvidiaFreeMemory> {
        let mut args = device_arguments(expected.device.as_str(), false);
        args[1] = "--query-gpu=uuid,driver_version,memory.total,memory.free".into();
        let (stdout, _) = Self::run_device_query(args, cancel)
            .await
            .map_err(query_error)?;
        parse_free_memory(expected, &stdout)
    }

    pub(super) async fn observe_reserved_device(
        expected: &NvidiaBinding,
        reservation: crate::claims::NvidiaReservation,
        charge: Box<dyn SessionCharge>,
        cancel: CancellationToken,
    ) -> Result<ReservationCharge> {
        let require_ada = reservation.requires_ada_device();
        let args = device_arguments(expected.device.as_str(), require_ada);
        let ((reservation, charge), prepared) =
            prepare_reserved_custody((reservation, charge), prepare_query(args, &cancel)).await?;
        let (preparation, policy) = match prepared {
            Ok(prepared) => prepared,
            Err(failure) => {
                return abandon_before_run(
                    reservation,
                    charge,
                    SessionPolicy::byte_fixture(),
                    reviewed_failure(failure),
                )
                .await;
            }
        };
        Self::run_reserved_observation(preparation, policy, reservation, charge, cancel, |stdout| {
            let actual = if require_ada {
                parse_ada_observation(expected.device.as_str(), stdout)?
            } else {
                parse_observation(expected.device.as_str(), stdout)?
            };
            if actual.driver != expected.driver || actual.memory_mib != expected.memory_mib {
                return Err(error(
                    "GPU_DEVICE_CHANGED",
                    "The NVIDIA device or driver changed. Review the export again.",
                ));
            }
            Ok(())
        })
        .await
    }

    async fn run_reserved_observation(
        preparation: Preparation,
        policy: SessionPolicy,
        reservation: crate::claims::NvidiaReservation,
        charge: Box<dyn SessionCharge>,
        cancel: CancellationToken,
        verify: impl FnOnce(&[u8]) -> Result<()>,
    ) -> Result<ReservationCharge> {
        let settled = nvidia_settlement::settle(
            admit_native(preparation, policy, Box::new(QueryCharge), cancel),
            nvidia_settlement::Custody {
                reservation,
                query_charge: Some(charge),
            },
            #[cfg(test)]
            None,
        )
        .await?;
        let nvidia_settlement::Custody {
            reservation,
            query_charge,
        } = settled.custody;
        let charge = query_charge.expect("reserved query retains its application charge");
        let verified = observation_output(settled.outcome).and_then(|(stdout, closed)| {
            verify(&stdout).map_err(|cause| SessionFailure {
                cause,
                settlement: Settlement::Closed(closed),
            })
        });
        match verified {
            Ok(()) => Ok((reservation, charge)),
            Err(failure) => {
                abandon_before_run(reservation, charge, policy, reviewed_failure(failure)).await
            }
        }
    }

    async fn observe_device(
        device: &str,
        require_ada: bool,
        cancel: CancellationToken,
    ) -> SessionResult<(NvidiaDeviceObservation, ClosedSession)> {
        let (stdout, closed) =
            Self::run_device_query(device_arguments(device, require_ada), cancel).await?;
        let observed = if require_ada {
            parse_ada_observation(device, &stdout)
        } else {
            parse_observation(device, &stdout)
        };
        match observed {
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
        let (preparation, policy) = prepare_query(args, &cancel).await?;
        let session =
            Self::spawn_prepared(preparation, policy, Box::new(QueryCharge), cancel).await?;
        observation_output(session.finish().await)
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
