//! Deliver bounded stdout chunks without blocking the owner's deadline task.
use super::{ChunkConsumer, settlement::Capture};
use nw_domain::{DomainError, Result};
use tokio::{
    io::{AsyncRead, AsyncReadExt},
    sync::mpsc,
    task::JoinError,
};
use tokio_util::sync::CancellationToken;

pub(super) async fn consume<R: AsyncRead + Unpin>(
    reader: R,
    max_bytes: u64,
    mut consumer: ChunkConsumer,
    cancel: CancellationToken,
    output_failed: &CancellationToken,
) -> Result<Capture> {
    let (sender, mut receiver) = mpsc::channel::<Vec<u8>>(1);
    let stopped = cancel.clone();
    // Cancel queued chunks when the async reader is abandoned. An in-flight
    // callback still has to join within the cleanup budget.
    let _cancel_on_drop = cancel.clone().drop_guard();
    let mut worker = tokio::task::spawn_blocking(move || {
        while let Some(chunk) = receiver.blocking_recv() {
            if stopped.is_cancelled() {
                return Err(cancelled());
            }
            consumer(&chunk)?;
        }
        Ok(())
    });
    let forwarded = tokio::select! {
        result = &mut worker => {
            worker_result(result)?;
            return Err(DomainError::new("PROCESS_CAPTURE_FAILED", "Streamed callback stopped before its output reader"));
        }
        result = forward(reader, max_bytes, sender, &cancel) => result,
    };
    if forwarded.is_err() {
        output_failed.cancel();
    }
    // Stop the process family while the running callback joins. At clean EOF
    // the worker still drains accepted chunks in order.
    let consumed = worker_result(worker.await);
    match forwarded {
        Err(error) if error.code != "PROCESS_OUTPUT_REJECTED" => Err(error),
        result => {
            consumed?;
            result.map(|bytes| (Vec::new(), bytes))
        }
    }
}

async fn forward<R: AsyncRead + Unpin>(
    mut reader: R,
    max_bytes: u64,
    sender: mpsc::Sender<Vec<u8>>,
    cancel: &CancellationToken,
) -> Result<u64> {
    let mut buffer = [0; 8192];
    let mut total = 0u64;
    loop {
        let count = tokio::select! {
            biased;
            () = cancel.cancelled() => return Err(cancelled()),
            result = reader.read(&mut buffer) => result.map_err(crate::files::io_error)?,
        };
        if count == 0 {
            return Ok(total);
        }
        total = super::reviewed_stream_bytes(total, count, max_bytes)?;
        tokio::select! {
            biased;
            () = cancel.cancelled() => return Err(cancelled()),
            sent = sender.send(buffer[..count].to_vec()) => {
                sent.map_err(|_| DomainError::new("PROCESS_OUTPUT_REJECTED", "The streamed callback stopped accepting stdout"))?;
            }
        }
    }
}

fn worker_result(result: std::result::Result<Result<()>, JoinError>) -> Result<()> {
    result.map_err(|_| {
        DomainError::new(
            "PROCESS_OUTPUT_REJECTED",
            "The joined streamed callback worker failed",
        )
    })?
}

fn cancelled() -> DomainError {
    DomainError::new("CANCELLED", "Stream consumption was cancelled")
}
