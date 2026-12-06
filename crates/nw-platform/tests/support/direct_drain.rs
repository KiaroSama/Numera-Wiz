//! Verify ordinary Windows capture and exact Job closure with independently gated readers.
use super::seekable::ProcessWitness;
use nw_domain::{DomainError, Result};
use nw_platform::process::{
    AsyncChunkSink, SinkFuture, StreamLimits, stream_readonly_with_sink, stream_with_sink,
};
use std::{
    fs,
    io::{Seek, SeekFrom},
    path::Path,
    time::{Duration, Instant},
};
use tokio::sync::oneshot;
use tokio_util::sync::CancellationToken;
use windows_sys::Win32::Foundation::{WAIT_OBJECT_0, WAIT_TIMEOUT};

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

#[derive(Clone, Copy)]
enum Last {
    Family,
    Reader,
    Deadline,
}

const READY: Duration = Duration::from_secs(4);
const DIAGNOSTIC: &[u8] = b"direct-held-progress-diagnostic";

async fn observe_family(ready: &Path) -> (ProcessWitness, ProcessWitness) {
    let stop = Instant::now() + READY;
    loop {
        if let Ok(text) = fs::read_to_string(ready) {
            let ids = text
                .split_ascii_whitespace()
                .map(|id| id.parse::<u32>().unwrap())
                .collect::<Vec<_>>();
            let [primary, descendant] = ids.as_slice() else {
                panic!("Expected exactly two owned process identities")
            };
            assert_ne!(primary, descendant);
            return (
                ProcessWitness::open(*primary),
                ProcessWitness::open(*descendant),
            );
        }
        assert!(
            Instant::now() < stop,
            "The held progress fixture did not retain its native Job witnesses"
        );
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
}

async fn wait_exit(process: &ProcessWitness) {
    wait_exit_before(process, Instant::now() + READY).await;
}

async fn wait_exit_before(process: &ProcessWitness, stop: Instant) {
    loop {
        assert!(
            Instant::now() < stop,
            "The exact owned process did not exit"
        );
        match process.state() {
            WAIT_OBJECT_0 => return,
            WAIT_TIMEOUT => tokio::time::sleep(Duration::from_millis(5)).await,
            value => panic!("Native wait failed with status {value}"),
        }
    }
}

async fn held_progress_case(program: &Path, last: Last) {
    let root = tempfile::tempdir().unwrap();
    let ready = root.path().join("ready");
    let primary_release = root.path().join("primary-release");
    let descendant_release = root.path().join("descendant-release");
    let input_path = root.path().join("held-regular-file");
    fs::write(&input_path, b"00seek-ordinary-file-tail").unwrap();
    let mut input = fs::File::open(&input_path).unwrap();
    input.seek(SeekFrom::Start(2)).unwrap();
    let deadline_case = matches!(last, Last::Deadline);
    let mode = if deadline_case {
        "direct-held-progress-deadline"
    } else {
        "direct-held-progress"
    };
    let args = [
        mode.to_owned(),
        ready.to_str().unwrap().to_owned(),
        primary_release.to_str().unwrap().to_owned(),
        descendant_release.to_str().unwrap().to_owned(),
    ];
    let (signal, entered) = oneshot::channel();
    let (release, gate) = oneshot::channel();
    let (drop_signal, mut dropped) = oneshot::channel();
    let program = program.to_owned();
    let stage_deadline = if deadline_case {
        READY * 2
    } else {
        Duration::from_secs(12)
    };
    let fixture_stop = tokio::time::Instant::now()
        + stage_deadline
        + Duration::from_secs(nw_domain::execution::TERMINATION_GRACE_SECONDS);
    let mut job = tokio::spawn(async move {
        stream_readonly_with_sink(
            &program,
            &args,
            stage_deadline,
            StreamLimits {
                stdout_bytes: 64,
                stderr_bytes: 64,
            },
            input,
            Box::new(GatedFinish {
                bytes: Vec::new(),
                entered: Some(signal),
                release: Some(gate),
                dropped: Some(drop_signal),
            }),
            CancellationToken::new(),
        )
        .await
    });
    let (primary, descendant) = observe_family(&ready).await;
    assert_eq!(primary.state(), WAIT_TIMEOUT);
    assert_eq!(descendant.state(), WAIT_TIMEOUT);
    fs::write(&primary_release, b"go").unwrap();
    wait_exit(&primary).await;
    let stdout = tokio::time::timeout(READY, entered).await.unwrap().unwrap();
    assert_eq!(stdout, b"frame=1\n");
    match last {
        Last::Family => {
            release.send(Ok(())).unwrap();
            tokio::time::timeout(READY, &mut dropped)
                .await
                .unwrap()
                .unwrap();
            assert_eq!(descendant.state(), WAIT_TIMEOUT);
            assert!(
                tokio::time::timeout(Duration::from_millis(120), &mut job)
                    .await
                    .is_err()
            );
            fs::write(&descendant_release, b"go").unwrap();
        }
        Last::Reader => {
            fs::write(&descendant_release, b"go").unwrap();
            wait_exit(&descendant).await;
            assert!(matches!(
                dropped.try_recv(),
                Err(oneshot::error::TryRecvError::Empty)
            ));
            assert!(
                tokio::time::timeout(Duration::from_millis(120), &mut job)
                    .await
                    .is_err()
            );
            release.send(Ok(())).unwrap();
            tokio::time::timeout(READY, &mut dropped)
                .await
                .unwrap()
                .unwrap();
        }
        Last::Deadline => {
            assert_eq!(descendant.state(), WAIT_TIMEOUT);
            assert!(matches!(
                dropped.try_recv(),
                Err(oneshot::error::TryRecvError::Empty)
            ));
            let result = tokio::time::timeout_at(fixture_stop, job)
                .await
                .expect("The Windows Job deadline must settle while the descendant is held")
                .unwrap()
                .unwrap_err();
            assert_eq!(primary.state(), WAIT_OBJECT_0);
            // The Job count can reach zero before the exact process handle
            // signals. Prove its exit within the original cleanup horizon.
            wait_exit_before(&descendant, fixture_stop.into_std()).await;
            assert!(!descendant_release.exists());
            assert!(
                dropped.try_recv().is_ok(),
                "The expired stdout sink was joined"
            );
            assert_eq!(result.code, "PROCESS_TIMEOUT");
            return;
        }
    }
    let result = tokio::time::timeout(READY, job)
        .await
        .unwrap()
        .unwrap()
        .unwrap();
    assert_eq!(primary.state(), WAIT_OBJECT_0);
    assert_eq!(descendant.state(), WAIT_OBJECT_0);
    assert_eq!(result.exit_code, Some(0));
    assert!(result.stdout.is_empty());
    assert_eq!(result.stderr_tail.as_bytes(), DIAGNOSTIC);
    assert_eq!(result.diagnostic_bytes, DIAGNOSTIC.len() as u64);
}

pub(super) async fn cases(program: &Path) {
    for case in [Case::Complete, Case::Deadline, Case::Cancel, Case::Reject] {
        gated_case(program, case).await;
    }
    for last in [Last::Family, Last::Reader, Last::Deadline] {
        held_progress_case(program, last).await;
    }
}
