//! Progress for a required GPU run backed by the native seekable session.
use super::{Parser, invalid, observe_process};
use crate::{Observer, budget::Ticket, strict_gpu::NvidiaInvocation};
use nw_domain::{DomainError, Result, execution::DeadlinePolicy};
use nw_platform::process::{
    AsyncChunkSink, ClosedSession, MediaProcessSession, ReservedNvidiaRun, RunOutput,
    SeekableInvocationSpec, SessionCharge, SessionPolicy, SinkFuture, StdoutMode,
};
use nw_platform::{
    claims::{NvidiaReservation, NvidiaReservationRequest},
    files::PinnedMediaSource,
};
use std::{
    sync::{Arc, Mutex, TryLockError},
    time::Duration,
};
use tokio_util::sync::CancellationToken;

struct Sink(Arc<Mutex<Parser>>);

impl AsyncChunkSink for Sink {
    fn write<'a>(&'a mut self, bytes: &'a [u8]) -> SinkFuture<'a> {
        Box::pin(async move {
            loop {
                let result = match self.0.try_lock() {
                    Ok(mut parser) => Some(parser.feed(bytes)),
                    Err(TryLockError::Poisoned(_)) => {
                        Some(Err(invalid("Progress parser lock poisoned")))
                    }
                    Err(TryLockError::WouldBlock) => None,
                };
                if let Some(result) = result {
                    return result;
                }
                tokio::time::sleep(Duration::from_millis(1)).await;
            }
        })
    }

    fn finish(&mut self) -> SinkFuture<'_> {
        Box::pin(std::future::ready(Ok(())))
    }
}

fn proved_closure(closed: &ClosedSession) -> bool {
    closed.child_spawned()
        && closed.child_reaped()
        && closed.outputs_joined()
        && closed.namespace_cleaned()
        && closed.coordinator_joined()
}

struct Charge(Box<Ticket>);

impl SessionCharge for Charge {
    fn mark_uncertain(&mut self) {
        self.0.mark_uncertain();
    }

    fn release(mut self: Box<Self>, closed: &ClosedSession) {
        if !closed.child_spawned()
            || proved_closure(closed)
            || closed.failed_before_output_dispatch()
        {
            self.0.release(closed);
        } else {
            self.mark_uncertain();
        }
    }
}

pub(crate) async fn run(
    invocation: NvidiaInvocation,
    input: PinnedMediaSource,
    deadline: DeadlinePolicy,
    ticket: Ticket,
    cancel: CancellationToken,
    observer: &Observer,
) -> Result<RunOutput> {
    let policy = match SessionPolicy::byte_fixture().with_stage_deadline(deadline) {
        Ok(policy) => policy,
        Err(error) => return ticket.finish(Err(error)),
    };
    let parser = Arc::new(Mutex::new(Parser::new()));
    let owned_cancel = cancel.child_token();
    let stdout = StdoutMode::Binary {
        sink: Box::new(Sink(parser.clone())),
        byte_limit: SeekableInvocationSpec::STDOUT_LIMIT,
    };
    let NvidiaInvocation {
        invocation,
        reservation,
        prepared,
    } = invocation;
    let process = async {
        let settled = if let Some(prepared) = prepared {
            MediaProcessSession::run_prepared_nvidia(
                input,
                invocation,
                stdout,
                policy,
                *prepared,
                Box::new(Charge(Box::new(ticket))),
                owned_cancel.clone(),
            )
            .await?
        } else {
            run_reserved(
                Some(input),
                invocation,
                stdout,
                policy,
                NvidiaReservationRequest::Encode(reservation),
                ticket,
                owned_cancel.clone(),
            )
            .await?
        };
        if let Some(closure) = settled.closure
            && let Err(error) = observer(crate::ExecutionEvent::NativeNvidiaClosed(closure)).await
        {
            tracing::error!(
                receipt_code = %error.code,
                process_code = ?settled.output.as_ref().err().map(|error| error.code.as_str()),
                "Could not retain the native NVIDIA closure evidence"
            );
            return Err(DomainError::new(
                "GPU_RESERVATION_UNCERTAIN",
                "The native NVIDIA process closed but its settlement could not be retained",
            ));
        }
        settled.output
    };
    observe_process(parser, owned_cancel.clone(), process, observer, false).await
}

pub(crate) async fn run_reserved(
    input: Option<PinnedMediaSource>,
    invocation: SeekableInvocationSpec,
    stdout: StdoutMode,
    policy: SessionPolicy,
    reservation: NvidiaReservationRequest,
    ticket: Ticket,
    cancel: CancellationToken,
) -> Result<ReservedNvidiaRun> {
    let claim = match NvidiaReservation::acquire_bounded(
        reservation,
        &cancel,
        NvidiaReservation::PREPARATION_DEADLINE,
    )
    .await
    {
        Ok(claim) => claim,
        Err(error) => return ticket.finish(Err(error)),
    };
    MediaProcessSession::run_reserved_nvidia(
        input,
        invocation,
        stdout,
        policy,
        claim,
        Box::new(Charge(Box::new(ticket))),
        cancel,
    )
    .await
}
