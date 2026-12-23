//! Test-only settlement proof for an owned held-input Windows Job.
use super::{
    NvidiaDecodeReservationIdentity, NvidiaReservation, NvidiaReservationIdentity,
    NvidiaReservationRequest,
};
use crate::{
    files::PinnedMediaSource,
    process::{
        AsyncChunkSink, ClosedSession, ComputeEnvironment, MediaProcessSession, ReservedNvidiaRun,
        SeekableInvocationSpec, SessionCharge, SessionPolicy, SinkFuture, StdoutMode,
    },
    security,
};
use nw_domain::preview::nvdec;
use std::{
    fs,
    path::Path,
    time::{Duration, Instant},
};
use tokio::sync::oneshot;
use tokio_util::sync::CancellationToken;

const FIXTURE_STDIN: &[u8] = b"Numera reviewed held cancellation fixture";
const FIXTURE_READY: &[u8] = b"NW_ACTIVE_HELD_FIXTURE_V1\n";
const FAILURE_SIGNAL: &str = "fail-after-native-admission";
const FAILURE_ACK: &[u8] = b"exit 23";

#[derive(Clone, Copy, PartialEq, Eq)]
enum Exit {
    Complete,
    Cancel,
    Fail,
    BeforeReaders,
}

impl Exit {
    fn arguments(self) -> [&'static str; 5] {
        [
            "--exact",
            "security::tests::credentials_are_protected_and_existing_exports_are_preserved",
            "--nocapture",
            "--skip",
            match self {
                Self::Complete | Self::BeforeReaders => "numera-owned-completion-fixture-child",
                Self::Cancel => "numera-owned-cancellation-fixture-child",
                Self::Fail => "numera-owned-failure-fixture-child",
            },
        ]
    }
}

pub(crate) fn run_cancellation_fixture_child() -> bool {
    use std::io::{Read, Write};

    // The test runner accepts the inert skip pattern as a private fixture mode.
    // The exact invocation and inherited input prevent activating it in normal tests.
    let arguments = std::env::args_os().skip(1).collect::<Vec<_>>();
    let Some(mode) = [Exit::Complete, Exit::Cancel, Exit::Fail]
        .into_iter()
        .find(|mode| {
            arguments
                .iter()
                .take(5)
                .map(std::ffi::OsString::as_os_str)
                .eq(mode.arguments().map(std::ffi::OsStr::new))
        })
    else {
        return false;
    };
    let failure_signal = match (mode, arguments.get(5..)) {
        (Exit::Fail, Some([flag, signal]))
            if flag.as_os_str() == std::ffi::OsStr::new("--skip") =>
        {
            let path = Path::new(signal);
            if !path.is_absolute() || path.file_name() != Some(std::ffi::OsStr::new(FAILURE_SIGNAL))
            {
                return false;
            }
            Some(path)
        }
        (Exit::Complete | Exit::Cancel, Some([])) => None,
        _ => return false,
    };
    let mut input = [0; FIXTURE_STDIN.len()];
    let mut stdin = std::io::stdin().lock();
    stdin.read_exact(&mut input).unwrap();
    assert_eq!(input.as_slice(), FIXTURE_STDIN);
    assert_eq!(stdin.read(&mut [0]).unwrap(), 0);
    drop(stdin);
    let mut output = std::io::stdout().lock();
    output.write_all(FIXTURE_READY).unwrap();
    output.flush().unwrap();
    drop(output);
    if mode == Exit::Complete {
        return true;
    }
    if let Some(signal) = failure_signal {
        let deadline = Instant::now() + Duration::from_secs(12);
        while !signal.is_file() {
            assert!(
                Instant::now() < deadline,
                "The parent did not signal the admitted failure fixture"
            );
            std::thread::park_timeout(Duration::from_millis(20));
        }
        fs::write(signal, FAILURE_ACK).expect("Write the controlled exit acknowledgement");
        std::process::exit(23);
    }
    // A normal return would not demonstrate cancellation.
    std::thread::park_timeout(Duration::from_secs(30));
    panic!("The active fixture child was not stopped by its native Job");
}

struct FixtureCharge {
    released: oneshot::Sender<bool>,
    uncertain: bool,
    before_readers: bool,
}

impl SessionCharge for FixtureCharge {
    fn mark_uncertain(&mut self) {
        self.uncertain = true;
    }

    fn release(self: Box<Self>, closed: &ClosedSession) {
        let output_state = if self.before_readers {
            closed.failed_before_output_dispatch()
                && !closed.outputs_joined()
                && closed.stdout_bytes() == 0
                && closed.diagnostic_bytes() == 0
        } else {
            closed.outputs_joined() && !closed.failed_before_output_dispatch()
        };
        let verified = !self.uncertain
            && closed.child_spawned()
            && closed.child_reaped()
            && output_state
            && closed.namespace_cleaned()
            && closed.coordinator_joined();
        let _ = self.released.send(verified);
    }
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
            .windows(FIXTURE_READY.len())
            .any(|part| part == FIXTURE_READY)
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

fn run_fixture(
    path: &Path,
    mut request: NvidiaReservationRequest,
    mode: Exit,
    cancel: &CancellationToken,
) -> ReservedNvidiaRun {
    let source = fs::canonicalize(path).unwrap().join("fixture.bin");
    fs::write(&source, FIXTURE_STDIN).unwrap();
    let input = PinnedMediaSource::capture_resolved(&source).unwrap();
    let program = fs::canonicalize(std::env::current_exe().unwrap()).unwrap();
    let binary = crate::files::identity(&program, cancel).unwrap();
    let (component, binding, profile) = match &mut request {
        NvidiaReservationRequest::Encode(identity) => (
            &mut identity.executable_sha256,
            &identity.device,
            NvidiaReservationIdentity::PROFILE_ID,
        ),
        NvidiaReservationRequest::DecodePreview(identity) => (
            &mut identity.executable_sha256,
            &identity.device,
            nvdec::PROFILE_ID,
        ),
        NvidiaReservationRequest::CapabilityProbe { .. } => {
            panic!("The held lifecycle fixture requires a media reservation");
        }
    };
    hex::decode_to_slice(binary.sha256, component).unwrap();
    let device = binding.device.as_str().to_owned();
    let failure_signal = source.with_file_name(FAILURE_SIGNAL);
    let mut arguments = mode.arguments().map(str::to_owned).to_vec();
    if mode == Exit::Fail {
        assert!(!failure_signal.exists());
        arguments.push("--skip".into());
        arguments.push(
            crate::files::path_text(&failure_signal).expect("Encode the owned failure signal path"),
        );
    }
    let invocation = SeekableInvocationSpec {
        program,
        args: arguments,
        executable_sha256: *component,
        profile_id: profile.into(),
        compute: Some(ComputeEnvironment::nvidia(&device).unwrap()),
    };
    let reservation = NvidiaReservation::acquire_in_directory(request, cancel, path).unwrap();
    let marker = path.join("nvidia-device-v1.active");
    assert!(marker.is_file());
    assert!(reservation.matches_invocation(
        true,
        Some(device.as_str()),
        &invocation.executable_sha256,
        &invocation.profile_id,
    ));
    assert!(reservation.matches_decode_graph(&invocation.args));

    let before_readers = mode == Exit::BeforeReaders;
    let owned_cancel = cancel.child_token();
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    let proof = runtime.block_on(async {
        let (admit, admitted) = oneshot::channel();
        let (ready, child_ready) = oneshot::channel();
        let (release, mut released) = oneshot::channel();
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
            Box::new(FixtureCharge {
                released: release,
                uncertain: false,
                before_readers,
            }),
            (owned_cancel.clone(), admit, before_readers),
        );
        tokio::pin!(process);
        let start = tokio::time::timeout(Duration::from_secs(10), async {
            admitted.await?;
            child_ready.await
        });
        let settled = match mode {
            Exit::BeforeReaders => {
                let settled = process.await.expect("Native setup failure must settle the marker");
                assert!(matches!(start.await, Ok(Err(_))), "The output readers must not start");
                settled
            }
            Exit::Complete => {
                let settled = process.await.expect("The owned fixture must settle after exit");
                assert!(matches!(start.await, Ok(Ok(()))), "Completed child lacked native admission or held-stdin proof: {:?}", settled.output);
                settled
            }
            Exit::Cancel | Exit::Fail => {
                let started = tokio::select! {
                    result = &mut process => {
                        match result {
                            Ok(run) => panic!("Fixture child settled before readiness: {:?}", run.output),
                            Err(error) => panic!("Fixture admission failed: {error:?}"),
                        }
                    }
                    result = start => matches!(result, Ok(Ok(()))),
                };
                assert!(started && marker.is_file(), "The fixture must own the reservation and read the held input before it exits");
                if mode == Exit::Fail {
                    drop(fs::File::create_new(&failure_signal).expect("Signal the controlled nonzero exit"));
                } else {
                    owned_cancel.cancel();
                }
                process.await.expect("The owned fixture must settle after the controlled stop")
            }
        };
        assert_eq!(released.try_recv().ok(), Some(true), "The native Job and expected output state must be confirmed before release");
        settled
    });
    if mode == Exit::Fail {
        let acknowledgement =
            fs::read(&failure_signal).expect("Read the controlled exit acknowledgement");
        assert_eq!(acknowledgement.as_slice(), FAILURE_ACK);
    }
    assert!(!marker.exists());
    proof
}

pub(super) fn exercise_active_cancellation(
    temporary: &tempfile::TempDir,
    request: NvidiaReservationRequest,
    cancel: &CancellationToken,
) {
    let NvidiaReservationRequest::Encode(identity) = &request else {
        panic!("The cancellation fixture requires its held encode claim");
    };
    let (job, plan) = (identity.job_id.clone(), identity.plan_sha256.clone());
    let path = security::private_directory(&temporary.path().join("active-closure")).unwrap();
    let proof = run_fixture(&path, request, Exit::Cancel, cancel);
    assert_eq!(proof.output.err().unwrap().code, "CANCELLED");
    let closure = proof.closure.unwrap();
    assert_eq!((closure.job_id, closure.plan_sha256), (job, plan));
    assert_eq!(closure.active_processes, 0);
    assert!(closure.outputs_joined && closure.coordinator_joined && closure.reservation_released);
    assert!(closure.native_cancellation);
    assert!(!path.join("nvidia-device-v1.active").exists());
}

pub(super) fn exercise_settled_failure(
    temporary: &tempfile::TempDir,
    request: impl Fn() -> NvidiaReservationRequest,
    mut successor: NvidiaReservationRequest,
    cancel: &CancellationToken,
) {
    let first_request = request();
    let NvidiaReservationRequest::Encode(identity) = &first_request else {
        panic!("The failure fixture requires its held encode claim");
    };
    let (job, plan) = (identity.job_id.clone(), identity.plan_sha256.clone());
    let path = security::private_directory(&temporary.path().join("failed-closure"))
        .expect("Create the private native failure fixture directory");
    let failed = run_fixture(&path, first_request, Exit::Fail, cancel);
    let error = failed
        .output
        .expect_err("A nonzero native exit must remain a failed encode");
    assert_eq!(error.code, "PROCESS_FAILED");
    assert_eq!(error.message, "Owned byte child exited unsuccessfully");
    assert!(failed.decode_closure.is_none());
    let closure = failed
        .closure
        .expect("An admitted failed encode must retain its proven Job closure");
    assert_eq!((closure.job_id, closure.plan_sha256), (job, plan));
    assert_eq!(closure.active_processes, 0);
    assert!(closure.outputs_joined && closure.coordinator_joined && closure.reservation_released);
    assert!(!closure.native_cancellation);

    let before_readers = run_fixture(&path, request(), Exit::BeforeReaders, cancel);
    assert_eq!(
        before_readers.output.expect_err("Setup must fail").code,
        "FIXTURE_PRE_READER_FAILURE"
    );
    assert!(before_readers.closure.is_none() && before_readers.decode_closure.is_none());

    let NvidiaReservationRequest::Encode(identity) = &mut successor else {
        panic!("The successor fixture requires its own encode claim");
    };
    identity.job_id = "6e16b8e9-b6b0-427c-9b67-5d0671c487b3".into();
    identity.plan_sha256 = "d".repeat(64);
    let next_job = identity.job_id.clone();
    let next_plan = identity.plan_sha256.clone();
    let completed = run_fixture(&path, successor, Exit::Complete, cancel);
    assert_eq!(
        completed
            .output
            .expect("The successor can run in the same slot")
            .exit_code,
        Some(0)
    );
    let next = completed
        .closure
        .expect("A new attempt has a separate closure identity");
    assert_eq!((next.job_id, next.plan_sha256), (next_job, next_plan));
}

pub(super) fn exercise_decode_lifecycle(
    temporary: &tempfile::TempDir,
    request: NvidiaReservationRequest,
    cancel: &CancellationToken,
) {
    let NvidiaReservationRequest::DecodePreview(identity) = request else {
        panic!("The native decode lifecycle fixture requires its held decode claim");
    };
    let path = security::private_directory(&temporary.path().join("decode-lifecycle")).unwrap();
    // Final completion reacquires the same slot after cancellation and failed setup.
    for mode in [
        Exit::Complete,
        Exit::Cancel,
        Exit::BeforeReaders,
        Exit::Complete,
    ] {
        let graph_sha256 = nvdec::graph_sha256(&mode.arguments().map(str::to_owned)).unwrap();
        let request = NvidiaReservationRequest::DecodePreview(NvidiaDecodeReservationIdentity {
            root_id: identity.root_id.clone(),
            observation_id: identity.observation_id.clone(),
            graph_sha256: graph_sha256.clone(),
            profile: nvdec::Profile::H264Matroska,
            executable_sha256: identity.executable_sha256,
            device: identity.device.clone(),
        });
        let proof = run_fixture(&path, request, mode, cancel);
        assert!(proof.closure.is_none());
        match mode {
            Exit::Complete => {
                assert_eq!(proof.output.unwrap().exit_code, Some(0));
                let closure = proof.decode_closure.unwrap();
                assert!(closure.matches(&identity.observation_id, &graph_sha256));
                assert_eq!(closure.active_processes, 0);
                assert!(
                    closure.outputs_joined
                        && closure.coordinator_joined
                        && closure.reservation_released
                );
            }
            Exit::Cancel => {
                assert_eq!(proof.output.err().unwrap().code, "CANCELLED");
                assert!(proof.decode_closure.is_none());
            }
            Exit::BeforeReaders => {
                assert_eq!(
                    proof.output.expect_err("Decode setup must fail").code,
                    "FIXTURE_PRE_READER_FAILURE"
                );
                assert!(proof.decode_closure.is_none());
            }
            Exit::Fail => unreachable!("Decode lifecycle excludes the controlled nonzero exit"),
        }
    }
}
