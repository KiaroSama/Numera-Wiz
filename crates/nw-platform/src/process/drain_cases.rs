use super::{
    AsyncChunkSink, CaptureLimits, SinkFuture, StreamConsumer, StreamLimits, StreamedOutput,
    run_with_stdin, stream_with_sink,
};
use nw_domain::{DomainError, Result, execution::DeadlinePolicy};
use std::{path::PathBuf, process::Stdio, time::Duration};
use tokio::sync::oneshot;
use tokio_util::sync::CancellationToken;

struct GatedFinish {
    bytes: Vec<u8>,
    entered: Option<oneshot::Sender<usize>>,
    release: Option<oneshot::Receiver<Result<()>>>,
    dropped: Option<oneshot::Sender<()>>,
}

impl AsyncChunkSink for GatedFinish {
    fn write<'a>(&'a mut self, bytes: &'a [u8]) -> SinkFuture<'a> {
        self.bytes.extend_from_slice(bytes);
        Box::pin(async { Ok(()) })
    }

    fn finish(&mut self) -> SinkFuture<'_> {
        Box::pin(async {
            #[cfg(unix)]
            observe_exited_primary(&self.bytes).await;
            #[cfg(windows)]
            assert_eq!(self.bytes.trim_ascii(), b"direct-drain-fixture");
            self.entered.take().unwrap().send(self.bytes.len()).unwrap();
            self.release.take().unwrap().await.unwrap()
        })
    }
}

impl Drop for GatedFinish {
    fn drop(&mut self) {
        let _ = self.dropped.take().unwrap().send(());
    }
}

#[cfg(unix)]
async fn observe_exited_primary(bytes: &[u8]) {
    use rustix::process::{Pid, WaitId, WaitIdOptions, waitid};
    let pid = Pid::from_raw(std::str::from_utf8(bytes).unwrap().parse().unwrap()).unwrap();
    loop {
        if waitid(
            WaitId::Pid(pid),
            WaitIdOptions::EXITED | WaitIdOptions::NOHANG | WaitIdOptions::NOWAIT,
        )
        .unwrap()
        .is_some()
        {
            return;
        }
        tokio::time::sleep(Duration::from_millis(2)).await;
    }
}

fn emitter() -> (PathBuf, Vec<String>) {
    #[cfg(unix)]
    let (program, args) = (PathBuf::from("/bin/sh"), vec!["-c", "printf '%s' \"$$\""]);
    #[cfg(windows)]
    let (program, args) = (
        PathBuf::from(std::env::var_os("WINDIR").expect("System fixture directory"))
            .join("System32/cmd.exe"),
        vec!["/D", "/C", "echo direct-drain-fixture"],
    );
    (program, args.into_iter().map(String::from).collect())
}

#[derive(Clone, Copy)]
enum Case {
    Complete,
    Deadline,
    DisabledDrain,
    Cancel,
    Reject,
}

async fn gated_drain(case: Case) {
    let (program, args) = emitter();
    let (signal, entered) = oneshot::channel();
    let (release, gate) = oneshot::channel();
    let (drop_signal, mut dropped) = oneshot::channel();
    let cancel = CancellationToken::new();
    let job = tokio::spawn({
        let cancel = cancel.clone();
        async move {
            let sink = Box::new(GatedFinish {
                bytes: Vec::new(),
                entered: Some(signal),
                release: Some(gate),
                dropped: Some(drop_signal),
            });
            if matches!(case, Case::DisabledDrain) {
                return run_with_stdin(
                    &program,
                    &args,
                    DeadlinePolicy::Disabled.duration().unwrap(),
                    CaptureLimits {
                        stdout: 0,
                        stderr: 64,
                    },
                    Stdio::null().into(),
                    Some(StreamedOutput {
                        max_bytes: 64,
                        consumer: StreamConsumer::Asynchronous(sink),
                    }),
                    cancel,
                )
                .await;
            }
            stream_with_sink(
                &program,
                &args,
                Duration::from_secs(2),
                StreamLimits {
                    stdout_bytes: 64,
                    stderr_bytes: 64,
                },
                sink,
                cancel,
            )
            .await
        }
    });
    let bytes = tokio::time::timeout(Duration::from_secs(2), entered)
        .await
        .expect("The real child exited and entered its gated stdout drain")
        .unwrap();
    assert!(bytes > 0);
    assert!(!job.is_finished());
    match case {
        Case::Complete => release.send(Ok(())).unwrap(),
        Case::Cancel => cancel.cancel(),
        Case::Deadline | Case::DisabledDrain => {}
        Case::Reject => release
            .send(Err(DomainError::new(
                "TEST_SINK_REJECTED",
                "Fixture rejected final output",
            )))
            .unwrap(),
    }
    let outer_bound = match case {
        Case::DisabledDrain => Duration::from_secs(7),
        _ => Duration::from_secs(3),
    };
    let result = tokio::time::timeout(outer_bound, job)
        .await
        .expect("The gated process output must settle within its bound")
        .unwrap();
    assert!(
        dropped.try_recv().is_ok(),
        "The sink was joined before return"
    );
    let expected = match case {
        Case::Complete => {
            let output = result.unwrap();
            assert_eq!(output.exit_code, Some(0));
            assert!(output.stdout.is_empty());
            assert_eq!(output.diagnostic_bytes, 0);
            return;
        }
        Case::Deadline | Case::DisabledDrain => "PROCESS_TIMEOUT",
        Case::Cancel => "CANCELLED",
        Case::Reject => "TEST_SINK_REJECTED",
    };
    let error = result.unwrap_err();
    if matches!(case, Case::DisabledDrain) {
        assert!(error.message.contains("post-exit drain deadline"));
    }
    #[cfg(unix)]
    assert_eq!(error.code, expected);
    #[cfg(windows)]
    {
        assert_eq!(error.code, "TREE_TERMINATION_UNCERTAIN");
        assert!(error.message.contains(expected));
    }
}

pub(super) fn run_cases() {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap()
        .block_on(async {
            for case in [
                Case::Complete,
                Case::Deadline,
                Case::DisabledDrain,
                Case::Cancel,
                Case::Reject,
            ] {
                gated_drain(case).await;
            }
        });
}
