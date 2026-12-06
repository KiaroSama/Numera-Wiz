//! Real held-file and descendant proof under the existing hosted test case.
use nw_domain::execution::DeadlinePolicy;
use nw_platform::{files, process::*};
use sha2::{Digest, Sha256};
use std::{
    fs,
    io::{Read, Seek, SeekFrom, Write},
    os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle},
    path::Path,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, AtomicUsize, Ordering},
    },
    time::{Duration, Instant},
};
use tokio_util::sync::CancellationToken;
use windows_sys::Win32::{
    Foundation::{WAIT_OBJECT_0, WAIT_TIMEOUT},
    System::Threading::{OpenProcess, WaitForSingleObject},
};

#[cfg(target_arch = "x86_64")]
const GPU: &str = "GPU-01234567-89ab-4def-8abc-0123456789ab";
const INPUT: &[u8] = b"00seek-ordinary-file-tail";

struct StreamedProgress(Arc<Mutex<Vec<u8>>>);

impl AsyncChunkSink for StreamedProgress {
    fn write<'a>(&'a mut self, bytes: &'a [u8]) -> SinkFuture<'a> {
        self.0.lock().unwrap().extend_from_slice(bytes);
        Box::pin(std::future::ready(Ok(())))
    }

    fn finish(&mut self) -> SinkFuture<'_> {
        Box::pin(std::future::ready(Ok(())))
    }
}

pub(super) struct ProcessWitness(OwnedHandle);

impl ProcessWitness {
    #[expect(
        unsafe_code,
        reason = "Open the reported still-running fixture descendant once with synchronize rights"
    )]
    pub(super) fn open(id: u32) -> Self {
        const SYNCHRONIZE: u32 = 0x0010_0000;
        // SAFETY: this is a process-id lookup only. The resulting exact handle
        // is retained throughout the trial, with no signal or reopen by PID.
        let handle = unsafe { OpenProcess(SYNCHRONIZE, 0, id) };
        assert!(!handle.is_null(), "Could not retain the fixture descendant");
        Self(unsafe { OwnedHandle::from_raw_handle(handle) })
    }

    #[expect(
        unsafe_code,
        reason = "Observe one owned process handle with no blocking or signaling"
    )]
    pub(super) fn state(&self) -> u32 {
        unsafe { WaitForSingleObject(self.0.as_raw_handle(), 0) }
    }
}

struct Charge {
    state: Arc<AtomicUsize>,
    witness: Arc<Mutex<Option<ProcessWitness>>>,
}
impl SessionCharge for Charge {
    fn mark_uncertain(&mut self) {
        self.state.store(2, Ordering::Release);
    }
    fn release(self: Box<Self>, closed: &ClosedSession) {
        assert!(closed.child_reaped());
        assert!(closed.outputs_joined());
        assert!(closed.coordinator_joined());
        let witness = self.witness.lock().unwrap();
        assert_eq!(
            witness
                .as_ref()
                .expect("Descendant observation armed")
                .state(),
            WAIT_OBJECT_0
        );
        self.state.store(0, Ordering::Release);
    }
}

async fn observe_id(ready: &Path) -> u32 {
    let stop = Instant::now() + Duration::from_secs(6);
    loop {
        if let Ok(text) = fs::read_to_string(ready) {
            return text.parse().unwrap();
        }
        assert!(
            Instant::now() < stop,
            "The held input fixture did not arm its witness"
        );
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Completion {
    Normal,
    Cancelled,
    Dropped,
}

async fn quarantined_launch_closes_without_a_child(program: &Path, executable_sha256: [u8; 32]) {
    struct Charge(Arc<AtomicUsize>);
    impl SessionCharge for Charge {
        fn mark_uncertain(&mut self) {
            self.0.store(2, Ordering::Release);
        }

        fn release(self: Box<Self>, closed: &ClosedSession) {
            assert!(!closed.child_spawned());
            assert!(!closed.child_reaped());
            assert!(closed.coordinator_joined());
            assert!(closed.namespace_cleaned());
            assert_eq!(self.0.swap(0, Ordering::AcqRel), 1);
        }
    }

    let root = tempfile::tempdir().unwrap();
    let source = root.path().join("quarantined-input");
    let ready = root.path().join("quarantined-ready");
    let release = root.path().join("quarantined-release");
    fs::write(&source, INPUT).unwrap();
    let state = Arc::new(AtomicUsize::new(1));
    let gate = Arc::new(tokio::sync::Mutex::new(()));
    let quarantined = Arc::new(AtomicBool::new(false));
    let admission = gate.lock().await;
    let operation = MediaProcessSession::spawn_seekable(
        fs::File::open(source).unwrap(),
        SeekableInvocationSpec {
            program: program.to_owned(),
            args: vec![
                "held-seekable".into(),
                ready.to_str().unwrap().into(),
                release.to_str().unwrap().into(),
            ],
            executable_sha256,
            profile_id: "windows-held-input-fixture".into(),
            compute: None,
        },
        StdoutMode::Capture { limit: 4096 },
        SessionPolicy::byte_fixture(),
        Box::new(Charge(state.clone())),
        CancellationToken::new(),
    );
    let mut launch = std::pin::pin!(with_owner_launch_admission(
        gate.clone(),
        quarantined.clone(),
        operation,
    ));
    {
        let mut poll = std::task::Context::from_waker(std::task::Waker::noop());
        assert!(std::future::Future::poll(launch.as_mut(), &mut poll).is_pending());
    }
    assert_eq!(session_registry_status().admitted(), 1);
    quarantined.store(true, Ordering::Release);
    drop(admission);
    let failure = launch
        .await
        .err()
        .expect("Quarantined launch must be refused");
    assert_eq!(failure.cause.code, "RESOURCE_LIMIT");
    assert_eq!(failure.cause.message, owner_process_quarantined().message);
    assert!(matches!(failure.settlement, Settlement::Closed(_)));
    assert_eq!(state.load(Ordering::Acquire), 0);
    assert_eq!(session_registry_status().admitted(), 0);
    assert!(!ready.exists());
}

#[cfg(target_arch = "x86_64")]
async fn unreserved_device_closes_without_a_child(program: &Path, executable_sha256: [u8; 32]) {
    struct Charge(Arc<AtomicBool>);
    impl SessionCharge for Charge {
        fn mark_uncertain(&mut self) {
            panic!("A rejected unreserved request cannot retain a child");
        }

        fn release(self: Box<Self>, closed: &ClosedSession) {
            assert!(!closed.child_spawned());
            assert!(!self.0.swap(true, Ordering::AcqRel));
        }
    }

    let root = tempfile::tempdir().unwrap();
    let parent = Arc::new(
        files::DirectoryStamp::capture_resolved(&fs::canonicalize(root.path()).unwrap()).unwrap(),
    );
    let ready = parent.path().join("unreserved-ready");
    let release = parent.path().join("unreserved-release");
    for readback in [false, true] {
        let source = tempfile::tempfile_in(parent.path()).unwrap();
        let spec = SeekableInvocationSpec {
            program: program.to_owned(),
            args: vec![
                "held-seekable".into(),
                ready.to_str().unwrap().into(),
                release.to_str().unwrap().into(),
            ],
            executable_sha256,
            profile_id: "windows-held-input-fixture".into(),
            compute: Some(ComputeEnvironment::nvidia(GPU).unwrap()),
        };
        let released = Arc::new(AtomicBool::new(false));
        let charge = Box::new(Charge(released.clone()));
        let stdout = StdoutMode::Capture { limit: 4096 };
        let policy = SessionPolicy::byte_fixture();
        let cancel = CancellationToken::new();
        let denied = if readback {
            MediaProcessSession::spawn_seekable_readback(
                source,
                vec![parent.clone()],
                spec,
                stdout,
                policy,
                charge,
                cancel,
            )
            .await
        } else {
            MediaProcessSession::spawn_seekable(source, spec, stdout, policy, charge, cancel).await
        };
        let failure = denied
            .err()
            .expect("An unreserved GPU launch must be refused");
        assert_eq!(failure.cause.code, "INVOCATION_DENIED");
        assert!(
            matches!(failure.settlement, Settlement::Closed(ref closed) if !closed.child_spawned())
        );
        assert!(released.load(Ordering::Acquire));
        assert_eq!(session_registry_status().admitted(), 0);
        assert!(!ready.exists());
    }
}

pub(super) async fn cases(program: &Path) {
    let program = files::source_path(program).unwrap();
    let executable_sha256 = Sha256::digest(fs::read(&program).unwrap()).into();
    quarantined_launch_closes_without_a_child(&program, executable_sha256).await;
    #[cfg(target_arch = "x86_64")]
    unreserved_device_closes_without_a_child(&program, executable_sha256).await;
    for (completion, exclusive_snapshot) in [
        (Completion::Normal, false),
        (Completion::Normal, true),
        (Completion::Cancelled, false),
        (Completion::Dropped, false),
    ] {
        let root = tempfile::tempdir().unwrap();
        let root = fs::canonicalize(root.path()).unwrap();
        let path = root.join("held-input");
        let ready = root.join("ready");
        let release = root.join("release");
        let mut source = if exclusive_snapshot {
            let mut snapshot = tempfile::tempfile_in(&root).unwrap();
            snapshot.write_all(INPUT).unwrap();
            snapshot.sync_all().unwrap();
            snapshot
        } else {
            fs::write(&path, INPUT).unwrap();
            fs::OpenOptions::new()
                .read(true)
                .write(true)
                .open(&path)
                .unwrap()
        };
        let mut snapshot_witness = exclusive_snapshot.then(|| source.try_clone().unwrap());
        source.seek(SeekFrom::Start(2)).unwrap();

        let state = Arc::new(AtomicUsize::new(1));
        let witness = Arc::new(Mutex::new(None));
        let mut args = vec![
            "held-seekable".into(),
            ready.to_str().unwrap().into(),
            release.to_str().unwrap().into(),
        ];
        let streamed = Arc::new(Mutex::new(Vec::new()));
        let stdout = if completion == Completion::Normal {
            args.extend(std::iter::repeat_n("reviewed-field".to_owned(), 96));
            StdoutMode::Binary {
                sink: Box::new(StreamedProgress(streamed.clone())),
                byte_limit: 512 * 1024,
            }
        } else {
            StdoutMode::Capture { limit: 4096 }
        };
        let spec = SeekableInvocationSpec {
            program: program.clone(),
            args,
            executable_sha256,
            profile_id: "windows-held-input-fixture".into(),
            compute: None,
        };
        let policy = SessionPolicy::byte_fixture()
            .with_stage_deadline(DeadlinePolicy::Finite { seconds: 12 })
            .unwrap();
        let charge = Box::new(Charge {
            state: state.clone(),
            witness: witness.clone(),
        });
        let cancel = CancellationToken::new();
        let session = if exclusive_snapshot {
            let parent = Arc::new(files::DirectoryStamp::capture_resolved(&root).unwrap());
            MediaProcessSession::spawn_seekable_readback(
                source,
                vec![parent],
                spec,
                stdout,
                policy,
                charge,
                cancel,
            )
            .await
        } else {
            MediaProcessSession::spawn_seekable(source, spec, stdout, policy, charge, cancel).await
        }
        .unwrap_or_else(|failure| panic!("held spawn: {}", failure.cause));

        let process = ProcessWitness::open(observe_id(&ready).await);
        assert_eq!(process.state(), WAIT_TIMEOUT);
        *witness.lock().unwrap() = Some(process);
        assert_eq!(state.load(Ordering::Acquire), 1);
        match completion {
            Completion::Cancelled => {
                let failure = session
                    .cancel_and_finish()
                    .await
                    .err()
                    .expect("Cancellation must not pass");
                assert_eq!(failure.cause.code, "CANCELLED");
                assert!(matches!(failure.settlement, Settlement::Closed(_)));
            }
            Completion::Dropped => {
                drop(session);
                let stop = Instant::now() + Duration::from_secs(6);
                while state.load(Ordering::Acquire) != 0 {
                    reconcile_finished_sessions().unwrap();
                    assert!(
                        Instant::now() < stop,
                        "Dropped session did not settle its owned descendants"
                    );
                    tokio::time::sleep(Duration::from_millis(10)).await;
                }
            }
            Completion::Normal => {
                fs::write(&release, b"").unwrap();
                let report = session
                    .finish()
                    .await
                    .unwrap_or_else(|failure| panic!("held finish: {}", failure.cause));
                let progress = streamed.lock().unwrap();
                let prefix = b"HELD_STDIN none\n";
                assert!(progress.starts_with(prefix));
                let payload = &progress[prefix.len()..];
                assert_eq!(payload.len(), 300 * 1024);
                assert!(payload.iter().all(|byte| *byte == b'p'));
                assert!(report.output.stdout.is_empty());
                assert_eq!(report.closed.stdout_bytes(), progress.len() as u64);
                assert!(
                    report
                        .closed
                        .pumps()
                        .iter()
                        .all(|pump| !pump.endpoint_created())
                );
            }
        }
        assert_eq!(
            witness.lock().unwrap().as_ref().unwrap().state(),
            WAIT_OBJECT_0
        );
        assert_eq!(state.load(Ordering::Acquire), 0);
        assert_eq!(session_registry_status().admitted(), 0);
        if let Some(mut file) = snapshot_witness.take() {
            file.rewind().unwrap();
            let mut actual = Vec::new();
            file.read_to_end(&mut actual).unwrap();
            assert_eq!(actual, INPUT);
        } else {
            assert_eq!(fs::read(&path).unwrap(), INPUT);
        }
    }
}
