//! Rotation and owner log handoff fixtures.
use super::*;

pub(super) fn owned_rotation_keeps_unowned_collision() {
    let root = tempfile::tempdir().unwrap();
    let mut writer = Rotation::open(&root.path().join("logs")).unwrap();
    for ordinal in 0..6 {
        writer
            .append(format!("{{\"ordinal\":{ordinal}}}\n").as_bytes())
            .unwrap();
        writer.rotate().unwrap();
    }
    assert_eq!(
        fs::read_dir(&writer.root)
            .unwrap()
            .filter_map(|entry| entry.ok())
            .filter(|entry| entry
                .path()
                .extension()
                .is_some_and(|extension| extension == "jsonl"))
            .count(),
        FILE_COUNT
    );
    for slot in 0..FILE_COUNT {
        let bytes = security::read_private(&writer.path(slot), FILE_LIMIT).unwrap();
        for row in bytes
            .split(|byte| *byte == b'\n')
            .filter(|row| !row.is_empty())
        {
            decode_json(row).unwrap();
        }
    }
    let retained = writer.path(FILE_COUNT - 1);
    fs::write(
        &retained,
        b"User data at a reserved name must not be discarded",
    )
    .unwrap();
    assert_eq!(writer.rotate().unwrap_err().code, "LOG_FILE_UNOWNED");
    assert_eq!(
        fs::read(&retained).unwrap(),
        b"User data at a reserved name must not be discarded"
    );

    owner_log_handoff_cases();
}

pub(super) fn interrupted_tail_is_archived() {
    let root = tempfile::tempdir().unwrap();
    let selected = root.path().join("logs");
    let mut writer = Rotation::open(&selected).unwrap();
    writer.append(b"{\"interrupted\":").unwrap();
    assert!(writer.flush());
    drop(writer);
    let writer = Rotation::open(&selected).unwrap();
    assert!(
        fs::read(writer.path(1))
            .unwrap()
            .ends_with(b"{\"interrupted\":")
    );
    let active = fs::read(writer.path(0)).unwrap();
    assert!(active.ends_with(b"\n"));
    decode_json(&active).unwrap();
}

pub(super) fn interrupted_link_rotation_recovers() {
    let root = tempfile::tempdir().unwrap();
    let selected = root.path().join("logs");
    let mut writer = Rotation::open(&selected).unwrap();
    writer
        .append(b"{\"message\":\"retained diagnostic\"}\n")
        .unwrap();
    assert!(writer.flush());
    fs::hard_link(writer.path(0), writer.path(1)).unwrap();
    drop(writer);
    let mut writer = Rotation::open(&selected).unwrap();
    assert!(!writer.path(1).exists());
    assert!(
        String::from_utf8(fs::read(writer.path(0)).unwrap())
            .unwrap()
            .contains("retained diagnostic")
    );
    writer.rotate().unwrap();
    assert!(writer.path(1).exists());
}

struct TestFence {
    state: Option<RootLock>,
    logs: PathBuf,
    observed: mpsc::Sender<bool>,
}
impl Drop for TestFence {
    fn drop(&mut self) {
        // Observe the real log lease before releasing our real state lease.
        let log_was_released = RootLock::acquire(&self.logs).is_ok();
        drop(self.state.take());
        let _ = self.observed.send(log_was_released);
    }
}
struct WorkerGate(Option<mpsc::Sender<()>>);
impl WorkerGate {
    fn release(&mut self) {
        if let Some(sender) = self.0.take() {
            let _ = sender.send(());
        }
    }
}
impl Drop for WorkerGate {
    fn drop(&mut self) {
        self.release();
    }
}
fn local_worker(rotation: Rotation, unwind: bool) -> (Arc<Control>, WorkerGate) {
    let (worker, receiver) = Worker::prepare(rotation);
    let control = worker.control.clone();
    let (release, gate) = mpsc::channel();
    std::thread::Builder::new()
        .name("numera-local-log-writer".into())
        .spawn(move || {
            let worker = worker;
            gate.recv_timeout(Duration::from_secs(5))
                .expect("Local worker gate watchdog");
            assert!(!unwind, "Controlled local worker unwind");
            worker.run(receiver);
        })
        .unwrap();
    (control, WorkerGate(Some(release)))
}
fn test_fence(root: &Path) -> (TestFence, mpsc::Receiver<bool>) {
    let state = security::private_directory(&root.join("state")).unwrap();
    let (observed, receiver) = mpsc::channel();
    (
        TestFence {
            state: Some(RootLock::acquire(&state).unwrap()),
            logs: root.join("logs"),
            observed,
        },
        receiver,
    )
}
fn assert_busy(path: &Path) {
    match RootLock::acquire(path) {
        Ok(_) => panic!("A local ownership fence was released too early"),
        Err(error) => assert_eq!(error.code, "OWNER_BUSY"),
    }
}
fn assert_ordered_release(root: &Path, observed: mpsc::Receiver<bool>) {
    assert!(observed.recv_timeout(Duration::from_secs(5)).unwrap());
    drop(RootLock::acquire(&root.join("logs")).unwrap());
    drop(RootLock::acquire(&root.join("state")).unwrap());
}
fn owner_log_handoff_cases() {
    // Local instances use the production worker/control, with no ACTIVE reset.
    let root = tempfile::tempdir().unwrap();
    let rotation = Rotation::open(&root.path().join("logs")).unwrap();
    let before = fs::read(rotation.path(0)).unwrap();
    let (control, mut gate) = local_worker(rotation, false);
    let (scope, binding) = control.owner_scope().unwrap();
    let (fence, observed) = test_fence(root.path());
    assert!(binding.bind_keepalive(fence));
    let record = b"{\"message\":\"before flush\"}\n";
    assert!(control.admit(Packet::Record(record.to_vec())));
    gate.release();
    assert!(control.flush());
    assert_busy(&root.path().join("logs"));
    assert_busy(&root.path().join("state"));
    let mut expected = before;
    expected.extend_from_slice(record);
    assert!(
        fs::read(root.path().join("logs/owner.jsonl")).unwrap() == expected,
        "Admitted local log bytes must be retained exactly"
    );
    let closed = scope.finish();
    assert!(closed.is_clean());
    assert_ordered_release(root.path(), observed);
    assert_eq!(scope.finish(), closed);
    assert!(!control.admit(Packet::Record(b"after close\n".to_vec())));

    let root = tempfile::tempdir().unwrap();
    let rotation = Rotation::open(&root.path().join("logs")).unwrap();
    let mut expected = fs::read(rotation.path(0)).unwrap();
    let (control, mut gate) = local_worker(rotation, false);
    let (scope, binding) = control.owner_scope().unwrap();
    let (fence, observed) = test_fence(root.path());
    assert!(binding.bind_keepalive(fence));
    for ordinal in 0..QUEUE_LIMIT {
        let bytes = format!("{{\"queued\":{ordinal}}}\n").into_bytes();
        expected.extend_from_slice(&bytes);
        assert!(control.admit(Packet::Record(bytes)));
    }
    assert!(!control.admit(Packet::Record(b"queue overflow\n".to_vec())));
    let deadline = control.begin_close();
    assert_eq!(control.begin_close(), deadline);
    assert!(
        !control
            .wait_until(std::time::Instant::now())
            .resources_closed
    );
    assert_busy(&root.path().join("logs"));
    assert_busy(&root.path().join("state"));
    assert!(!control.admit(Packet::Record(b"closed admission\n".to_vec())));
    gate.release();
    let closed = scope.finish();
    assert!(closed.is_clean());
    assert_eq!(control.begin_close(), deadline);
    assert!(control.flush());
    assert_eq!(control.begin_close(), deadline);
    assert!(
        fs::read(root.path().join("logs/owner.jsonl")).unwrap() == expected,
        "A full queue must drain its exact admitted bytes"
    );
    assert_ordered_release(root.path(), observed);

    // Early caller Drop must close admission without releasing the service
    // fence. A late token must also store it while Rotation remains alive.
    for bind_before_close in [true, false] {
        let root = tempfile::tempdir().unwrap();
        let rotation = Rotation::open(&root.path().join("logs")).unwrap();
        let (control, mut gate) = local_worker(rotation, false);
        let (scope, binding) = control.owner_scope().unwrap();
        let mut binding = Some(binding);
        let (fence, observed) = test_fence(root.path());
        let mut fence = Some(fence);
        if bind_before_close {
            assert!(
                binding
                    .take()
                    .unwrap()
                    .bind_keepalive(fence.take().unwrap())
            );
        }
        drop(scope);
        if !bind_before_close {
            assert!(
                !binding
                    .take()
                    .unwrap()
                    .bind_keepalive(fence.take().unwrap())
            );
        }
        assert_busy(&root.path().join("logs"));
        assert_busy(&root.path().join("state"));
        assert!(!control.admit(Packet::Record(b"after caller Drop\n".to_vec())));
        gate.release();
        let closed = control.wait_until(control.begin_close());
        assert!(closed.is_clean());
        assert_ordered_release(root.path(), observed);
    }

    // Binding races only with close, never with a second authority slot.
    let root = tempfile::tempdir().unwrap();
    let rotation = Rotation::open(&root.path().join("logs")).unwrap();
    let (control, mut gate) = local_worker(rotation, false);
    let (scope, binding) = control.owner_scope().unwrap();
    let (fence, observed) = test_fence(root.path());
    let closer = control.clone();
    let (sent, completed) = mpsc::channel();
    std::thread::spawn(move || {
        let deadline = closer.begin_close();
        let _ = sent.send(deadline);
    });
    let _was_open = binding.bind_keepalive(fence);
    let deadline = completed.recv_timeout(Duration::from_secs(5)).unwrap();
    assert!(
        control.owner_scope().is_err(),
        "Only one binding token may exist"
    );
    assert_busy(&root.path().join("logs"));
    assert_busy(&root.path().join("state"));
    gate.release();
    assert!(scope.finish().is_clean());
    assert_eq!(control.begin_close(), deadline);
    assert_ordered_release(root.path(), observed);

    // Real rotation failure preserves the unowned collision and releases in order.
    for bind_before_exit in [true, false] {
        let root = tempfile::tempdir().unwrap();
        let mut rotation = Rotation::open(&root.path().join("logs")).unwrap();
        let record = vec![b'x'; RECORD_LIMIT];
        for _ in 0..(FILE_LIMIT as usize / RECORD_LIMIT - 1) {
            rotation.append(&record).unwrap();
        }
        let retained = rotation.path(1);
        let unowned = b"Unowned archive must survive worker failure";
        fs::write(&retained, unowned).unwrap();
        let before = fs::read(rotation.path(0)).unwrap();
        let (control, mut gate) = local_worker(rotation, false);
        let (scope, binding) = control.owner_scope().unwrap();
        let mut binding = Some(binding);
        let (fence, observed) = test_fence(root.path());
        let mut fence = Some(fence);
        if bind_before_exit {
            assert!(
                binding
                    .take()
                    .unwrap()
                    .bind_keepalive(fence.take().unwrap())
            );
        }
        assert!(control.admit(Packet::Record(record)));
        gate.release();
        let closed = scope.finish();
        assert!(closed.resources_closed && !closed.writer_healthy);
        if !bind_before_exit {
            assert!(
                !binding
                    .take()
                    .unwrap()
                    .bind_keepalive(fence.take().unwrap())
            );
        }
        assert_ordered_release(root.path(), observed);
        assert_eq!(fs::read(&retained).unwrap(), unowned);
        assert!(
            fs::read(root.path().join("logs/owner.jsonl")).unwrap() == before,
            "Failed append must preserve prior local log bytes"
        );
        assert_eq!(control.counters.failed.load(Ordering::Acquire), 1);
        assert!(!control.flush());
    }

    // Unwinding uses the same owned finalizer, even after the caller has gone.
    let root = tempfile::tempdir().unwrap();
    let rotation = Rotation::open(&root.path().join("logs")).unwrap();
    let (control, mut gate) = local_worker(rotation, true);
    let (scope, binding) = control.owner_scope().unwrap();
    let (fence, observed) = test_fence(root.path());
    assert!(binding.bind_keepalive(fence));
    drop(scope);
    gate.release();
    let closed = control.wait_until(control.begin_close());
    assert!(closed.resources_closed && !closed.writer_healthy);
    assert_ordered_release(root.path(), observed);
}
