//! Exercise process capacity while Windows holds the original reservation marker.
use super::*;
use crate::claims::NvidiaReservation;
use tokio::sync::{OwnedSemaphorePermit, Semaphore};
use windows_sys::Win32::{
    Foundation::ERROR_SHARING_VIOLATION,
    Storage::FileSystem::{DELETE, FILE_GENERIC_READ},
};

struct ProcessPermit {
    permit: Option<OwnedSemaphorePermit>,
    uncertain: bool,
    expected_closure: ExpectedClosure,
    released: Arc<AtomicU64>,
}

enum ExpectedClosure {
    Unsubmitted,
    JoinedEmpty,
    JoinedChild,
}

impl SessionCharge for ProcessPermit {
    fn mark_uncertain(&mut self) {
        self.uncertain = true;
    }

    fn release(mut self: Box<Self>, closed: &ClosedSession) {
        match self.expected_closure {
            ExpectedClosure::Unsubmitted => {
                assert_eq!(closed.id().get(), 0);
                assert!(!closed.child_spawned() && !closed.coordinator_joined());
            }
            ExpectedClosure::JoinedEmpty => {
                assert!(!closed.child_spawned() && closed.namespace_cleaned());
                assert!(closed.coordinator_joined());
            }
            ExpectedClosure::JoinedChild => assert!(closed.native_child_settled()),
        }
        self.uncertain = false;
        self.released.store(closed.id().get(), Ordering::Release);
    }
}

impl Drop for ProcessPermit {
    fn drop(&mut self) {
        if self.uncertain
            && let Some(permit) = self.permit.take()
        {
            permit.forget();
        }
    }
}

enum Proof {
    Complete,
    Incomplete,
}

async fn fixture_child(
    binary: &Path,
    executable_sha256: [u8; 32],
    cancel: &CancellationToken,
) -> ClosedSession {
    let session = MediaProcessSession::spawn_native(
        None,
        SeekableInvocationSpec {
            program: binary.to_owned(),
            args: vec!["--list".into()],
            executable_sha256,
            profile_id: "nvidia-system-device-query-fixture".into(),
            compute: None,
        },
        StdoutMode::Capture { limit: 64 * 1024 },
        SessionPolicy::byte_fixture(),
        Box::new(QueryCharge),
        cancel.child_token(),
        false,
    )
    .await
    .unwrap_or_else(|failure| panic!("{}", failure.cause));
    let settled = session
        .finish()
        .await
        .unwrap_or_else(|failure| panic!("{}", failure.cause));
    assert_eq!(settled.output.exit_code, Some(0));
    assert!(String::from_utf8_lossy(&settled.output.stdout).contains("test"));
    assert!(settled.closed.native_child_settled());
    settled.closed
}

fn delayed_marker_case(
    runtime: &tokio::runtime::Runtime,
    directory: &Path,
    acquire: &impl Fn(&Path) -> Result<NvidiaReservation>,
    closed: ClosedSession,
    blocked: bool,
) {
    let reservation = acquire(directory).unwrap();
    let marker = directory.join("nvidia-device-v1.active");
    let original = std::fs::read(&marker).unwrap();
    let deny_delete = blocked.then(|| {
        OpenOptions::new()
            .read(true)
            .share_mode(FILE_SHARE_READ)
            .open(&marker)
            .unwrap()
    });
    let observer = Arc::new(launch_admission::NvidiaLateSettlement::default());
    let admission = launch_admission::OwnerLaunchAdmission::with_cold_recovery(
        Arc::new(tokio::sync::Mutex::new(())),
        Arc::new(AtomicBool::new(false)),
        Arc::new(AtomicBool::new(true)),
    )
    .with_nvidia_late_settlement(observer.clone());
    let (continue_cleanup, gate) = std::sync::mpsc::channel();
    let (cleanup_started, entered) = std::sync::mpsc::channel();
    let failure = runtime
        .block_on(admission.scope(nvidia_settlement::settle_marker(
            reservation,
            Duration::from_millis(40),
            true,
            move |reservation| {
                gate.recv_timeout(Duration::from_secs(4)).unwrap();
                cleanup_started.send(()).unwrap();
                reservation.release(&closed).map(drop)
            },
        )))
        .unwrap_err();
    assert_eq!(failure.code, "SESSION_SETTLEMENT_UNCERTAIN");
    assert!(observer.has_retained());
    assert_eq!(std::fs::read(&marker).unwrap(), original);
    assert_eq!(
        acquire(directory).map(drop).unwrap_err().code,
        "GPU_DEVICE_BUSY"
    );
    continue_cleanup.send(()).unwrap();
    entered.recv_timeout(Duration::from_secs(3)).unwrap();
    if blocked {
        assert_marker_proof_pending(runtime, &observer);
        assert_eq!(std::fs::read(&marker).unwrap(), original);
        finish_deferred_marker(directory, &marker, acquire, deny_delete);
    }
    assert!(runtime.block_on(observer.wait()).unwrap());
    assert!(!marker.exists());
    assert!(acquire(directory).is_ok());
}

impl MediaProcessSession {
    pub(crate) fn reservation_query_cleanup_cases(
        root: &Path,
        acquire: impl Fn(&Path) -> Result<NvidiaReservation>,
        cancel: &CancellationToken,
    ) {
        let binary = std::fs::canonicalize(std::env::current_exe().unwrap()).unwrap();
        let identity = crate::files::identity(&binary, cancel).unwrap();
        let mut executable_sha256 = [0; 32];
        hex::decode_to_slice(identity.sha256, &mut executable_sha256).unwrap();
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        for (name, proof) in [
            ("complete-query", Proof::Complete),
            ("incomplete-query", Proof::Incomplete),
        ] {
            let directory = crate::security::private_directory(&root.join(name)).unwrap();
            let reservation = acquire(&directory).unwrap();
            let marker = directory.join("nvidia-device-v1.active");
            let original = std::fs::read(&marker).unwrap();
            let deny_delete = OpenOptions::new()
                .read(true)
                .share_mode(FILE_SHARE_READ)
                .open(&marker)
                .unwrap();
            let delete_error = OpenOptions::new()
                .access_mode(DELETE | FILE_GENERIC_READ)
                .share_mode(FILE_SHARE_READ)
                .open(&marker)
                .unwrap_err();
            assert_eq!(
                delete_error.raw_os_error(),
                Some(ERROR_SHARING_VIOLATION as i32)
            );
            let pool = Arc::new(Semaphore::new(1));
            let permit = ProcessPermit {
                permit: Some(pool.clone().try_acquire_owned().unwrap()),
                uncertain: false,
                expected_closure: ExpectedClosure::JoinedChild,
                released: Arc::default(),
            };
            let mut closed = runtime.block_on(fixture_child(&binary, executable_sha256, cancel));
            assert_eq!(pool.available_permits(), 0);
            let complete = matches!(proof, Proof::Complete);
            let settlement = match proof {
                Proof::Complete => Settlement::Closed(closed),
                Proof::Incomplete => {
                    closed.facts.outputs_joined = false;
                    Settlement::Closed(closed)
                }
            };
            let outcome = runtime.block_on(abandon_before_run::<()>(
                reservation,
                Box::new(permit),
                SessionPolicy::byte_fixture(),
                SessionFailure {
                    cause: error(
                        "GPU_DEVICE_CHANGED",
                        "The fixture changed the device driver",
                    ),
                    settlement,
                },
            ));
            let error = outcome.unwrap_err();
            assert_eq!(error.code, "GPU_RESERVATION_UNCERTAIN");
            assert!(nw_domain::execution::process_lifetime_uncertain(&error));
            assert_eq!(pool.available_permits(), usize::from(complete));
            assert_eq!(std::fs::read(&marker).unwrap(), original);
            if complete {
                finish_deferred_marker(&directory, &marker, &acquire, Some(deny_delete));
            } else {
                drop(deny_delete);
                assert_eq!(
                    acquire(&directory).map(drop).unwrap_err().code,
                    "GPU_RESERVATION_UNCERTAIN"
                );
            }
        }
        for (name, blocked) in [("unsubmitted-query", false), ("unsubmitted-marker", true)] {
            let unsubmitted = crate::security::private_directory(&root.join(name)).unwrap();
            dropped_preparation_case(&runtime, &unsubmitted, &acquire, blocked);
        }
        for (name, blocked) in [
            ("late-marker-removed", false),
            ("late-marker-blocked", true),
        ] {
            let directory = crate::security::private_directory(&root.join(name)).unwrap();
            let closed = runtime.block_on(fixture_child(&binary, executable_sha256, cancel));
            delayed_marker_case(&runtime, &directory, &acquire, closed, blocked);
        }
        drop(runtime);
        for (name, query, blocked) in [
            ("retained-media", false, false),
            ("retained-query", true, false),
            ("retained-marker", true, true),
        ] {
            let directory = crate::security::private_directory(&root.join(name)).unwrap();
            retained_case(
                &binary,
                executable_sha256,
                &directory,
                &acquire,
                cancel,
                query,
                blocked,
            );
        }
    }
}

fn dropped_preparation_case(
    runtime: &tokio::runtime::Runtime,
    directory: &Path,
    acquire: &impl Fn(&Path) -> Result<NvidiaReservation>,
    blocked: bool,
) {
    let reservation = acquire(directory).unwrap();
    let marker = directory.join("nvidia-device-v1.active");
    let original = std::fs::read(&marker).unwrap();
    let deny_delete = blocked.then(|| deny_marker_delete(&marker));
    let pool = Arc::new(Semaphore::new(1));
    let released = Arc::new(AtomicU64::new(u64::MAX));
    let charge = Box::new(ProcessPermit {
        permit: Some(pool.clone().try_acquire_owned().unwrap()),
        uncertain: false,
        expected_closure: ExpectedClosure::Unsubmitted,
        released: released.clone(),
    });
    let mut caller = Box::pin(prepare_reserved_custody(
        (reservation, charge),
        std::future::pending::<()>(),
    ));
    runtime.block_on(async {
        tokio::select! {
            biased;
            _ = &mut caller => panic!("The unsubmitted fixture cannot finish preparation"),
            () = std::future::ready(()) => {}
        }
    });
    assert_eq!(std::fs::read(&marker).unwrap(), original);
    assert_eq!(pool.available_permits(), 0);
    assert_eq!(released.load(Ordering::Acquire), u64::MAX);
    drop(caller);
    let deadline = Instant::now() + Duration::from_secs(5);
    while ((!blocked && marker.exists()) || pool.available_permits() != 1)
        && Instant::now() < deadline
    {
        std::thread::sleep(Duration::from_millis(10));
    }
    assert_eq!(pool.available_permits(), 1);
    assert_eq!(released.load(Ordering::Acquire), 0);
    if blocked {
        assert_eq!(std::fs::read(&marker).unwrap(), original);
        finish_deferred_marker(directory, &marker, acquire, deny_delete);
    } else {
        assert!(!marker.exists());
    }
}

fn assert_marker_proof_pending(
    runtime: &tokio::runtime::Runtime,
    proof: &launch_admission::NvidiaLateSettlement,
) {
    assert!(
        runtime
            .block_on(async {
                tokio::time::timeout(
                    Duration::from_millis(200),
                    proof.wait_for_retained_outcome(),
                )
                .await
            })
            .is_err(),
        "A real sharing blocker must retain the exact native closure proof"
    );
}

fn finish_deferred_marker(
    directory: &Path,
    marker: &Path,
    acquire: &impl Fn(&Path) -> Result<NvidiaReservation>,
    obstructing_reader: Option<File>,
) {
    let obstructing_reader = obstructing_reader.expect("Expected a real deny-delete handle");
    assert_eq!(
        acquire(directory).map(drop).unwrap_err().code,
        "GPU_DEVICE_BUSY"
    );
    drop(obstructing_reader);
    let stop = Instant::now() + Duration::from_secs(5);
    loop {
        match acquire(directory) {
            Ok(claim) => {
                claim.discard_unsubmitted().unwrap();
                break;
            }
            Err(error) if error.code == "GPU_DEVICE_BUSY" && Instant::now() < stop => {
                std::thread::sleep(Duration::from_millis(10));
            }
            Err(error) => panic!("The verified deferred marker did not settle: {error}"),
        }
    }
    assert!(!marker.exists());
}

fn deny_marker_delete(marker: &Path) -> File {
    OpenOptions::new()
        .read(true)
        .share_mode(FILE_SHARE_READ)
        .open(marker)
        .unwrap()
}

struct OpenOnDrop(Arc<NativeFixtureGate>);

impl Drop for OpenOnDrop {
    fn drop(&mut self) {
        self.0.open.store(true, Ordering::Release);
    }
}

fn retained_case(
    binary: &Path,
    executable_sha256: [u8; 32],
    directory: &Path,
    acquire: &impl Fn(&Path) -> Result<NvidiaReservation>,
    cancel: &CancellationToken,
    query: bool,
    blocked: bool,
) {
    let reservation = acquire(directory).unwrap();
    let marker = directory.join("nvidia-device-v1.active");
    let original = std::fs::read(&marker).unwrap();
    let deny_delete = blocked.then(|| deny_marker_delete(&marker));
    let gate = OpenOnDrop(Arc::default());
    let pool = Arc::new(Semaphore::new(1));
    let released = Arc::new(AtomicU64::new(0));
    let charge = Box::new(ProcessPermit {
        permit: Some(pool.clone().try_acquire_owned().unwrap()),
        uncertain: false,
        expected_closure: if query {
            ExpectedClosure::JoinedChild
        } else {
            ExpectedClosure::JoinedEmpty
        },
        released: released.clone(),
    });
    let mut preparation = native_preparation(
        None,
        SeekableInvocationSpec {
            program: binary.to_owned(),
            args: vec!["--list".into()],
            executable_sha256,
            profile_id: "nvidia-retained-session-fixture".into(),
            compute: None,
        },
        StdoutMode::Capture { limit: 64 * 1024 },
        false,
    );
    if query {
        preparation.fixture.after_spawn = Some(gate.0.clone());
    } else {
        preparation.fixture.before_spawn = Some(gate.0.clone());
    }
    let policy = SessionPolicy::byte_fixture()
        .with_stage_deadline(DeadlinePolicy::Finite { seconds: 1 })
        .unwrap();
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    let proof = Arc::new(launch_admission::NvidiaLateSettlement::default());
    let admission = launch_admission::OwnerLaunchAdmission::with_cold_recovery(
        Arc::new(tokio::sync::Mutex::new(())),
        Arc::new(AtomicBool::new(false)),
        Arc::new(AtomicBool::new(true)),
    )
    .with_nvidia_late_settlement(proof.clone());
    let failure = runtime.block_on(admission.scope(async {
        if query {
            MediaProcessSession::run_reserved_observation(
                preparation,
                policy,
                reservation,
                charge,
                cancel.child_token(),
                |_| panic!("The late query cannot advance to media"),
            )
            .await
            .map(drop)
            .expect_err("An unresolved actual query cannot succeed")
        } else {
            MediaProcessSession::run_nvidia_preparation(
                preparation,
                policy,
                reservation,
                charge,
                cancel.child_token(),
                None,
            )
            .await
            .map(drop)
            .expect_err("Unresolved actual media preparation cannot succeed")
        }
    }));
    assert_eq!(failure.code, "SESSION_SETTLEMENT_UNCERTAIN");
    assert!(proof.has_retained());
    if !query {
        // The pre-spawn phase reached its own preparation deadline while the
        // coordinator still holds the gate. Only this observer should expire.
        let started = Instant::now();
        let settled = runtime
            .block_on(async { tokio::time::timeout(Duration::from_secs(4), proof.wait()).await })
            .expect("The actual late NVIDIA observer must return within its cleanup interval");
        assert!(!settled.unwrap());
        assert!(started.elapsed() >= policy.cleanup_deadline());
    }
    let session = gate.0.id.load(Ordering::Acquire);
    assert_ne!(
        session, 0,
        "The expected coordinator phase was never reached"
    );
    assert_eq!(released.load(Ordering::Acquire), 0);
    assert_eq!(pool.available_permits(), 0);
    assert_eq!(std::fs::read(&marker).unwrap(), original);
    assert_eq!(
        acquire(directory).map(drop).unwrap_err().code,
        "GPU_DEVICE_BUSY"
    );
    drop(runtime);
    drop(gate);
    let stop = Instant::now() + Duration::from_secs(5);
    while (pool.available_permits() != 1 || (!blocked && marker.exists())) && Instant::now() < stop
    {
        std::thread::sleep(Duration::from_millis(10));
    }
    assert_eq!(released.load(Ordering::Acquire), session);
    assert_eq!(pool.available_permits(), 1);
    let reader = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    if blocked {
        assert_marker_proof_pending(&reader, &proof);
        assert_eq!(std::fs::read(&marker).unwrap(), original);
        finish_deferred_marker(directory, &marker, acquire, deny_delete);
    }
    assert!(reader.block_on(proof.wait()).unwrap());
    assert!(!marker.exists());
    loop {
        match acquire(directory) {
            Ok(recovered) => {
                drop(recovered);
                break;
            }
            Err(error) if error.code == "GPU_DEVICE_BUSY" && Instant::now() < stop => {
                std::thread::sleep(Duration::from_millis(10));
            }
            Err(error) => panic!("The original reservation did not release: {error}"),
        }
    }
}
