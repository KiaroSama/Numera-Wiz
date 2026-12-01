//! Test-only proof that cancelling an admitted held child settles its real native Job.
use super::{NvidiaReservation, NvidiaReservationIdentity, NvidiaReservationRequest};
use crate::{process::ClosedSession, security};
use std::fs;
use tokio_util::sync::CancellationToken;

const CANCELLATION_CHILD_ARGS: [&str; 5] = [
    "--exact",
    "security::tests::credentials_are_protected_and_existing_exports_are_preserved",
    "--nocapture",
    "--skip",
    "numera-owned-cancellation-fixture-child",
];
const CANCELLATION_STDIN: &[u8] = b"Numera reviewed held cancellation fixture";
const CANCELLATION_READY: &[u8] = b"NW_ACTIVE_HELD_FIXTURE_V1\n";

pub(crate) fn run_cancellation_fixture_child() {
    use std::io::{Read, Write};

    // The test runner accepts the inert skip pattern as a private fixture mode.
    // The exact invocation and inherited input prevent activating it in normal tests.
    if !std::env::args_os()
        .skip(1)
        .eq(CANCELLATION_CHILD_ARGS.map(std::ffi::OsString::from))
    {
        return;
    }
    let mut input = [0; CANCELLATION_STDIN.len()];
    std::io::stdin().read_exact(&mut input).unwrap();
    assert_eq!(input.as_slice(), CANCELLATION_STDIN);
    let mut output = std::io::stdout().lock();
    output.write_all(CANCELLATION_READY).unwrap();
    output.flush().unwrap();
    drop(output);
    // Retain a live child until the owning Job terminates it. A normal return
    // would not demonstrate cancellation and is always a fixture failure.
    std::thread::park_timeout(std::time::Duration::from_secs(30));
    panic!("The active fixture child was not stopped by its native Job");
}

pub(super) fn exercise_active_cancellation(
    temporary: &tempfile::TempDir,
    request: NvidiaReservationRequest,
    cancel: &CancellationToken,
) {
    use crate::process::{
        AsyncChunkSink, ComputeEnvironment, MediaProcessSession, SeekableInvocationSpec,
        SessionCharge, SessionPolicy, SinkFuture, StdoutMode,
    };
    use std::time::Duration;
    use tokio::sync::oneshot;

    struct FixtureCharge;
    impl SessionCharge for FixtureCharge {
        fn mark_uncertain(&mut self) {}
        fn release(self: Box<Self>, _: &ClosedSession) {}
    }
    struct Started {
        bytes: Vec<u8>,
        ready: Option<oneshot::Sender<()>>,
    }
    impl AsyncChunkSink for Started {
        fn write<'a>(&'a mut self, bytes: &'a [u8]) -> SinkFuture<'a> {
            self.bytes.extend_from_slice(bytes);
            if self
                .bytes
                .windows(CANCELLATION_READY.len())
                .any(|part| part == CANCELLATION_READY)
                && let Some(ready) = self.ready.take()
            {
                let _ = ready.send(());
            }
            Box::pin(std::future::ready(Ok(())))
        }
        fn finish(&mut self) -> SinkFuture<'_> {
            Box::pin(std::future::ready(Ok(())))
        }
    }
    let NvidiaReservationRequest::Encode(mut identity) = request else {
        panic!("The cancellation fixture requires its held encode claim");
    };
    let path = security::private_directory(&temporary.path().join("active-closure")).unwrap();
    let source = fs::canonicalize(&path).unwrap().join("fixture.bin");
    fs::write(&source, CANCELLATION_STDIN).unwrap();
    let input = crate::files::PinnedMediaSource::capture_resolved(&source).unwrap();
    let program = fs::canonicalize(std::env::current_exe().unwrap()).unwrap();
    let binary = crate::files::identity(&program, cancel).unwrap();
    hex::decode_to_slice(binary.sha256, &mut identity.executable_sha256).unwrap();
    let invocation = SeekableInvocationSpec {
        program,
        args: CANCELLATION_CHILD_ARGS.map(str::to_owned).into(),
        executable_sha256: identity.executable_sha256,
        profile_id: NvidiaReservationIdentity::PROFILE_ID.into(),
        compute: Some(ComputeEnvironment::nvidia(identity.device.device.as_str()).unwrap()),
    };
    let (job, plan) = (identity.job_id.clone(), identity.plan_sha256.clone());
    let reservation = NvidiaReservation::acquire_in_directory(
        NvidiaReservationRequest::Encode(identity),
        cancel,
        &path,
    )
    .unwrap();
    let owned_cancel = cancel.child_token();
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    let proof = runtime.block_on(async {
        let (admit, admitted) = oneshot::channel();
        let (ready, child_ready) = oneshot::channel();
        let process = MediaProcessSession::run_nvidia_lifecycle_fixture(
            input,
            invocation,
            StdoutMode::Binary {
                sink: Box::new(Started { bytes: Vec::new(), ready: Some(ready) }),
                byte_limit: 1024,
            },
            SessionPolicy::byte_fixture()
                .with_stage_deadline(nw_domain::execution::DeadlinePolicy::Finite { seconds: 15 })
                .unwrap(),
            reservation,
            Box::new(FixtureCharge),
            (owned_cancel.clone(), admit),
        );
        tokio::pin!(process);
        let start = tokio::time::timeout(Duration::from_secs(10), async {
            admitted.await?;
            child_ready.await
        });
        let started = tokio::select! {
            result = &mut process => {
                match result {
                    Ok(run) => panic!("Fixture child settled before readiness: {:?}", run.output),
                    Err(error) => panic!("Fixture admission failed: {error:?}"),
                }
            }
            result = start => matches!(result, Ok(Ok(()))),
        };
        let marker_is_held = path.join("nvidia-device-v1.active").is_file();
        owned_cancel.cancel();
        let settled = process.await.expect("The owned fixture must settle after cancellation");
        assert!(
            started && marker_is_held,
            "The resumed fixture did not prove both native admission and held-stdin readiness: {:?}",
            settled.output,
        );
        settled
    });
    assert_eq!(proof.output.err().unwrap().code, "CANCELLED");
    let closure = proof.closure.unwrap();
    assert_eq!((closure.job_id, closure.plan_sha256), (job, plan));
    assert_eq!(closure.active_processes, 0);
    assert!(closure.outputs_joined && closure.coordinator_joined && closure.reservation_released);
    assert!(closure.native_cancellation);
    assert!(!path.join("nvidia-device-v1.active").exists());
}
