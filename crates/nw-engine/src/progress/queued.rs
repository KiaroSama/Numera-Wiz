//! Keep the audited queued software parser after native process and pipe closure.
use super::{Observer, Parser, invalid, observe_process, process_lifetime_uncertain};
use crate::Engine;
use nw_domain::{DomainError, Result, execution::TERMINATION_GRACE_SECONDS, records::Plan};
use nw_platform::process::{self, AsyncChunkSink, RunOutput, SinkFuture, StreamLimits};
use std::{
    fs::File,
    future::Future,
    path::Path,
    sync::{Arc, Mutex},
    time::Duration,
};
use tokio::{
    sync::mpsc,
    task::{JoinError, JoinHandle},
    time::Instant,
};
use tokio_util::sync::CancellationToken;

const OUTPUT_LIMIT: u64 = 4 * 1024 * 1024 * 1024;

pub(super) type Context = Arc<Mutex<Option<JoinedQueuedProgress>>>;

tokio::task_local! {
    static RETAIN_QUEUED_PROGRESS: Context;
}

/// A stopped finite render whose native family, readers and progress worker all joined.
pub struct JoinedQueuedProgress(DomainError);

impl JoinedQueuedProgress {
    pub fn into_failure(self) -> DomainError {
        self.0
    }
}

impl Engine {
    /// The queued Legacy software caller retains its original dispatch until this returns.
    pub async fn execute_queued_legacy_software(
        &self,
        plan: &Plan,
        cancel: CancellationToken,
        job_id: &str,
        observer: Observer,
    ) -> (Result<()>, Option<JoinedQueuedProgress>) {
        let context = Arc::new(Mutex::new(None));
        let result = RETAIN_QUEUED_PROGRESS
            .scope(
                context.clone(),
                self.execute_observed(plan, cancel, job_id, observer),
            )
            .await
            .map(|_| ());
        let candidate = context.lock().ok().and_then(|mut observed| observed.take());
        let joined = candidate.filter(|observed| {
            result.as_ref().is_err_and(|actual| {
                actual.code == observed.0.code
                    && actual.message == observed.0.message
                    && actual.field == observed.0.field
                    && actual.retryable == observed.0.retryable
            })
        });
        (result, joined)
    }
}

pub(super) fn current() -> Option<Context> {
    RETAIN_QUEUED_PROGRESS.try_with(Clone::clone).ok()
}

struct Forward(Option<mpsc::Sender<Vec<u8>>>);

impl AsyncChunkSink for Forward {
    fn write<'a>(&'a mut self, bytes: &'a [u8]) -> SinkFuture<'a> {
        Box::pin(async move {
            let sender = self.0.as_ref().ok_or_else(rejected)?;
            sender.send(bytes.to_vec()).await.map_err(|_| rejected())
        })
    }

    fn finish(&mut self) -> SinkFuture<'_> {
        // The independent audited worker owns each already accepted chunk.
        drop(self.0.take());
        Box::pin(async { Ok(()) })
    }
}

fn rejected() -> DomainError {
    DomainError::new(
        "PROCESS_OUTPUT_REJECTED",
        "The queued progress worker stopped accepting output",
    )
}

fn cancelled() -> DomainError {
    DomainError::new("CANCELLED", "Owned process stage was cancelled")
}

fn timed_out() -> DomainError {
    DomainError::new(
        "PROCESS_TIMEOUT",
        "Owned process stage exceeded its reviewed deadline",
    )
}

fn capture_unknown() -> DomainError {
    DomainError::new(
        "PROCESS_CAPTURE_FAILED",
        "Queued progress cleanup did not prove the callback and native process joined",
    )
}

fn worker_result(result: std::result::Result<Result<()>, JoinError>) -> Result<()> {
    result.map_err(|_| rejected())?
}

fn ensure_before_cutoff(stop: Instant, cancel: &CancellationToken) -> Result<()> {
    if cancel.is_cancelled() {
        return Err(cancelled());
    }
    if Instant::now() >= stop {
        return Err(timed_out());
    }
    Ok(())
}

async fn cutoff(until: Instant, cancel: &CancellationToken) -> DomainError {
    tokio::select! {
        biased;
        () = cancel.cancelled() => cancelled(),
        () = tokio::time::sleep_until(until) => timed_out(),
    }
}

// Only this owned in-memory parser is eligible for retention. The sink performs
// cancellable sends and never owns or creates the blocking worker itself.
fn worker(
    parser: Arc<Mutex<Parser>>,
    mut receiver: mpsc::Receiver<Vec<u8>>,
    cancel: CancellationToken,
) -> JoinHandle<Result<()>> {
    tokio::task::spawn_blocking(move || {
        while let Some(bytes) = receiver.blocking_recv() {
            if cancel.is_cancelled() {
                return Err(cancelled());
            }
            parser
                .lock()
                .map_err(|_| invalid("Progress parser lock poisoned"))?
                .feed(&bytes)?;
        }
        Ok(())
    })
}

pub(super) async fn run(
    program: &Path,
    args: &[String],
    deadline: Duration,
    input: File,
    cancel: CancellationToken,
    observer: &Observer,
    context: Context,
) -> Result<RunOutput> {
    let parser = Arc::new(Mutex::new(Parser::new()));
    let (sender, receiver) = mpsc::channel(1);
    let cancel = cancel.child_token();
    let callback = worker(parser.clone(), receiver, cancel.clone());
    let stop = Instant::now() + deadline;
    let native = process::stream_readonly_with_sink(
        program,
        args,
        deadline,
        StreamLimits {
            stdout_bytes: OUTPUT_LIMIT,
            stderr_bytes: 64 * 1024,
        },
        input,
        Box::new(Forward(Some(sender))),
        cancel.clone(),
    );
    let capture = supervise(
        native,
        callback,
        stop,
        cancel.clone(),
        context,
        #[cfg(test)]
        None,
    );
    observe_process(parser, cancel, capture, observer, true).await
}

async fn supervise(
    native: impl Future<Output = Result<RunOutput>>,
    mut callback: JoinHandle<Result<()>>,
    stop: Instant,
    cancel: CancellationToken,
    context: Context,
    #[cfg(test)] known_native_close: Option<tokio::sync::oneshot::Sender<()>>,
) -> Result<RunOutput> {
    let grace = Duration::from_secs(TERMINATION_GRACE_SECONDS);
    let stopping = cutoff(stop, &cancel);
    tokio::pin!(native, stopping);
    tokio::select! {
        biased;
        due = &mut stopping => {
            let cleanup = Instant::now() + grace;
            cancel.cancel();
            let (native, callback) = tokio::join!(native, tokio::time::timeout_at(cleanup, callback));
            if native.as_ref().is_err_and(process_lifetime_uncertain) {
                return native;
            }
            let _joined = callback.map_err(|_| capture_unknown())?;
            Err(due)
        }
        native = &mut native => {
            let output = match native {
                Ok(output) => output,
                Err(error) => {
                    if process_lifetime_uncertain(&error) {
                        return Err(error);
                    }
                    cancel.cancel();
                    let cleanup = stop.min(Instant::now()) + grace;
                    let joined = tokio::time::timeout_at(cleanup, callback).await.map_err(|_| capture_unknown())?;
                    if error.code == "PROCESS_OUTPUT_REJECTED"
                        && let Err(cause) = worker_result(joined)
                        && cause.code != "CANCELLED"
                    {
                        return Err(cause);
                    }
                    return Err(error);
                }
            };
            // This success proves the existing supervisor joined both native pipe
            // readers and the whole child family. The parser is still a distinct owner.
            tokio::select! {
                biased;
                due = &mut stopping => {
                    cancel.cancel();
                    #[cfg(test)]
                    if let Some(signal) = known_native_close {
                        let _ = signal.send(());
                    }
                    // Keep the same engine stack, staging, charge and dispatch worker.
                    // The render deadline has expired and this path cannot publish.
                    let _ = callback.await;
                    *context.lock().map_err(|_| capture_unknown())? = Some(JoinedQueuedProgress(due.clone()));
                    Err(due)
                }
                joined = &mut callback => {
                    worker_result(joined)?;
                    ensure_before_cutoff(stop, &cancel)?;
                    Ok(output)
                }
            }
        }
        joined = &mut callback => {
            match worker_result(joined) {
                Ok(()) => {
                    tokio::select! {
                        biased;
                        due = &mut stopping => {
                            cancel.cancel();
                            let outcome = native.await;
                            if outcome.as_ref().is_err_and(process_lifetime_uncertain) {
                                return outcome;
                            }
                            Err(due)
                        }
                        outcome = &mut native => {
                            if outcome.as_ref().is_err_and(process_lifetime_uncertain) {
                                return outcome;
                            }
                            ensure_before_cutoff(stop, &cancel)?;
                            outcome
                        }
                    }
                }
                Err(error) => {
                    if cancel.is_cancelled() {
                        let outcome = native.await;
                        return if outcome.as_ref().is_err_and(process_lifetime_uncertain) { outcome } else { Err(cancelled()) };
                    }
                    cancel.cancel();
                    let outcome = native.await;
                    if outcome.as_ref().is_err_and(process_lifetime_uncertain) { outcome } else { Err(error) }
                }
            }
        }
    }
}

#[cfg(test)]
async fn exercise_worker_first_cutoff(uncertain: bool) {
    let worker = tokio::spawn(async { Ok(()) });
    tokio::time::timeout(Duration::from_secs(2), async {
        while !worker.is_finished() {
            tokio::task::yield_now().await;
        }
    })
    .await
    .expect("The controlled progress worker must finish before the cutoff starts");
    let cancel = CancellationToken::new();
    let native_token = cancel.clone();
    let native = async move {
        native_token.cancelled().await;
        if uncertain {
            Err(DomainError::new(
                "TREE_SETTLEMENT_UNCERTAIN",
                "Controlled native closure uncertainty",
            ))
        } else {
            Ok(RunOutput {
                stdout: Vec::new(),
                stderr_tail: String::new(),
                exit_code: Some(0),
                diagnostic_bytes: 0,
            })
        }
    };
    let context = Context::default();
    let result = tokio::time::timeout(
        Duration::from_secs(2),
        supervise(
            native,
            worker,
            Instant::now() + Duration::from_millis(100),
            cancel,
            context.clone(),
            None,
        ),
    )
    .await
    .expect("Worker-first completion retains the original render cutoff")
    .unwrap_err();
    assert_eq!(
        result.code,
        if uncertain {
            "TREE_SETTLEMENT_UNCERTAIN"
        } else {
            "PROCESS_TIMEOUT"
        }
    );
    assert!(context.lock().unwrap().is_none());
}

#[cfg(test)]
pub(super) fn exercise_late_queued_progress() {
    use crate::budget::ProcessBudget;
    use tokio::sync::oneshot;

    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap()
        .block_on(async {
            for uncertain in [false, true] {
                exercise_worker_first_cutoff(uncertain).await;
            }
            let cancel = CancellationToken::new();
            let budget = ProcessBudget::default();
            let ticket = budget.acquire(&cancel).await.unwrap();
            let unrelated = budget.acquire(&cancel).await.unwrap();
            let (bytes, mut receiver) = mpsc::channel(1);
            let (entered, observed) = oneshot::channel();
            let (release, gate) = std::sync::mpsc::channel();
            let (closed, native_joined) = oneshot::channel();
            let callback = tokio::task::spawn_blocking(move || {
                let mut first = Vec::new();
                while !first.ends_with(b"\n") {
                    let chunk: Vec<u8> = receiver.blocking_recv().unwrap();
                    first.extend(chunk);
                    assert!(first.len() <= 9);
                }
                #[cfg(unix)]
                assert_eq!(first, b"frame=1\n");
                #[cfg(windows)]
                assert_eq!(first, b"frame=1\r\n");
                entered.send(()).unwrap();
                gate.recv_timeout(Duration::from_secs(8)).unwrap();
                Ok(())
            });
            let context = Arc::new(Mutex::new(None));
            let custody = context.clone();
            let handle = tokio::spawn(async move {
                let (program, args) = control_program();
                let input = tempfile::tempfile().unwrap();
                let duration = Duration::from_secs(2);
                let stop = Instant::now() + duration;
                let native = process::stream_readonly_with_sink(
                    &program,
                    &args,
                    duration,
                    StreamLimits {
                        stdout_bytes: 128,
                        stderr_bytes: 64,
                    },
                    input,
                    Box::new(Forward(Some(bytes))),
                    cancel.clone(),
                );
                ticket
                    .finish(supervise(native, callback, stop, cancel, custody, Some(closed)).await)
            });
            tokio::time::timeout(Duration::from_secs(4), observed)
                .await
                .unwrap()
                .unwrap();
            tokio::time::timeout(Duration::from_secs(4), native_joined)
                .await
                .unwrap()
                .unwrap();
            assert!(!handle.is_finished());
            assert!(context.lock().unwrap().is_none());
            assert_eq!(budget.status(), (2, 0, 0));
            release.send(()).unwrap();
            let failure = tokio::time::timeout(Duration::from_secs(2), handle)
                .await
                .unwrap()
                .unwrap()
                .unwrap_err();
            assert_eq!(failure.code, "PROCESS_TIMEOUT");
            assert_eq!(
                context.lock().unwrap().take().unwrap().into_failure().code,
                failure.code
            );
            assert_eq!(budget.status(), (2, 1, 0));
            unrelated.finish(Ok(())).unwrap();
            assert_eq!(budget.status(), (2, 2, 0));
        });
}

#[cfg(test)]
fn control_program() -> (std::path::PathBuf, Vec<String>) {
    #[cfg(unix)]
    let (program, args) = (
        Path::new("/bin/sh").to_owned(),
        ["-c", "printf 'frame=1\\n'"].into_iter(),
    );
    #[cfg(windows)]
    let (program, args) = (
        std::path::PathBuf::from(std::env::var_os("SystemRoot").expect("Windows system root"))
            .join("System32")
            .join("cmd.exe"),
        ["/D", "/Q", "/C", "echo", "frame=1"].into_iter(),
    );
    (program, args.map(String::from).collect())
}
