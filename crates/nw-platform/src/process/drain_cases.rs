use super::{
    AsyncChunkSink, CaptureLimits, SinkFuture, StreamConsumer, StreamLimits, StreamedOutput,
    run_with_stdin, stream_with_sink,
};
use nw_domain::{DomainError, Result, execution::DeadlinePolicy};
use rustix::process::{Pid, WaitId, WaitIdOptions, WaitIdStatus, waitid};
use std::{path::PathBuf, process::Stdio, time::Duration};
use tokio::sync::oneshot;
use tokio_util::sync::CancellationToken;

#[cfg(target_os = "linux")]
mod inherited;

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
            let text = std::str::from_utf8(self.bytes.strip_suffix(b"\n").unwrap()).unwrap();
            let pid = Pid::from_raw(text.parse().unwrap()).unwrap();
            assert_eq!(observe_exited_primary(pid).await.exit_status(), Some(0));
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

async fn observe_exited_primary(pid: Pid) -> WaitIdStatus {
    loop {
        if let Some(status) = waitid(
            WaitId::Pid(pid),
            WaitIdOptions::EXITED | WaitIdOptions::NOHANG | WaitIdOptions::NOWAIT,
        )
        .unwrap()
        {
            return status;
        }
        tokio::time::sleep(Duration::from_millis(2)).await;
    }
}

fn emitter() -> (PathBuf, Vec<String>) {
    (
        PathBuf::from("/bin/sh"),
        vec!["-c".into(), r#"printf '%s\n' "$$""#.into()],
    )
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
    assert_eq!(error.code, expected);
}

async fn launch_deadline_while_owner_gate_is_busy() {
    let directory = tempfile::tempdir().unwrap();
    let started = directory.path().join("started");
    let args = vec![
        "-c".into(),
        r#"printf '%s' spawned > "$1""#.into(),
        "fixture".into(),
        started.to_str().unwrap().into(),
    ];
    let gate = std::sync::Arc::new(tokio::sync::Mutex::new(()));
    let guard = gate.lock().await;
    let quarantined = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    let failed = tokio::time::timeout(
        Duration::from_secs(2),
        super::with_owner_launch_admission(
            gate.clone(),
            quarantined.clone(),
            super::run(
                std::path::Path::new("/bin/sh"),
                &args,
                Duration::from_millis(40),
                64,
                CancellationToken::new(),
            ),
        ),
    )
    .await
    .expect("The reviewed deadline must bound owner admission")
    .unwrap_err();
    assert_eq!(failed.code, "PROCESS_TIMEOUT");
    drop(guard);
    assert!(!started.exists(), "The expired child may not start");
    super::with_owner_launch_admission(
        gate,
        quarantined,
        super::run(
            std::path::Path::new("/bin/sh"),
            &args,
            Duration::from_secs(2),
            64,
            CancellationToken::new(),
        ),
    )
    .await
    .unwrap();
    assert_eq!(std::fs::read(started).unwrap(), b"spawned");
}

#[derive(Default)]
struct PidLine(Vec<u8>);

impl PidLine {
    fn feed(&mut self, bytes: &[u8]) -> Option<i32> {
        assert!(
            self.0.len() + bytes.len() <= 11,
            "Fixture PID must be one short line"
        );
        self.0.extend_from_slice(bytes);
        let record = self.0.strip_suffix(b"\n")?;
        assert!(!record.is_empty() && record.iter().all(u8::is_ascii_digit));
        Some(std::str::from_utf8(record).unwrap().parse().unwrap())
    }
}

async fn captured_output_stops_at_the_first_excess_byte() {
    let limits = CaptureLimits {
        stdout: 8,
        stderr: 4,
    };
    let program = std::path::Path::new("/bin/sh");
    let complete = run_with_stdin(
        program,
        &[
            "-c".into(),
            "printf 12345678; printf prefix-12345678 >&2".into(),
        ],
        Some(Duration::from_secs(2)),
        limits,
        Stdio::null().into(),
        None,
        CancellationToken::new(),
    )
    .await
    .unwrap();
    assert_eq!(complete.stdout, b"12345678");
    assert_eq!(complete.stderr_tail, "5678");
    assert_eq!(complete.diagnostic_bytes, 15);
    let failure = tokio::time::timeout(
        Duration::from_secs(2),
        run_with_stdin(
            program,
            &[
                "-c".into(),
                r#"printf 123456789; kill -STOP "$$"; exit 90"#.into(),
            ],
            None,
            CaptureLimits {
                stdout: 8,
                stderr: 4,
            },
            Stdio::null().into(),
            None,
            CancellationToken::new(),
        ),
    )
    .await
    .expect("Capture overrun must stop a live producer without a stage deadline")
    .unwrap_err();
    assert_eq!(failure.code, "RESOURCE_LIMIT");
}

struct PanickingWriter {
    pid: PidLine,
    observed: Option<oneshot::Sender<i32>>,
}

impl AsyncChunkSink for PanickingWriter {
    fn write<'a>(&'a mut self, bytes: &'a [u8]) -> SinkFuture<'a> {
        Box::pin(async move {
            if let Some(pid) = self.pid.feed(bytes) {
                self.observed.take().unwrap().send(pid).unwrap();
                panic!("Controlled async stdout failure");
            }
            Ok(())
        })
    }

    fn finish(&mut self) -> SinkFuture<'_> {
        Box::pin(async { panic!("The live fixture must fail before stdout EOF") })
    }
}

fn held_emitter() -> (PathBuf, Vec<String>) {
    (
        PathBuf::from("/bin/sh"),
        vec!["-c".into(), r#"printf '%s\n' "$$"; kill -STOP "$$""#.into()],
    )
}

fn assert_reaped(pid: i32) {
    assert!(matches!(
        waitid(
            WaitId::Pid(Pid::from_raw(pid).unwrap()),
            WaitIdOptions::EXITED | WaitIdOptions::NOHANG
        ),
        Err(rustix::io::Errno::CHILD)
    ));
}

async fn stdout_panic_stops_held_producer() {
    let (program, args) = held_emitter();
    let (report, observed) = oneshot::channel();
    let result = tokio::time::timeout(
        Duration::from_secs(3),
        run_with_stdin(
            &program,
            &args,
            None,
            CaptureLimits::standard(0),
            Stdio::null().into(),
            Some(StreamedOutput {
                max_bytes: 64,
                consumer: StreamConsumer::Asynchronous(Box::new(PanickingWriter {
                    pid: PidLine::default(),
                    observed: Some(report),
                })),
            }),
            CancellationToken::new(),
        ),
    )
    .await
    .expect("A reader panic must stop the deadline-disabled producer")
    .unwrap_err();
    assert_eq!(result.code, "PROCESS_CAPTURE_FAILED");
    assert_reaped(observed.await.unwrap());
}

async fn stderr_failure_stops_held_producer() {
    use tokio::io::{AsyncBufReadExt, BufReader};
    let (program, args) = held_emitter();
    let cancel = CancellationToken::new();
    let mut child =
        super::launch_admission::spawn_owned(&program, &args, Stdio::null().into(), None, &cancel)
            .await
            .unwrap();
    let pid = child.id().unwrap();
    let mut stdout = BufReader::new(child.stdout().take().unwrap());
    let mut line = String::new();
    tokio::time::timeout(Duration::from_secs(2), stdout.read_line(&mut line))
        .await
        .unwrap()
        .unwrap();
    assert_eq!(line, format!("{pid}\n"));
    let stderr = child.stderr().take().unwrap();
    let output_failed = CancellationToken::new();
    let out = super::monitored_reader(super::capture_stdout(stdout, 64), output_failed.clone());
    let err = super::monitored_reader(
        async move {
            drop(stderr);
            Err::<super::settlement::Capture, _>(std::io::Error::other(
                "Controlled stderr read failure",
            ))
        },
        output_failed.clone(),
    );
    let result = tokio::time::timeout(
        Duration::from_secs(3),
        super::settlement::complete(
            child.as_mut(),
            async { tokio::join!(out, err) },
            None,
            &cancel,
            &cancel.child_token(),
            &output_failed,
        ),
    )
    .await
    .expect("The stderr failure must stop the deadline-disabled producer")
    .unwrap_err();
    assert_eq!(result.code, "PROCESS_CAPTURE_FAILED");
    assert!(result.message.contains("Controlled stderr read failure"));
    assert_reaped(i32::try_from(pid).unwrap());
}

async fn synchronous_callback_stays_owned_after_native_stop(expected: &str) {
    let overrun = expected == "RESOURCE_LIMIT";
    let temporary = tempfile::tempdir().unwrap();
    let proceed = temporary.path().join("produce-past-budget");
    let (program, args) = if overrun {
        (
            PathBuf::from("/bin/sh"),
            vec![
                "-c".into(),
                r#"printf '%s\n' "$$"
while [ ! -e "$1" ]; do :; done
printf '%065d' 0
kill -STOP "$$""#
                    .into(),
                "bounded-output-fixture".into(),
                proceed.to_str().unwrap().into(),
            ],
        )
    } else {
        emitter()
    };
    let (started, active) = oneshot::channel();
    let mut started = Some(started);
    let (release, released) = std::sync::mpsc::channel();
    let mut record = PidLine::default();
    let callback = Box::new(move |bytes: &[u8]| {
        if let Some(pid) = record.feed(bytes) {
            started.take().unwrap().send(pid).unwrap();
            released.recv_timeout(Duration::from_secs(3)).unwrap();
        }
        Ok(())
    });
    let job = tokio::spawn(async move {
        run_with_stdin(
            &program,
            &args,
            Some(if overrun {
                Duration::from_secs(10)
            } else {
                Duration::from_millis(250)
            }),
            CaptureLimits::standard(0),
            Stdio::null().into(),
            Some(StreamedOutput {
                max_bytes: 64,
                consumer: StreamConsumer::Synchronous(callback),
            }),
            CancellationToken::new(),
        )
        .await
    });
    let pid = Pid::from_raw(
        tokio::time::timeout(Duration::from_secs(2), active)
            .await
            .unwrap()
            .unwrap(),
    )
    .unwrap();
    if overrun {
        assert!(
            waitid(
                WaitId::Pid(pid),
                WaitIdOptions::EXITED | WaitIdOptions::NOHANG | WaitIdOptions::NOWAIT,
            )
            .unwrap()
            .is_none(),
            "The budget fixture must have a live producer when stdout crosses its limit"
        );
        std::fs::write(proceed, b"emit").unwrap();
    }
    tokio::time::timeout(Duration::from_secs(2), async {
        loop {
            match waitid(
                WaitId::Pid(pid),
                WaitIdOptions::EXITED | WaitIdOptions::NOHANG | WaitIdOptions::NOWAIT,
            ) {
                Err(rustix::io::Errno::CHILD) => break,
                Err(cause) => panic!("Cannot observe the fixture child: {cause}"),
                Ok(_) => tokio::time::sleep(Duration::from_millis(2)).await,
            }
        }
    })
    .await
    .expect("The native process must be reaped while the callback is still blocked");
    assert!(
        !job.is_finished(),
        "The owner must still join the running callback"
    );
    release.send(()).unwrap();
    let failure = job.await.unwrap().unwrap_err();
    assert_eq!(failure.code, expected);
}

async fn joined_synchronous_callback_panic_is_an_output_failure() {
    let (program, args) = emitter();
    let (started, active) = oneshot::channel();
    let mut started = Some(started);
    let mut record = PidLine::default();
    let callback = Box::new(move |bytes: &[u8]| {
        if let Some(native_pid) = record.feed(bytes) {
            started.take().unwrap().send(native_pid).unwrap();
            panic!("Joined consumer fixture panic");
        }
        Ok(())
    });
    let failure = run_with_stdin(
        &program,
        &args,
        Some(Duration::from_secs(2)),
        CaptureLimits::standard(0),
        Stdio::null().into(),
        Some(StreamedOutput::legacy(callback)),
        CancellationToken::new(),
    )
    .await
    .unwrap_err();
    assert_eq!(failure.code, "PROCESS_OUTPUT_REJECTED");
    let pid = Pid::from_raw(active.await.unwrap()).unwrap();
    assert!(matches!(
        waitid(
            WaitId::Pid(pid),
            WaitIdOptions::EXITED | WaitIdOptions::NOHANG
        ),
        Err(rustix::io::Errno::CHILD)
    ));
}

pub(super) fn run_cases() {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap()
        .block_on(async {
            let mut fragmented = PidLine::default();
            assert_eq!(fragmented.feed(b"12"), None);
            assert_eq!(fragmented.feed(b"345"), None);
            assert_eq!(fragmented.feed(b"\n"), Some(12345));
            captured_output_stops_at_the_first_excess_byte().await;
            stdout_panic_stops_held_producer().await;
            stderr_failure_stops_held_producer().await;
            launch_deadline_while_owner_gate_is_busy().await;
            for failure in ["PROCESS_TIMEOUT", "RESOURCE_LIMIT"] {
                synchronous_callback_stays_owned_after_native_stop(failure).await;
            }
            joined_synchronous_callback_panic_is_an_output_failure().await;
            for case in [
                Case::Complete,
                Case::Deadline,
                Case::DisabledDrain,
                Case::Cancel,
                Case::Reject,
            ] {
                gated_drain(case).await;
            }
            #[cfg(target_os = "linux")]
            inherited::run_cases().await;
        });
}
