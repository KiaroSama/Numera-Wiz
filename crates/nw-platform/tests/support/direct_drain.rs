//! Verify ordinary Windows capture after the exact primary closes stdout.
use nw_domain::{DomainError, Result};
use nw_platform::process::{AsyncChunkSink, SinkFuture, StreamLimits, stream_with_sink};
use std::{path::Path, time::Duration};
use tokio::sync::oneshot;
use tokio_util::sync::CancellationToken;

struct GatedFinish {
    bytes: Vec<u8>,
    entered: Option<oneshot::Sender<Vec<u8>>>,
    release: Option<oneshot::Receiver<Result<()>>>,
    dropped: Option<oneshot::Sender<()>>,
}

impl AsyncChunkSink for GatedFinish {
    fn write<'a>(&'a mut self, bytes: &'a [u8]) -> SinkFuture<'a> {
        self.bytes.extend_from_slice(bytes);
        Box::pin(async { Ok(()) })
    }

    fn finish(&mut self) -> SinkFuture<'_> {
        self.entered
            .take()
            .unwrap()
            .send(std::mem::take(&mut self.bytes))
            .unwrap();
        let release = self.release.take().unwrap();
        Box::pin(async move { release.await.unwrap() })
    }
}

impl Drop for GatedFinish {
    fn drop(&mut self) {
        let _ = self.dropped.take().unwrap().send(());
    }
}

#[derive(Clone, Copy)]
enum Case {
    Complete,
    Deadline,
    Cancel,
    Reject,
}

async fn gated_case(program: &Path, case: Case) {
    let (signal, entered) = oneshot::channel();
    let (release, gate) = oneshot::channel();
    let (drop_signal, mut dropped) = oneshot::channel();
    let cancel = CancellationToken::new();
    let job = tokio::spawn({
        let cancel = cancel.clone();
        let program = program.to_owned();
        async move {
            stream_with_sink(
                &program,
                &["direct-drain".into()],
                Duration::from_secs(2),
                StreamLimits {
                    stdout_bytes: 64,
                    stderr_bytes: 64,
                },
                Box::new(GatedFinish {
                    bytes: Vec::new(),
                    entered: Some(signal),
                    release: Some(gate),
                    dropped: Some(drop_signal),
                }),
                cancel,
            )
            .await
        }
    });
    let stdout = tokio::time::timeout(Duration::from_secs(2), entered)
        .await
        .expect("The Windows fixture closed stdout and reached its gated drain")
        .expect("The stdout sink reported its complete fixture bytes");
    assert_eq!(stdout, b"direct-drain-fixture");
    assert!(!job.is_finished());
    let expected = match case {
        Case::Complete => {
            release.send(Ok(())).unwrap();
            None
        }
        Case::Deadline => Some("PROCESS_TIMEOUT"),
        Case::Cancel => {
            cancel.cancel();
            Some("CANCELLED")
        }
        Case::Reject => {
            release
                .send(Err(DomainError::new(
                    "TEST_SINK_REJECTED",
                    "Fixture rejected final output",
                )))
                .unwrap();
            Some("TEST_SINK_REJECTED")
        }
    };
    let result = tokio::time::timeout(Duration::from_secs(3), job)
        .await
        .expect("The Windows Job and stdout sink settled within the active bound")
        .unwrap();
    assert!(dropped.try_recv().is_ok(), "The stdout sink was joined");
    if let Some(expected) = expected {
        assert_eq!(result.unwrap_err().code, expected);
    } else {
        let output = result.unwrap();
        assert_eq!(output.exit_code, Some(0));
        assert!(output.stdout.is_empty());
        assert_eq!(output.diagnostic_bytes, 0);
    }
}

pub(super) async fn cases(program: &Path) {
    for case in [Case::Complete, Case::Deadline, Case::Cancel, Case::Reject] {
        gated_case(program, case).await;
    }
}
