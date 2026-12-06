//! Drain both native output streams and join their workers.
#[cfg(all(windows, target_arch = "x86_64"))]
use super::held;
use super::{CoordinatorState, Shared, StdoutMode, error};
use nw_domain::Result;
use std::sync::{Arc, atomic::Ordering};
use tokio::io::{AsyncRead, AsyncReadExt};

pub(super) async fn output<R: AsyncRead + Unpin>(
    mut reader: R,
    mut mode: StdoutMode,
    shared: &Shared,
) -> Result<(Vec<u8>, u64)> {
    let cancel = &shared.cancel;
    let mut buffer = [0; 8192];
    let mut total = 0u64;
    let mut captured = Vec::new();
    loop {
        let count = tokio::select! { biased; _ = cancel.cancelled() => return Err(error("CANCELLED", "Output wait cancelled")), count = reader.read(&mut buffer) => count.map_err(crate::files::io_error)? };
        if count == 0 {
            break;
        }
        total = total
            .checked_add(count as u64)
            .ok_or_else(|| error("RESOURCE_LIMIT", "Output count overflow"))?;
        shared.stdout_bytes.store(total, Ordering::Release);
        match &mut mode {
            StdoutMode::Capture { limit } => {
                if total > *limit as u64 {
                    return Err(error("RESOURCE_LIMIT", "Capture budget exceeded"));
                }
                captured.extend_from_slice(&buffer[..count]);
            }
            StdoutMode::Binary { sink, byte_limit } => {
                if total > *byte_limit {
                    return Err(error("RESOURCE_LIMIT", "Binary output budget exceeded"));
                }
                tokio::select! { biased; _ = cancel.cancelled() => return Err(error("CANCELLED", "Sink wait cancelled")), result = sink.write(&buffer[..count]) => result? }
            }
        }
    }
    if let StdoutMode::Binary { sink, .. } = &mut mode {
        tokio::select! { biased; _ = cancel.cancelled() => return Err(error("CANCELLED", "Sink finish cancelled")), result = sink.finish() => result? }
    }
    Ok((captured, total))
}
pub(super) async fn diagnostics<R: AsyncRead + Unpin>(
    mut reader: R,
    shared: Arc<Shared>,
    #[cfg(all(windows, target_arch = "x86_64"))] receipt: Option<
        Arc<held::nvenc_diagnostics::Receipt>,
    >,
    #[cfg(all(windows, target_arch = "x86_64"))] filter_receipt: Option<
        Arc<held::filter_reconfiguration::Receipt>,
    >,
) -> Result<(Vec<u8>, u64)> {
    let mut buffer = [0; 8192];
    let mut tail = std::collections::VecDeque::with_capacity(4096);
    let mut total = 0u64;
    #[cfg(all(windows, target_arch = "x86_64"))]
    let mut scan = receipt
        .as_ref()
        .map(|_| held::nvenc_diagnostics::Scan::default());
    #[cfg(all(windows, target_arch = "x86_64"))]
    let mut filter_scan = filter_receipt
        .as_ref()
        .map(|_| held::filter_reconfiguration::Scan::default());
    loop {
        let count = reader
            .read(&mut buffer)
            .await
            .map_err(crate::files::io_error)?;
        if count == 0 {
            #[cfg(all(windows, target_arch = "x86_64"))]
            if let (Some(scan), Some(receipt)) = (scan, receipt)
                && let Some(failure) = scan.finished()
            {
                receipt.record(failure);
            }
            #[cfg(all(windows, target_arch = "x86_64"))]
            if let (Some(scan), Some(receipt)) = (filter_scan, filter_receipt) {
                receipt.close(scan);
            }
            return Ok((tail.into_iter().collect(), total));
        }
        total = total
            .checked_add(count as u64)
            .ok_or_else(|| error("RESOURCE_LIMIT", "Diagnostic count overflow"))?;
        shared.diagnostic_bytes.store(total, Ordering::Release);
        #[cfg(all(windows, target_arch = "x86_64"))]
        if let Some(scan) = &mut scan {
            scan.feed(&buffer[..count]);
        }
        #[cfg(all(windows, target_arch = "x86_64"))]
        if let Some(scan) = &mut filter_scan {
            scan.feed(&buffer[..count]);
        }
        for byte in &buffer[..count] {
            if tail.len() == 4096 {
                tail.pop_front();
            }
            tail.push_back(*byte);
        }
    }
}

pub(super) async fn observe_tasks(shared: &Shared, state: &mut CoordinatorState) {
    for (task, output) in [
        (&mut state.stdout, &mut state.out),
        (&mut state.stderr, &mut state.err),
    ] {
        if task
            .as_ref()
            .is_some_and(tokio::task::JoinHandle::is_finished)
            && let Some(join) = task.take()
        {
            match join.await {
                Ok(Ok(result)) => *output = Some(result),
                Ok(Err(cause)) => shared.fail(cause),
                Err(problem) if problem.is_panic() => shared.fail(error(
                    "SESSION_COORDINATOR_PANIC",
                    "Owned output task panicked",
                )),
                Err(_) => shared.fail(error(
                    "SESSION_OUTPUT_FAILED",
                    "Output task was unexpectedly cancelled",
                )),
            }
        }
    }
}
