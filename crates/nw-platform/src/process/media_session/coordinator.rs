//! Drive owned processes and join native output before releasing the session.
use super::*;

type OutputTask = tokio::task::JoinHandle<Result<(Vec<u8>, u64)>>;
pub(super) struct CoordinatorState {
    executable: Option<SourceStamp>,
    #[cfg(windows)]
    pub(super) held: Option<held::Input>,
    #[cfg(all(windows, target_arch = "x86_64", feature = "wddm-preflight"))]
    pub(super) wddm: Option<held::probe::Observer>,
    relays: Option<OwnedInputRelaySet>,
    child: Option<OwnedChild>,
    stdout: Option<OutputTask>,
    stderr: Option<OutputTask>,
    out: Option<(Vec<u8>, u64)>,
    err: Option<(Vec<u8>, u64)>,
    exit: Option<std::process::ExitStatus>,
    spawned: bool,
    #[cfg(all(windows, target_arch = "x86_64"))]
    output_dispatch_started: bool,
    stdout_started: bool,
    stderr_started: bool,
}
pub(super) struct CoordinatorDone {
    pub(super) output: Result<RunOutput>,
    pub(super) pumps: [PumpReceipt; 2],
    pub(super) child_spawned: bool,
    pub(super) child_reaped: bool,
    pub(super) outputs_joined: bool,
    #[cfg(all(windows, target_arch = "x86_64"))]
    pub(super) failed_before_output_dispatch: bool,
    pub(super) namespace_cleaned: bool,
}

pub(super) fn coordinator(shared: Arc<Shared>) -> CoordinatorDone {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build();
    let mut state = ManuallyDrop::new(CoordinatorState {
        executable: None,
        #[cfg(windows)]
        held: None,
        #[cfg(all(windows, target_arch = "x86_64", feature = "wddm-preflight"))]
        wddm: None,
        relays: None,
        child: None,
        stdout: None,
        stderr: None,
        out: None,
        err: None,
        exit: None,
        spawned: false,
        #[cfg(all(windows, target_arch = "x86_64"))]
        output_dispatch_started: false,
        stdout_started: false,
        stderr_started: false,
    });
    let runtime = ManuallyDrop::new(match runtime {
        Ok(runtime) => runtime,
        Err(problem) => {
            drop(lock(&shared.mailbox).preparation.take());
            return CoordinatorDone {
                output: Err(error("SESSION_RUNTIME_FAILED", &problem.to_string())),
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
            };
        }
    });
    let run = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        runtime.block_on(drive(&shared, &mut state))
    }));
    // Launch can unwind after installing a suspended native process. Receipt
    // facts come from its retained owner, even when drive never reached spawn's
    // normal return or installed either output consumer.
    state.spawned = state.child.as_ref().is_some_and(OwnedChild::spawned);
    match run {
        Ok(Ok(())) => {}
        Ok(Err(cause)) => shared.fail(cause),
        Err(_) => shared.fail(error(
            "SESSION_COORDINATOR_PANIC",
            "Owned coordinator panicked",
        )),
    }
    let cleanup = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        runtime.block_on(settle(&shared, &mut state))
    }));
    if cleanup.is_err() {
        registry::uncertain(shared.id);
        // Neither runtime nor native owners are dropped on a failed recovery.
        loop {
            std::thread::park_timeout(Duration::from_secs(60));
        }
    }
    let mut state = ManuallyDrop::into_inner(state);
    let pumps = state
        .relays
        .as_mut()
        .map(OwnedInputRelaySet::take_receipts)
        .unwrap_or_else(|| {
            [
                PumpReceipt::not_created(RelayInputId(0)),
                PumpReceipt::not_created(RelayInputId(1)),
            ]
        });
    let output = match lock(&shared.mailbox).cause.take() {
        Some(cause) => Err(cause),
        None => {
            let (stdout, _) = state.out.take().unwrap_or_default();
            let (stderr, diagnostic_bytes) = state.err.take().unwrap_or_default();
            Ok(RunOutput {
                stdout,
                stderr_tail: String::from_utf8_lossy(&stderr).into_owned(),
                exit_code: state.exit.and_then(|status| status.code()),
                diagnostic_bytes,
            })
        }
    };
    // Native settlement has already proved the exact child, Job, pipes and namespace.
    // This fact can authorize marker cleanup but supplies no reader-join receipt.
    #[cfg(all(windows, target_arch = "x86_64"))]
    let failed_before_output_dispatch = output.is_err()
        && state.held.is_some()
        && state.spawned
        && state.exit.is_some()
        && !state.output_dispatch_started;
    let done = CoordinatorDone {
        output,
        pumps,
        child_spawned: state.spawned,
        child_reaped: state.exit.is_some(),
        outputs_joined: state.stdout_started
            && state.stderr_started
            && state.stdout.is_none()
            && state.stderr.is_none(),
        #[cfg(all(windows, target_arch = "x86_64"))]
        failed_before_output_dispatch,
        namespace_cleaned: true,
    };
    drop(state);
    drop(ManuallyDrop::into_inner(runtime));
    done
}

async fn drive(shared: &Arc<Shared>, state: &mut CoordinatorState) -> Result<()> {
    let preparation = lock(&shared.mailbox)
        .preparation
        .take()
        .ok_or_else(|| error("SESSION_STATE_FAILED", "Preparation ownership missing"))?;
    let (inputs, parent) = match preparation {
        Preparation::Relays(inputs, parent) => (*inputs, parent),
        #[cfg(windows)]
        Preparation::Seekable(preparation) => return held::drive(shared, state, preparation).await,
    };
    state.relays = Some(OwnedInputRelaySet::prepare(
        inputs,
        parent,
        shared.cancel.clone(),
        shared.input_threads.clone(),
    )?);
    #[cfg(test)]
    {
        let control = lock(&shared.mailbox).preparation_control.take();
        match control {
            Some(PreparationControl::Pause(gate)) => {
                let stop = Instant::now() + Duration::from_secs(2);
                while !gate.load(Ordering::Acquire) && Instant::now() < stop {
                    tokio::time::sleep(Duration::from_millis(1)).await;
                }
            }
            Some(PreparationControl::AfterFirst(panics)) => state
                .relays
                .as_mut()
                .expect("Installed relay owner")
                .fail_after_first(panics),
            None => {}
        }
    }
    let stop = Instant::now() + shared.policy.preparation_deadline();
    loop {
        let relays = state
            .relays
            .as_mut()
            .ok_or_else(|| error("SESSION_STATE_FAILED", "Relay owner missing"))?;
        relays.observe()?;
        if relays.ready() {
            break;
        }
        if shared.cancel.is_cancelled() {
            return Err(shared.cause());
        }
        if Instant::now() >= stop {
            return Err(error(
                "SESSION_PREPARATION_TIMEOUT",
                "Endpoint preparation deadline expired",
            ));
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    #[cfg(test)]
    {
        lock(&shared.mailbox).endpoints = Some(
            state
                .relays
                .as_ref()
                .ok_or_else(|| error("SESSION_STATE_FAILED", "Relay owner missing"))?
                .endpoints()?,
        );
    }
    lock(&shared.mailbox).ready = true;
    let command = loop {
        if shared.cancel.is_cancelled() {
            return Err(shared.cause());
        }
        #[cfg(test)]
        if lock(&shared.mailbox).direct {
            return direct_drive(shared, state).await;
        }
        if let Some(command) = lock(&shared.mailbox).invocation.take() {
            break command;
        }
        if Instant::now() >= stop {
            return Err(error(
                "SESSION_PREPARATION_TIMEOUT",
                "Prepared session was not launched",
            ));
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    };
    let relays = state
        .relays
        .as_mut()
        .ok_or_else(|| error("SESSION_STATE_FAILED", "Relay owner missing"))?;
    let invocation = PreparedInvocation::new(command.0, &relays.endpoints()?, shared)?;
    drive_invocation(
        shared,
        state,
        invocation,
        command.1,
        256 * 1024,
        #[cfg(all(test, windows, target_arch = "x86_64"))]
        held::NativeFixture::default(),
    )
    .await
}

pub(super) async fn drive_invocation(
    shared: &Arc<Shared>,
    state: &mut CoordinatorState,
    invocation: PreparedInvocation,
    stdout: StdoutMode,
    stream_limit: u64,
    #[cfg(all(test, windows, target_arch = "x86_64"))] fixture: held::NativeFixture,
) -> Result<()> {
    match &stdout {
        StdoutMode::Capture { limit } if *limit > 256 * 1024 => {
            return Err(error("RESOURCE_LIMIT", "Capture exceeds fixture partition"));
        }
        StdoutMode::Binary { byte_limit, .. } if *byte_limit > stream_limit => {
            return Err(error(
                "RESOURCE_LIMIT",
                "Streamed output exceeds its invocation partition",
            ));
        }
        _ => {}
    }
    let launch =
        launch_admission::acquire(shared.launch_admission.as_ref(), &shared.cancel, || {
            shared.cause()
        })
        .await?;
    invocation.executable.revalidate()?;
    let check_cancelled = || {
        if shared.cancel.is_cancelled() {
            Err(shared.cause())
        } else {
            Ok(())
        }
    };
    check_cancelled()?;
    state.executable = Some(invocation.executable);
    // Install the complete native owner before launch can create a process,
    // pending output operation or partially assigned suspended child.
    state.child = Some(OwnedChild::new());
    let child = state
        .child
        .as_mut()
        .ok_or_else(|| error("SESSION_STATE_FAILED", "Child owner missing"))?;
    #[cfg(windows)]
    let launched = match &state.held {
        Some(held) => child.launch_seekable(
            &invocation.program,
            &invocation.args,
            held,
            &check_cancelled,
        ),
        None => child.launch(&invocation.program, &invocation.args, &check_cancelled),
    };
    #[cfg(not(windows))]
    let launched = child.launch(&invocation.program, &invocation.args);
    state.spawned = child.spawned();
    drop(launch);
    let (stdout_reader, stderr) = launched?;
    state
        .executable
        .as_ref()
        .ok_or_else(|| error("SESSION_STATE_FAILED", "The retained executable is missing"))?
        .revalidate()?;
    #[cfg(all(test, windows, target_arch = "x86_64"))]
    if fixture.fail_before_readers {
        return Err(error(
            "FIXTURE_PRE_READER_FAILURE",
            "Injected setup failure before reader dispatch",
        ));
    }
    #[cfg(all(windows, target_arch = "x86_64"))]
    {
        // Latch before any reader can move into a task, even if scheduling unwinds.
        state.output_dispatch_started = true;
    }
    let out_shared = shared.clone();
    state.stdout = Some(tokio::spawn(async move {
        let result = output(stdout_reader, stdout, &out_shared).await;
        if let Err(cause) = &result {
            out_shared.fail(cause.clone());
        }
        result
    }));
    state.stdout_started = true;
    state.stderr = Some(tokio::spawn(diagnostics(stderr, shared.clone())));
    state.stderr_started = true;
    if let Some(relays) = state.relays.as_mut() {
        relays.start()?;
    }
    lock(&shared.mailbox).spawned = true;
    #[cfg(all(test, windows, target_arch = "x86_64"))]
    held::wait_for_fixture(fixture.after_spawn, shared.id).await;
    let started = Instant::now();
    loop {
        observe_tasks(shared, state).await;
        if let Some(relays) = state.relays.as_mut() {
            relays.observe()?;
        }
        observe_child(shared, state)?;
        #[cfg(all(windows, target_arch = "x86_64", feature = "wddm-preflight"))]
        if let Some(observer) = state.wddm.as_mut() {
            let source = state.child.as_ref().filter(|_| state.exit.is_none());
            observer
                .tick(source, shared.cancel.is_cancelled(), &check_cancelled)
                .await;
        }
        // Termination requested by this session can already have signaled the
        // child. Keep the recorded cause when interpreting that exit status.
        if shared.cancel.is_cancelled() {
            return Err(shared.cause());
        }
        if state.exit.is_some_and(|status| !status.success()) {
            return Err(error(
                "PROCESS_FAILED",
                "Owned byte child exited unsuccessfully",
            ));
        }
        if shared
            .policy
            .execution
            .is_some_and(|limit| started.elapsed() >= limit)
        {
            return Err(error(
                "PROCESS_TIMEOUT",
                "Owned byte execution deadline expired",
            ));
        }
        if state.exit.is_some()
            && state.child.as_ref().is_none_or(OwnedChild::settled)
            && state.child.as_ref().is_none_or(OwnedChild::outputs_settled)
            && state.stdout.is_none()
            && state.stderr.is_none()
            && state.relays.as_ref().is_none_or(OwnedInputRelaySet::joined)
            && probe_settled(state)
        {
            return Ok(());
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
}

#[cfg(test)]
async fn direct_drive(shared: &Shared, state: &mut CoordinatorState) -> Result<()> {
    let relays = state
        .relays
        .as_mut()
        .ok_or_else(|| error("SESSION_STATE_FAILED", "Direct relay owner missing"))?;
    relays.start()?;
    let stop = Instant::now() + Duration::from_secs(3);
    loop {
        relays.observe()?;
        if relays.joined() {
            return Ok(());
        }
        if shared.cancel.is_cancelled() {
            return Err(shared.cause());
        }
        if Instant::now() >= stop {
            return Err(error("PROCESS_TIMEOUT", "Finite direct relay case expired"));
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
}

#[cfg(test)]
pub(crate) fn direct_cases() {
    struct Charge(Arc<AtomicUsize>);
    impl SessionCharge for Charge {
        fn mark_uncertain(&mut self) {
            self.0.store(2, Ordering::Release);
        }
        fn release(self: Box<Self>, closed: &ClosedSession) {
            assert!(closed.coordinator_joined());
            self.0.store(0, Ordering::Release);
        }
    }
    assert_eq!(registry::status().admitted(), 0);
    let root = tempfile::tempdir().unwrap();
    let root_path = std::fs::canonicalize(root.path()).unwrap();
    let parent = crate::security::private_directory(&root_path.join("relay")).unwrap();
    let lengths = [65_553usize, 98_335usize];
    let tails: [&[u8]; 2] = [b"INPUT0-TAIL-\x00\xffEND!", b"INPUT1-TAIL-\x00\xffEND!"];
    let mut expected = [[0u8; 32]; 2];
    let inputs = std::array::from_fn(|id| {
        let mut bytes = (0..lengths[id])
            .map(|n| ((n * 17 + id * 73) % 256) as u8)
            .collect::<Vec<_>>();
        assert_eq!(tails[id].len(), 18);
        bytes[lengths[id] - 18..].copy_from_slice(tails[id]);
        assert_eq!(bytes.len(), lengths[id]);
        expected[id] = Sha256::digest(&bytes).into();
        let path = root_path.join(format!("input-{id}.bytes"));
        std::fs::write(&path, bytes).unwrap();
        ByteInput::new(
            RelayInputId(id as u8),
            SourceStamp::capture_resolved(&path).unwrap(),
            lengths[id] as u64,
            expected[id],
        )
        .unwrap()
    });
    let charge = Arc::new(AtomicUsize::new(1));
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    runtime.block_on(async {
        let mut prepared = PreparedRelays::prepare(
            inputs,
            DirectoryStamp::capture_resolved(&parent).unwrap(),
            SessionPolicy::byte_fixture(),
            Box::new(Charge(charge.clone())),
            CancellationToken::new(),
        )
        .await
        .unwrap_or_else(|failure| panic!("{}", failure.cause));
        let endpoints = lock(&prepared.client.shared.mailbox)
            .endpoints
            .clone()
            .expect("Direct endpoint readiness");
        lock(&prepared.client.shared.mailbox).direct = true;
        let args = vec![
            "direct-fixture".into(),
            "relay-two-input".into(),
            endpoints[0].clone(),
            endpoints[1].clone(),
        ];
        let result = direct_fixture::run(&args);
        let done = prepared
            .client
            .finish()
            .await
            .unwrap_or_else(|failure| panic!("{}", failure.cause));
        assert_eq!(result, std::process::ExitCode::SUCCESS);
        assert!(!done.closed.child_spawned());
        assert!(!done.closed.child_reaped());
        assert!(done.closed.coordinator_joined());
        assert!(done.closed.namespace_cleaned());
        for (id, receipt) in done.closed.pumps().iter().enumerate() {
            assert_eq!(receipt.bytes(), lengths[id] as u64);
            assert_eq!(receipt.sha256(), Some(expected[id]));
            assert!(receipt.worker_joined());
            assert!(receipt.endpoint_closed());
            assert!(receipt.endpoint_cleaned());
            assert!(receipt.transport_complete());
        }
    });
    assert_eq!(charge.load(Ordering::Acquire), 0);
    assert_eq!(registry::status().admitted(), 0);
}

fn observe_child(shared: &Shared, state: &mut CoordinatorState) -> Result<()> {
    if let Some(child) = state.child.as_mut() {
        // Native output pumps and process observation both progress even when
        // the application sink is pending or one native branch reports error.
        let output = child.pump_outputs(shared.cancel.is_cancelled());
        let process = child.observe(shared.cancel.is_cancelled());
        if let Ok(status) = &process {
            state.exit = *status;
        }
        output?;
        process?;
    }
    Ok(())
}
async fn observe_tasks(shared: &Shared, state: &mut CoordinatorState) {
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
async fn settle(shared: &Shared, state: &mut CoordinatorState) {
    let stop = Instant::now() + shared.policy.cleanup_deadline();
    loop {
        if let Err(cause) = observe_child(shared, state) {
            shared.fail(cause);
            registry::uncertain(shared.id);
        }
        #[cfg(all(windows, target_arch = "x86_64", feature = "wddm-preflight"))]
        if let Some(observer) = state.wddm.as_mut() {
            observer.tick(None, true, &|| Ok(())).await;
        }
        observe_tasks(shared, state).await;
        if let Some(relays) = state.relays.as_mut()
            && let Err(cause) = relays.observe()
        {
            shared.fail(cause);
        }
        let workers = state.relays.as_ref().is_none_or(OwnedInputRelaySet::joined);
        let child = state.child.as_ref().is_none_or(OwnedChild::settled);
        let native_outputs = state.child.as_ref().is_none_or(OwnedChild::outputs_settled);
        // Native output owners settle their exact operations before task teardown.
        // A primary exit alone never permits dropping pending read storage.
        if Instant::now() >= stop {
            registry::uncertain(shared.id);
            if child && native_outputs {
                for task in [&mut state.stdout, &mut state.stderr] {
                    if let Some(join) = task.take() {
                        join.abort();
                        match join.await {
                            Err(problem) if problem.is_panic() => shared.fail(error(
                                "SESSION_COORDINATOR_PANIC",
                                "Owned output task panicked",
                            )),
                            Ok(Err(cause)) => shared.fail(cause),
                            Err(problem) if !problem.is_cancelled() => {
                                shared.fail(error("SESSION_OUTPUT_FAILED", &problem.to_string()))
                            }
                            _ => {}
                        }
                    }
                }
            }
        }
        if workers
            && child
            && native_outputs
            && state.stdout.is_none()
            && state.stderr.is_none()
            && probe_settled(state)
        {
            if let Some(relays) = state.relays.as_mut()
                && let Err(cause) = relays.cleanup()
            {
                shared.fail(cause);
                registry::uncertain(shared.id);
                tokio::time::sleep(Duration::from_millis(10)).await;
                continue;
            }
            break;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
}

fn probe_settled(state: &CoordinatorState) -> bool {
    #[cfg(all(windows, target_arch = "x86_64", feature = "wddm-preflight"))]
    {
        state
            .wddm
            .as_ref()
            .is_none_or(held::probe::Observer::settled)
    }
    #[cfg(not(all(windows, target_arch = "x86_64", feature = "wddm-preflight")))]
    {
        let _ = state;
        true
    }
}

async fn output<R: AsyncRead + Unpin>(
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
async fn diagnostics<R: AsyncRead + Unpin>(
    mut reader: R,
    shared: Arc<Shared>,
) -> Result<(Vec<u8>, u64)> {
    let mut buffer = [0; 8192];
    let mut tail = std::collections::VecDeque::with_capacity(4096);
    let mut total = 0u64;
    loop {
        let count = reader
            .read(&mut buffer)
            .await
            .map_err(crate::files::io_error)?;
        if count == 0 {
            return Ok((tail.into_iter().collect(), total));
        }
        total = total
            .checked_add(count as u64)
            .ok_or_else(|| error("RESOURCE_LIMIT", "Diagnostic count overflow"))?;
        shared.diagnostic_bytes.store(total, Ordering::Release);
        for byte in &buffer[..count] {
            if tail.len() == 4096 {
                tail.pop_front();
            }
            tail.push_back(*byte);
        }
    }
}

#[cfg(test)]
pub(super) fn preparation_cases() {
    struct Charge(Arc<AtomicUsize>);
    impl SessionCharge for Charge {
        fn mark_uncertain(&mut self) {
            self.0.store(2, Ordering::Release);
        }
        fn release(self: Box<Self>, closed: &ClosedSession) {
            assert!(closed.coordinator_joined());
            self.0.store(0, Ordering::Release);
        }
    }
    struct Gate(Arc<AtomicBool>);
    impl Drop for Gate {
        fn drop(&mut self) {
            self.0.store(true, Ordering::Release);
        }
    }
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    for case in 0..3 {
        assert_eq!(registry::status().admitted(), 0);
        let root = tempfile::tempdir().unwrap();
        let path = std::fs::canonicalize(root.path()).unwrap();
        let parent = crate::security::private_directory(&path.join("preparation")).unwrap();
        let inputs = std::array::from_fn(|id| {
            let source = path.join(format!("source-{id}"));
            std::fs::write(&source, [id as u8]).unwrap();
            ByteInput::new(
                RelayInputId(id as u8),
                SourceStamp::capture_resolved(&source).unwrap(),
                1,
                Sha256::digest([id as u8]).into(),
            )
            .unwrap()
        });
        let charge = Arc::new(AtomicUsize::new(1));
        let gate = Gate(Arc::new(AtomicBool::new(false)));
        let control = if case == 0 {
            PreparationControl::Pause(gate.0.clone())
        } else {
            PreparationControl::AfterFirst(case == 2)
        };
        let client = registry::admit_started(
            inputs,
            DirectoryStamp::capture_resolved(&parent).unwrap(),
            SessionPolicy::byte_fixture(),
            Box::new(Charge(charge.clone())),
            CancellationToken::new(),
            move |shared| {
                lock(&shared.mailbox).preparation_control = Some(control);
                registry::start_coordinator(shared)
            },
        )
        .unwrap_or_else(|failure| panic!("{}", failure.cause));
        runtime.block_on(async {
            if case == 0 {
                let mut future = Box::pin(PreparedRelays::from_client(client));
                let mut context = std::task::Context::from_waker(std::task::Waker::noop());
                assert!(future.as_mut().poll(&mut context).is_pending());
                drop(future);
                assert_eq!(charge.load(Ordering::Acquire), 1);
                assert_eq!(registry::status().admitted(), 1);
                gate.0.store(true, Ordering::Release);
            } else {
                let failure = match PreparedRelays::from_client(client).await {
                    Ok(_) => panic!("injected preparation failure succeeded"),
                    Err(failure) => failure,
                };
                assert_eq!(
                    failure.cause.code,
                    if case == 1 {
                        "RELAY_PREPARATION_FAILED"
                    } else {
                        "SESSION_COORDINATOR_PANIC"
                    }
                );
                match failure.settlement {
                    Settlement::Closed(closed) => {
                        assert!(!closed.child_spawned());
                        assert!(closed.coordinator_joined());
                        assert!(closed.namespace_cleaned());
                        assert!(closed.pumps()[0].worker_joined());
                        assert!(closed.pumps()[0].endpoint_closed());
                        assert!(closed.pumps()[0].endpoint_cleaned());
                        assert!(!closed.pumps()[1].endpoint_created());
                    }
                    Settlement::Retained(_) => {
                        panic!("preparation fixture failed finite actual settlement")
                    }
                }
            }
            let stop = Instant::now() + Duration::from_secs(4);
            while charge.load(Ordering::Acquire) != 0 && Instant::now() < stop {
                registry::reconcile().unwrap();
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
            assert_eq!(charge.load(Ordering::Acquire), 0);
            assert_eq!(registry::status().admitted(), 0);
            assert_eq!(std::fs::read_dir(&parent).unwrap().count(), 0);
        });
    }
}
