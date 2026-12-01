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
use std::{fs, path::Path, time::Duration};
use tokio::sync::oneshot;
use tokio_util::sync::CancellationToken;

const FIXTURE_STDIN: &[u8] = b"Numera reviewed held cancellation fixture";
const FIXTURE_READY: &[u8] = b"NW_ACTIVE_HELD_FIXTURE_V1\n";

#[derive(Clone, Copy, PartialEq, Eq)]
enum Exit {
    Complete,
    Cancel,
}

impl Exit {
    fn arguments(self) -> [&'static str; 5] {
        [
            "--exact",
            "security::tests::credentials_are_protected_and_existing_exports_are_preserved",
            "--nocapture",
            "--skip",
            match self {
                Self::Complete => "numera-owned-completion-fixture-child",
                Self::Cancel => "numera-owned-cancellation-fixture-child",
            },
        ]
    }
}

pub(crate) fn run_cancellation_fixture_child() -> bool {
    use std::io::{Read, Write};

    // The test runner accepts the inert skip pattern as a private fixture mode.
    // The exact invocation and inherited input prevent activating it in normal tests.
    let Some(mode) = [Exit::Complete, Exit::Cancel].into_iter().find(|mode| {
        std::env::args_os()
            .skip(1)
            .eq(mode.arguments().map(std::ffi::OsString::from))
    }) else {
        return false;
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
    // A normal return would not demonstrate cancellation.
    std::thread::park_timeout(Duration::from_secs(30));
    panic!("The active fixture child was not stopped by its native Job");
}

struct FixtureCharge {
    released: oneshot::Sender<bool>,
    uncertain: bool,
}

impl SessionCharge for FixtureCharge {
    fn mark_uncertain(&mut self) {
        self.uncertain = true;
    }

    fn release(self: Box<Self>, closed: &ClosedSession) {
        let verified = !self.uncertain
            && closed.child_spawned()
            && closed.child_reaped()
            && closed.outputs_joined()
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
    let invocation = SeekableInvocationSpec {
        program,
        args: mode.arguments().map(str::to_owned).into(),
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
            Box::new(FixtureCharge { released: release, uncertain: false }),
            (owned_cancel.clone(), admit),
        );
        tokio::pin!(process);
        let start = tokio::time::timeout(Duration::from_secs(10), async {
            admitted.await?;
            child_ready.await
        });
        let settled = match mode {
            Exit::Complete => {
                let settled = process.await.expect("The owned fixture must settle after exit");
                assert!(matches!(start.await, Ok(Ok(()))), "Completed child lacked native admission or held-stdin proof: {:?}", settled.output);
                settled
            }
            Exit::Cancel => {
                let started = tokio::select! {
                    result = &mut process => {
                        match result {
                            Ok(run) => panic!("Fixture child settled before readiness: {:?}", run.output),
                            Err(error) => panic!("Fixture admission failed: {error:?}"),
                        }
                    }
                    result = start => matches!(result, Ok(Ok(()))),
                };
                let marker_is_held = marker.is_file();
                owned_cancel.cancel();
                let settled = process.await.expect("The owned fixture must settle after cancellation");
                assert!(
                    started && marker_is_held,
                    "The resumed fixture did not prove both native admission and held-stdin readiness: {:?}",
                    settled.output,
                );
                settled
            }
        };
        assert_eq!(released.try_recv().ok(), Some(true), "The native Job and both outputs must have joined before release");
        settled
    });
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

pub(super) fn exercise_decode_lifecycle(
    temporary: &tempfile::TempDir,
    request: NvidiaReservationRequest,
    cancel: &CancellationToken,
) {
    let NvidiaReservationRequest::DecodePreview(identity) = request else {
        panic!("The native decode lifecycle fixture requires its held decode claim");
    };
    let path = security::private_directory(&temporary.path().join("decode-lifecycle")).unwrap();
    // Both transitions reacquire the same slot and leave the final reservation closed.
    for mode in [Exit::Complete, Exit::Cancel, Exit::Complete] {
        let graph_sha256 = nvdec::graph_sha256(&mode.arguments().map(str::to_owned)).unwrap();
        let request = NvidiaReservationRequest::DecodePreview(NvidiaDecodeReservationIdentity {
            root_id: identity.root_id.clone(),
            observation_id: identity.observation_id.clone(),
            graph_sha256: graph_sha256.clone(),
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
        }
    }
}
