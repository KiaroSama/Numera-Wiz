use super::*;

pub(super) fn exercise() {
    use std::sync::atomic::AtomicUsize;
    struct Counts {
        marks: AtomicUsize,
        releases: AtomicUsize,
        drops: AtomicUsize,
    }
    struct Charge {
        counts: Arc<Counts>,
        mark_panics: bool,
        release_panics: bool,
    }
    impl Drop for Charge {
        fn drop(&mut self) {
            self.counts.drops.fetch_add(1, Ordering::AcqRel);
        }
    }
    impl SessionCharge for Charge {
        fn mark_uncertain(&mut self) {
            self.counts.marks.fetch_add(1, Ordering::AcqRel);
            assert!(!self.mark_panics, "finite charge mark unwind");
        }
        fn release(self: Box<Self>, closed: &ClosedSession) {
            assert!(
                closed.coordinator_joined()
                    || (!closed.child_spawned()
                        && closed.pumps().iter().all(|pump| !pump.endpoint_created()))
            );
            self.counts.releases.fetch_add(1, Ordering::AcqRel);
            assert!(!self.release_panics, "finite consuming release unwind");
        }
    }
    struct Gate(Arc<AtomicBool>);
    impl Drop for Gate {
        fn drop(&mut self) {
            self.0.store(true, Ordering::Release);
        }
    }
    let root = tempfile::tempdir().unwrap();
    let path = std::fs::canonicalize(root.path()).unwrap();
    let parent = crate::security::private_directory(&path.join("callbacks")).unwrap();
    let inputs = || {
        std::array::from_fn(|id| {
            let source = path.join(format!("callback-{id}"));
            std::fs::write(&source, [id as u8]).unwrap();
            ByteInput::new(
                RelayInputId(id as u8),
                SourceStamp::capture_resolved(&source).unwrap(),
                1,
                Sha256::digest([id as u8]).into(),
            )
            .unwrap()
        })
    };
    let counts = || {
        Arc::new(Counts {
            marks: AtomicUsize::new(0),
            releases: AtomicUsize::new(0),
            drops: AtomicUsize::new(0),
        })
    };
    let rejected = counts();
    let failure = admit_started(
        inputs(),
        DirectoryStamp::capture_resolved(&parent).unwrap(),
        SessionPolicy::byte_fixture(),
        Box::new(Charge {
            counts: rejected.clone(),
            mark_panics: false,
            release_panics: true,
        }),
        CancellationToken::new(),
        |_| Err(std::io::Error::other("finite callback start rejection")),
    );
    assert!(
        matches!(failure, Err(SessionFailure { cause, settlement: Settlement::Closed(_) }) if cause.code == "SESSION_CHARGE_CALLBACK_FAILED")
    );
    assert_eq!(rejected.releases.load(Ordering::Acquire), 1);
    assert_eq!(rejected.drops.load(Ordering::Acquire), 1);
    assert_eq!(status().admitted(), 0);
    let mut owners = Vec::new();
    for panics in [true, false] {
        let count = counts();
        let gate = Gate(Arc::new(AtomicBool::new(false)));
        let worker_gate = gate.0.clone();
        let (ready, prepared) = std::sync::mpsc::channel();
        let client = admit_started(
            inputs(),
            DirectoryStamp::capture_resolved(&parent).unwrap(),
            SessionPolicy::byte_fixture(),
            Box::new(Charge {
                counts: count.clone(),
                mark_panics: panics,
                release_panics: panics,
            }),
            CancellationToken::new(),
            move |shared| {
                std::thread::Builder::new()
                    .stack_size(2 * 1024 * 1024)
                    .spawn(move || {
                        while !shared.registered.load(Ordering::Acquire) {
                            std::thread::yield_now();
                        }
                        drop(lock(&shared.mailbox).preparation.take());
                        ready.send(()).unwrap();
                        let stop = Instant::now() + Duration::from_secs(2);
                        while !worker_gate.load(Ordering::Acquire) && Instant::now() < stop {
                            std::thread::sleep(Duration::from_millis(1));
                        }
                        CoordinatorDone {
                            output: Err(error("CANCELLED", "Finite callback ownership fixture")),
                            pumps: [
                                PumpReceipt::not_created(RelayInputId(0)),
                                PumpReceipt::not_created(RelayInputId(1)),
                            ],
                            child_spawned: false,
                            child_reaped: false,
                            outputs_joined: false,
                            #[cfg(all(windows, target_arch = "x86_64"))]
                            failed_before_output_dispatch: false,
                            namespace_cleaned: true,
                        }
                    })
            },
        )
        .unwrap_or_else(|failure| panic!("{}", failure.cause));
        prepared.recv_timeout(Duration::from_secs(2)).unwrap();
        owners.push((client, count, gate));
    }
    let (mut first, count, gate) = owners.remove(0);
    for _ in 0..2 {
        let Err(failure) = first.finish_at_cleanup_deadline() else {
            panic!("An active coordinator still owns the session");
        };
        assert_eq!(failure.cause.code, "SESSION_CHARGE_CALLBACK_FAILED");
        assert!(matches!(failure.settlement, Settlement::Retained(id) if id == first.shared.id));
    }
    assert_eq!(count.marks.load(Ordering::Acquire), 1);
    assert_eq!(count.drops.load(Ordering::Acquire), 0);
    assert_eq!(status().admitted(), 2);
    assert_eq!(reconcile().unwrap(), 0);
    // The timeout caller first saw no result; the registry joins the same
    // coordinator before that caller reaches the deadline decision.
    let mailbox = lock(&first.shared.mailbox);
    assert!(mailbox.finished.is_none());
    gate.0.store(true, Ordering::Release);
    let stop = Instant::now() + Duration::from_secs(3);
    let joiner = std::thread::spawn(move || {
        loop {
            let count = reconcile().unwrap();
            if count != 0 || Instant::now() >= stop {
                return count;
            }
            std::thread::sleep(Duration::from_millis(1));
        }
    });
    // The reconciler keeps the retired slot and its mailbox publication in
    // one registry transition, even if a reader currently holds this mailbox.
    let ordered_retirement = loop {
        if count.drops.load(Ordering::Acquire) == 1 && registry().try_lock().is_err() {
            break true;
        }
        if Instant::now() >= stop {
            break false;
        }
        std::thread::sleep(Duration::from_millis(1));
    };
    drop(mailbox);
    assert_eq!(joiner.join().unwrap(), 1);
    let first_slot_removed = status().admitted() == 1;
    let first_result = first.finish_at_cleanup_deadline();
    // Release the sibling gate before inspecting the first result; an assertion
    // failure cannot strand its finite actual thread or charge.
    let (second, sibling_count, sibling_gate) = owners.remove(0);
    let sibling_untouched = sibling_count.releases.load(Ordering::Acquire) == 0
        && sibling_count.marks.load(Ordering::Acquire) == 0;
    sibling_gate.0.store(true, Ordering::Release);
    while sibling_count.drops.load(Ordering::Acquire) == 0 && Instant::now() < stop {
        reconcile().unwrap();
        std::thread::sleep(Duration::from_millis(1));
    }
    assert!(ordered_retirement);
    assert!(first_slot_removed);
    assert!(
        matches!(first_result, Err(SessionFailure { cause, settlement: Settlement::Closed(closed) })
            if cause.code == "SESSION_CHARGE_CALLBACK_FAILED"
                && closed.id() == first.shared.id
                && closed.coordinator_joined())
    );
    assert!(!first.armed);
    assert_eq!(count.releases.load(Ordering::Acquire), 1);
    assert_eq!(count.drops.load(Ordering::Acquire), 1);
    assert!(sibling_untouched);
    assert_eq!(sibling_count.releases.load(Ordering::Acquire), 1);
    assert_eq!(sibling_count.drops.load(Ordering::Acquire), 1);
    assert_eq!(status().admitted(), 0);
    assert!(matches!(second.finish_at_preparation_deadline(),
            SessionFailure { cause, settlement: Settlement::Closed(closed) }
            if cause.code == "CANCELLED"
                && cause.message == "Finite callback ownership fixture"
                && closed.id() == second.shared.id
                && closed.coordinator_joined()));
    drop((first, second));
}
