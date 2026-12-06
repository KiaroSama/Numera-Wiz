//! Single authorized seekable input using the existing owned native coordinator.
#[cfg(target_arch = "x86_64")]
pub(super) mod filter_reconfiguration;
#[cfg(target_arch = "x86_64")]
pub(super) mod nvenc_diagnostics;
#[cfg(target_arch = "x86_64")]
mod nvidia_observation;
#[cfg(target_arch = "x86_64")]
mod nvidia_settlement;
#[cfg(all(target_arch = "x86_64", feature = "wddm-preflight"))]
pub(super) mod probe;
use super::*;
use crate::process::ComputeEnvironment;
use std::{
    fs::{File, OpenOptions},
    os::windows::fs::OpenOptionsExt,
    path::Path,
};
use windows_sys::Win32::Storage::FileSystem::{FILE_FLAG_OPEN_REPARSE_POINT, FILE_SHARE_READ};

/// A frozen native invocation. Original media arrives through an authorized held file.
/// Reserved synthetic probes may leave standard input disconnected.
pub struct SeekableInvocationSpec {
    pub program: PathBuf,
    pub args: Vec<String>,
    pub executable_sha256: [u8; 32],
    pub profile_id: String,
    pub compute: Option<ComputeEnvironment>,
}

impl SeekableInvocationSpec {
    pub const STDOUT_LIMIT: u64 = 32 * 1024 * 1024;
}

enum StandardInput {
    File(File),
    Readback {
        file: File,
        parents: Vec<Arc<DirectoryStamp>>,
    },
    #[cfg(target_arch = "x86_64")]
    Frozen(Box<crate::files::PinnedMediaSource>),
}

impl StandardInput {
    fn file(&self) -> &File {
        match self {
            Self::File(file) | Self::Readback { file, .. } => file,
            #[cfg(target_arch = "x86_64")]
            Self::Frozen(source) => source.stamp().held_file(),
        }
    }
}

pub(super) struct Preparation {
    file: Option<StandardInput>,
    invocation: SeekableInvocationSpec,
    stdout: StdoutMode,
    inherit_base_environment: bool,
    #[cfg(target_arch = "x86_64")]
    nvenc_diagnostic: Option<Arc<nvenc_diagnostics::Receipt>>,
    #[cfg(target_arch = "x86_64")]
    filter_diagnostic: Option<Arc<filter_reconfiguration::Receipt>>,
    #[cfg(all(test, target_arch = "x86_64"))]
    fixture: NativeFixture,
    #[cfg(all(target_arch = "x86_64", feature = "wddm-preflight"))]
    wddm: Option<probe::Request>,
}

#[cfg(all(test, target_arch = "x86_64"))]
#[derive(Default)]
pub(super) struct NativeFixture {
    pub(super) fail_before_readers: bool,
    pub(super) before_spawn: Option<Arc<NativeFixtureGate>>,
    pub(super) after_spawn: Option<Arc<NativeFixtureGate>>,
}

#[cfg(all(test, target_arch = "x86_64"))]
#[derive(Default)]
pub(super) struct NativeFixtureGate {
    id: AtomicU64,
    open: AtomicBool,
}

#[cfg(all(test, target_arch = "x86_64"))]
pub(super) async fn wait_for_fixture(gate: Option<Arc<NativeFixtureGate>>, id: SessionId) {
    if let Some(gate) = gate {
        gate.id.store(id.get(), Ordering::Release);
        let stop = Instant::now() + Duration::from_secs(8);
        while !gate.open.load(Ordering::Acquire) && Instant::now() < stop {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    }
}

pub(super) struct Input {
    file: Option<StandardInput>,
    pub(super) compute: Option<ComputeEnvironment>,
    pub(super) inherit_base_environment: bool,
    #[cfg(target_arch = "x86_64")]
    pub(super) nvenc_diagnostic: Option<Arc<nvenc_diagnostics::Receipt>>,
    #[cfg(target_arch = "x86_64")]
    pub(super) filter_diagnostic: Option<Arc<filter_reconfiguration::Receipt>>,
    executable: ExecutablePin,
}

impl Input {
    pub(super) fn stdin_file(&self) -> Option<&File> {
        self.file.as_ref().map(StandardInput::file)
    }

    pub(super) fn revalidate_source(&self) -> Result<()> {
        if let Some(StandardInput::Readback { parents, .. }) = &self.file {
            if !(1..=64).contains(&parents.len()) {
                return Err(error(
                    "INVOCATION_DENIED",
                    "Readback ancestry is out of bounds",
                ));
            }
            for parent in parents {
                parent.revalidate()?;
            }
        }
        #[cfg(target_arch = "x86_64")]
        if let Some(StandardInput::Frozen(source)) = &self.file {
            source.revalidate()?;
        }
        Ok(())
    }

    pub(super) fn revalidate_before_resume(&self) -> Result<()> {
        self.executable.revalidate()?;
        self.revalidate_source()
    }
}

/// Native read-only executable and ancestor handles retained through use.
pub struct ExecutablePin {
    directories: Vec<DirectoryStamp>,
    file: SourceStamp,
}

impl ExecutablePin {
    pub(super) fn capture(program: &Path) -> Result<Self> {
        let parent = program
            .parent()
            .ok_or_else(|| error("PROCESS_LAUNCH_FAILED", "Executable parent missing"))?;
        let mut directories = Vec::new();
        // Keep ordinary ancestor directory names pinned, from the volume inward.
        // The volume root has no filename and cannot be renamed as a directory.
        let mut ancestors: Vec<_> = parent
            .ancestors()
            .take_while(|path| path.file_name().is_some())
            .take(65)
            .collect();
        if ancestors.len() > 64 {
            return Err(error(
                "INVOCATION_DENIED",
                "Executable path exceeds ancestry limits",
            ));
        }
        while let Some(path) = ancestors.pop() {
            directories.push(DirectoryStamp::capture_resolved(path)?);
        }
        let file = OpenOptions::new()
            .read(true)
            .share_mode(FILE_SHARE_READ)
            .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT)
            .security_qos_flags(0)
            .open(program)
            .map_err(crate::files::io_error)?;
        let file = SourceStamp::capture_open_resolved(program, file)?;
        let pin = Self { directories, file };
        pin.revalidate()?;
        Ok(pin)
    }

    /// Pin the executable and check its complete reviewed identity.
    pub fn capture_verified(
        expected: &nw_domain::records::FileIdentity,
        cancel: &CancellationToken,
    ) -> Result<Self> {
        let pin = Self::capture(Path::new(&expected.path))?;
        let actual = pin
            .file
            .identity_with_limit(cancel, 2 * 1024 * 1024 * 1024)?;
        if actual.bytes == "0" || &actual != expected {
            return Err(error(
                "COMPONENT_CHANGED",
                "Pinned executable differs from the review",
            ));
        }
        pin.revalidate()?;
        Ok(pin)
    }

    pub fn revalidate(&self) -> Result<()> {
        for directory in &self.directories {
            directory.revalidate()?;
        }
        self.file.revalidate()
    }

    #[cfg(target_arch = "x86_64")]
    pub(super) fn require_sha256(&self, expected: &[u8; 32]) -> Result<()> {
        let identity = self
            .file
            .identity_with_limit(&CancellationToken::new(), 2 * 1024 * 1024 * 1024)?;
        if identity.bytes == "0" || identity.sha256 != hex::encode(expected) {
            return Err(error(
                "INVOCATION_DENIED",
                "Pinned executable digest differs",
            ));
        }
        self.revalidate()
    }
}

impl MediaProcessSession {
    /// Keep the held input, executable, native Job and output operations in
    /// the session registry until the coordinator proves actual settlement.
    pub async fn spawn_seekable(
        input: File,
        invocation: SeekableInvocationSpec,
        stdout: StdoutMode,
        policy: SessionPolicy,
        charge: Box<dyn SessionCharge>,
        cancel: CancellationToken,
    ) -> SessionResult<Self> {
        Self::spawn_native(
            Some(StandardInput::File(input)),
            invocation,
            stdout,
            policy,
            charge,
            cancel,
            true,
        )
        .await
    }

    /// Own both a held readback file and its pinned ancestry through native settlement.
    pub async fn spawn_seekable_readback(
        file: File,
        parents: Vec<Arc<DirectoryStamp>>,
        invocation: SeekableInvocationSpec,
        stdout: StdoutMode,
        policy: SessionPolicy,
        charge: Box<dyn SessionCharge>,
        cancel: CancellationToken,
    ) -> SessionResult<Self> {
        Self::spawn_native(
            Some(StandardInput::Readback { file, parents }),
            invocation,
            stdout,
            policy,
            charge,
            cancel,
            true,
        )
        .await
    }

    async fn spawn_native(
        input: Option<StandardInput>,
        invocation: SeekableInvocationSpec,
        stdout: StdoutMode,
        policy: SessionPolicy,
        charge: Box<dyn SessionCharge>,
        cancel: CancellationToken,
        inherit_base_environment: bool,
    ) -> SessionResult<Self> {
        let preparation = native_preparation(input, invocation, stdout, inherit_base_environment);
        Self::spawn_prepared(preparation, policy, charge, cancel).await
    }

    async fn spawn_prepared(
        preparation: Preparation,
        policy: SessionPolicy,
        charge: Box<dyn SessionCharge>,
        cancel: CancellationToken,
    ) -> SessionResult<Self> {
        if preparation.invocation.compute.is_some() {
            drop(preparation);
            return Err(reject_unreserved_device(charge));
        }
        let client = admit_native(preparation, policy, charge, cancel)?;
        client.phase(true).await?;
        Ok(Self { client })
    }
}

fn native_preparation(
    file: Option<StandardInput>,
    invocation: SeekableInvocationSpec,
    stdout: StdoutMode,
    inherit_base_environment: bool,
) -> Preparation {
    Preparation {
        file,
        invocation,
        stdout,
        inherit_base_environment,
        #[cfg(target_arch = "x86_64")]
        nvenc_diagnostic: None,
        #[cfg(target_arch = "x86_64")]
        filter_diagnostic: None,
        #[cfg(all(test, target_arch = "x86_64"))]
        fixture: NativeFixture::default(),
        #[cfg(all(target_arch = "x86_64", feature = "wddm-preflight"))]
        wddm: None,
    }
}

fn admit_native(
    preparation: Preparation,
    policy: SessionPolicy,
    charge: Box<dyn SessionCharge>,
    cancel: CancellationToken,
) -> SessionResult<Client> {
    registry::admit(
        super::Preparation::Seekable(preparation),
        policy,
        charge,
        cancel,
    )
}

#[cfg(target_arch = "x86_64")]
fn is_verified_mirror(invocation: &SeekableInvocationSpec) -> bool {
    invocation.profile_id == nw_domain::avc_export::NativeNvencProfile::H264Cqp18VerifiedMirror.id()
}

#[cfg(target_arch = "x86_64")]
fn matches_verified_mirror_args(args: &[String]) -> bool {
    [
        ("-c:v", "h264_nvenc"),
        ("-profile:v", "high"),
        ("-pix_fmt", "cuda"),
        ("-rc", "constqp"),
        ("-qp", "18"),
        ("-init_hw_device", "cuda=qualified:0"),
        ("-filter_hw_device", "qualified"),
        (
            "-filter:v",
            "hflip,setsar=1/1:max=65535,format=nv12,hwupload",
        ),
        ("-max_pixels", "24576"),
        ("-frames:v", "7"),
        ("-fs", "1048576"),
    ]
    .into_iter()
    .all(|(flag, value)| {
        let mut options = args.windows(2).filter(|pair| pair[0] == flag);
        options.next().is_some_and(|pair| pair[1] == value) && options.next().is_none()
    })
}

#[cfg(target_arch = "x86_64")]
pub struct ReservedNvidiaRun {
    pub output: Result<RunOutput>,
    pub closure: Option<nw_domain::execution::NativeNvidiaClosure>,
    pub decode_closure: Option<nw_domain::preview::nvdec::NativeClosure>,
    closed: Option<ClosedSession>,
}

#[cfg(target_arch = "x86_64")]
impl ReservedNvidiaRun {
    /// Actual native closure from a successful run after releasing its marker.
    pub fn closed_session(&self) -> Option<&ClosedSession> {
        self.closed.as_ref()
    }
}

#[cfg(target_arch = "x86_64")]
impl MediaProcessSession {
    /// Transfer the sole unsubmitted owner into the existing native settlement path.
    pub async fn run_prepared_nvidia(
        input: crate::files::PinnedMediaSource,
        invocation: SeekableInvocationSpec,
        stdout: StdoutMode,
        policy: SessionPolicy,
        prepared: crate::claims::PreparedNvidiaEncode,
        charge: Box<dyn SessionCharge>,
        cancel: CancellationToken,
    ) -> Result<ReservedNvidiaRun> {
        Self::run_reserved_nvidia(
            Some(input),
            invocation,
            stdout,
            policy,
            prepared.into_reservation(),
            charge,
            cancel,
        )
        .await
    }

    /// This wrapper consumes the marker and owns the only admissible receipt.
    /// No independently created or previously closed session can release it.
    pub async fn run_reserved_nvidia(
        input: Option<crate::files::PinnedMediaSource>,
        invocation: SeekableInvocationSpec,
        stdout: StdoutMode,
        policy: SessionPolicy,
        reservation: crate::claims::NvidiaReservation,
        charge: Box<dyn SessionCharge>,
        cancel: CancellationToken,
    ) -> Result<ReservedNvidiaRun> {
        if !reservation.matches_invocation(
            input.is_some(),
            invocation
                .compute
                .as_ref()
                .map(|compute| compute.nvidia_device.as_str()),
            &invocation.executable_sha256,
            &invocation.profile_id,
        ) || !reservation.matches_decode_graph(&invocation.args)
            || !reservation.matches_cuda_transpose_graph(&invocation.args)
            || !reservation.matches_encode_graph(&invocation.args)
            || (is_verified_mirror(&invocation) && !matches_verified_mirror_args(&invocation.args))
            || (reservation.uses_cuda_transpose()
                && !filter_reconfiguration::matches_reviewed_options(&invocation.args))
        {
            return abandon_before_run(
                reservation,
                charge,
                policy,
                nvidia_observation::before_launch(error(
                    "INVOCATION_DENIED",
                    "The NVIDIA invocation differs from its reserved scope",
                )),
            )
            .await;
        }
        let (reservation, charge) = match reservation.reviewed_binding().cloned() {
            Some(binding) => {
                Self::observe_reserved_device(&binding, reservation, charge, cancel.child_token())
                    .await?
            }
            None => (reservation, charge),
        };
        Self::run_nvidia_session(
            input,
            invocation,
            stdout,
            policy,
            reservation,
            charge,
            cancel,
        )
        .await
    }

    #[cfg(test)]
    pub(crate) async fn run_nvidia_lifecycle_fixture(
        input: crate::files::PinnedMediaSource,
        invocation: SeekableInvocationSpec,
        stdout: StdoutMode,
        policy: SessionPolicy,
        reservation: crate::claims::NvidiaReservation,
        charge: Box<dyn SessionCharge>,
        fixture: (CancellationToken, tokio::sync::oneshot::Sender<()>, bool),
    ) -> Result<ReservedNvidiaRun> {
        let (cancel, admitted, fail_before_readers) = fixture;
        let mut preparation = native_preparation(
            Some(StandardInput::Frozen(Box::new(input))),
            invocation,
            stdout,
            true,
        );
        preparation.fixture.fail_before_readers = fail_before_readers;
        Self::run_nvidia_preparation(
            preparation,
            policy,
            reservation,
            charge,
            cancel,
            Some(admitted),
        )
        .await
    }

    async fn run_nvidia_session(
        input: Option<crate::files::PinnedMediaSource>,
        invocation: SeekableInvocationSpec,
        stdout: StdoutMode,
        policy: SessionPolicy,
        reservation: crate::claims::NvidiaReservation,
        charge: Box<dyn SessionCharge>,
        cancel: CancellationToken,
    ) -> Result<ReservedNvidiaRun> {
        let input = input.map(|source| StandardInput::Frozen(Box::new(source)));
        // The reservation, held source, executable digest and reviewed device
        // were all checked in run_reserved_nvidia before reaching this path.
        let observe = (invocation.profile_id
            == crate::claims::NvidiaReservationIdentity::PROFILE_ID
            || reservation.uses_cuda_transpose()
            || is_verified_mirror(&invocation))
            && invocation
                .args
                .windows(2)
                .any(|pair| pair[0] == "-c:v" && pair[1] == "h264_nvenc");
        let mut preparation = native_preparation(input, invocation, stdout, true);
        preparation.nvenc_diagnostic = observe.then(Arc::default);
        preparation.filter_diagnostic = reservation.uses_cuda_transpose().then(Arc::default);
        Self::run_nvidia_preparation(
            preparation,
            policy,
            reservation,
            charge,
            cancel,
            #[cfg(test)]
            None,
        )
        .await
    }

    async fn run_nvidia_preparation(
        preparation: Preparation,
        policy: SessionPolicy,
        reservation: crate::claims::NvidiaReservation,
        charge: Box<dyn SessionCharge>,
        cancel: CancellationToken,
        #[cfg(test)] admitted_signal: Option<tokio::sync::oneshot::Sender<()>>,
    ) -> Result<ReservedNvidiaRun> {
        let diagnostic = preparation
            .nvenc_diagnostic
            .as_ref()
            .map(|receipt| (receipt.clone(), cancel.clone()));
        let filter_diagnostic = preparation
            .filter_diagnostic
            .as_ref()
            .map(|receipt| (receipt.clone(), cancel.clone()));
        let nvidia_settlement::Settled {
            custody,
            admitted,
            outcome,
        } = nvidia_settlement::settle(
            admit_native(preparation, policy, charge, cancel),
            nvidia_settlement::Custody {
                reservation,
                query_charge: None,
            },
            #[cfg(test)]
            admitted_signal,
        )
        .await?;
        let proof_eligible = nvidia_settlement::marker_proof_eligible(&outcome);
        let settle = move |reservation: crate::claims::NvidiaReservation| {
            let (closed, output) = match outcome {
                Ok(done) => {
                    if !done.closed.child_spawned() {
                        return Err(error(
                            "SESSION_SETTLEMENT_UNCERTAIN",
                            "The GPU invocation has no process closure receipt",
                        ));
                    }
                    (done.closed, Ok(done.output))
                }
                Err(failure) => match failure.settlement {
                    Settlement::Closed(closed) if closed.failed_before_output_dispatch() => {
                        reservation.discard_failed_start(&closed)?;
                        return Ok(ReservedNvidiaRun {
                            output: Err(failure.cause),
                            closure: None,
                            decode_closure: None,
                            closed: None,
                        });
                    }
                    Settlement::Closed(closed) => (closed, Err(failure.cause)),
                    Settlement::Retained(_) => {
                        return Err(error(
                            "SESSION_SETTLEMENT_UNCERTAIN",
                            &format!(
                                "The owned NVIDIA session retained resources after {}",
                                failure.cause.code
                            ),
                        ));
                    }
                },
            };
            let identity = reservation.release(&closed)?;
            // For a spawned child, reservation release requires both output
            // workers, which start only after a successful native launch.
            // This also proves admission when a quick failure reaches the
            // spawn waiter before it returns the session handle.
            let native_cancellation = output
                .as_ref()
                .is_err_and(|cause| cause.code == "CANCELLED");
            use crate::claims::ClosureIdentity;
            let (closure, decode_closure) = match identity.filter(|_| closed.child_spawned()) {
                Some(ClosureIdentity::Encode {
                    job_id,
                    plan_sha256,
                }) => (
                    Some(nw_domain::execution::NativeNvidiaClosure {
                        job_id,
                        plan_sha256,
                        active_processes: 0,
                        outputs_joined: closed.outputs_joined(),
                        coordinator_joined: closed.coordinator_joined(),
                        reservation_released: true,
                        native_cancellation,
                    }),
                    None,
                ),
                Some(ClosureIdentity::DecodePreview {
                    observation_id,
                    graph_sha256,
                }) if admitted && output.is_ok() => (
                    None,
                    Some(nw_domain::preview::nvdec::NativeClosure {
                        observation_id,
                        graph_sha256,
                        active_processes: 0,
                        outputs_joined: closed.outputs_joined(),
                        coordinator_joined: closed.coordinator_joined(),
                        reservation_released: true,
                    }),
                ),
                _ => (None, None),
            };
            let output = output.map_err(|cause| {
                if cause.code == "PROCESS_FAILED"
                    && admitted
                    && closure.is_some()
                    && closed.native_child_settled()
                    && let Some((receipt, requested_cancel)) = diagnostic
                    && !requested_cancel.is_cancelled()
                    && let Some(failure) = receipt.confirmed()
                {
                    failure.into_error()
                } else {
                    cause
                }
            });
            let output = match (&closure, filter_diagnostic) {
                (Some(exact), Some((receipt, requested_cancel)))
                    if closed.native_child_settled() =>
                {
                    if requested_cancel.is_cancelled() {
                        output.and_then(|_| {
                            Err(error("CANCELLED", "The CUDA filter attempt was cancelled"))
                        })
                    } else {
                        receipt.invalidate(output, exact, closed.diagnostic_bytes())
                    }
                }
                (_, Some(_)) if output.is_ok() => Err(error(
                    "GPU_RESERVATION_UNCERTAIN",
                    "The CUDA filter process did not provide its native settlement evidence",
                )),
                _ => output,
            };
            let closed = (output.is_ok() && closed.native_child_settled()).then_some(closed);
            Ok(ReservedNvidiaRun {
                output,
                closure,
                decode_closure,
                closed,
            })
        };
        nvidia_settlement::settle_marker(
            custody.reservation,
            policy.cleanup_deadline(),
            proof_eligible,
            settle,
        )
        .await
    }
}

#[cfg(target_arch = "x86_64")]
async fn abandon_before_run<T: Send + 'static>(
    reservation: crate::claims::NvidiaReservation,
    mut charge: Box<dyn SessionCharge>,
    policy: SessionPolicy,
    failure: SessionFailure,
) -> Result<T> {
    let Settlement::Closed(closed) = failure.settlement else {
        charge.mark_uncertain();
        // Keep the durable marker. Dropping the OS lock cannot allow another
        // root to acquire a slot with an unresolved pre-encode child.
        return Err(error(
            "SESSION_SETTLEMENT_UNCERTAIN",
            "The selected NVIDIA device query did not settle",
        ));
    };
    if !nvidia_settlement::lifetime_proved(&closed) {
        charge.mark_uncertain();
        return Err(error(
            "GPU_RESERVATION_UNCERTAIN",
            "The selected NVIDIA device query lacks a complete native closure",
        ));
    }
    let cause = failure.cause;
    let proof_eligible = cause.code != "SESSION_CHARGE_CALLBACK_FAILED";
    nvidia_settlement::settle_marker(
        reservation,
        policy.cleanup_deadline(),
        proof_eligible,
        move |reservation| {
            // A device query closure carries no application media evidence.
            charge.release(&closed);
            if closed.failed_before_output_dispatch() {
                reservation.discard_failed_start(&closed)
            } else {
                reservation.release(&closed).map(drop)
            }
        },
    )
    .await?;
    Err(cause)
}

pub(super) async fn drive(
    shared: &Arc<Shared>,
    state: &mut CoordinatorState,
    preparation: Preparation,
) -> Result<()> {
    #[cfg(all(target_arch = "x86_64", feature = "wddm-preflight"))]
    let wddm = preparation.wddm;
    #[cfg(all(test, target_arch = "x86_64"))]
    let mut fixture = preparation.fixture;
    #[cfg(target_arch = "x86_64")]
    let nvenc_diagnostic = preparation.nvenc_diagnostic;
    #[cfg(target_arch = "x86_64")]
    let filter_diagnostic = preparation.filter_diagnostic;
    let Preparation {
        file,
        invocation,
        stdout,
        inherit_base_environment,
        ..
    } = preparation;
    #[cfg(all(test, target_arch = "x86_64"))]
    wait_for_fixture(fixture.before_spawn.take(), shared.id).await;
    if let Some(file) = &file
        && !file
            .file()
            .metadata()
            .map_err(crate::files::io_error)?
            .is_file()
    {
        return Err(error("INPUT_DENIED", "A held regular file is required"));
    }
    #[cfg(all(target_arch = "x86_64", feature = "wddm-preflight"))]
    {
        state.wddm = wddm.and_then(|request| probe::Observer::prepare(request, &invocation));
    }
    let SeekableInvocationSpec {
        program,
        args,
        executable_sha256,
        profile_id,
        compute,
    } = invocation;
    let executable = ExecutablePin::capture(&program)?;
    let invocation = PreparedInvocation::checked(
        program,
        args,
        executable_sha256,
        &profile_id,
        "<frozen literals; held stdin>",
        256,
        shared,
    )?;
    state.held = Some(Input {
        file,
        compute,
        inherit_base_environment,
        #[cfg(target_arch = "x86_64")]
        nvenc_diagnostic,
        #[cfg(target_arch = "x86_64")]
        filter_diagnostic,
        executable,
    });
    drive_invocation(
        shared,
        state,
        invocation,
        stdout,
        SeekableInvocationSpec::STDOUT_LIMIT,
        #[cfg(all(test, target_arch = "x86_64"))]
        fixture,
    )
    .await
}
