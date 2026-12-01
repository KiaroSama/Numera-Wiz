//! Progress for a required GPU run backed by the native seekable session.
use super::{Parser, invalid, observe_process};
use crate::{Observer, budget::Ticket};
use nw_domain::{DomainError, Result, execution::DeadlinePolicy};
use nw_platform::process::{
    AsyncChunkSink, ClosedSession, MediaProcessSession, RunOutput, SeekableInvocationSpec,
    SessionCharge, SessionFailure, SessionPolicy, Settlement, SinkFuture, StdoutMode,
};
use std::{
    fs::File,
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
        if !closed.child_spawned() || proved_closure(closed) {
            self.0.release(closed);
        } else {
            self.mark_uncertain();
        }
    }
}

fn unsettled(cause: &str) -> DomainError {
    DomainError::new(
        "SESSION_SETTLEMENT_UNCERTAIN",
        format!("The owned NVIDIA session retained resources after {cause}"),
    )
}

fn session_error(failure: SessionFailure) -> DomainError {
    match failure.settlement {
        Settlement::Closed(closed) if !closed.child_spawned() || proved_closure(&closed) => {
            failure.cause
        }
        _ => unsettled(&failure.cause.code),
    }
}

pub(crate) async fn run(
    invocation: SeekableInvocationSpec,
    input: File,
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
    let scope = owned_cancel.clone();
    let process = async move {
        let session = MediaProcessSession::spawn_seekable(
            input,
            invocation,
            stdout,
            policy,
            Box::new(Charge(Box::new(ticket))),
            scope,
        )
        .await
        .map_err(session_error)?;
        let result = session.finish().await.map_err(session_error)?;
        if !proved_closure(&result.closed) {
            return Err(unsettled("an incomplete closure receipt"));
        }
        Ok(result.output)
    };
    observe_process(parser, owned_cancel, process, observer).await
}
