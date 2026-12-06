//! Owned byte transport primitive. No media or publication verification is implied.
mod coordinator;
#[cfg(windows)]
mod held;
mod owned_child;
mod registry;
pub use super::input_relay::{ByteInput, PumpReceipt, RelayInputId};
use super::{RunOutput, input_relay::OwnedInputRelaySet, launch_admission};
use crate::files::{DirectoryStamp, SourceStamp};
#[cfg(test)]
pub(crate) use coordinator::direct_cases;
#[cfg(test)]
use coordinator::preparation_cases;
use coordinator::{CoordinatorDone, coordinator};
#[cfg(windows)]
use coordinator::{CoordinatorState, drive_invocation};
#[cfg(all(windows, not(target_arch = "x86_64")))]
pub(super) use held::ExecutablePin;
#[cfg(windows)]
pub use held::SeekableInvocationSpec;
#[cfg(all(windows, target_arch = "x86_64", feature = "wddm-preflight"))]
pub use held::probe::{WddmCapture, WddmPreflightTarget};
#[cfg(all(windows, target_arch = "x86_64"))]
pub use held::{ExecutablePin, ReservedNvidiaRun};
use nw_domain::{DomainError, Result};
use owned_child::OwnedChild;
#[cfg(all(windows, target_arch = "x86_64"))]
pub use owned_child::{
    NativeFrameProbe, NativeFrameReadback, NativeReadyOwnerJob, NativeWindowObservation,
    observe_native_window,
};
use sha2::{Digest, Sha256};
use std::{
    future::Future,
    io::Read,
    mem::ManuallyDrop,
    path::PathBuf,
    pin::Pin,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering},
    },
    time::{Duration, Instant},
};
use tokio_util::sync::CancellationToken;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SessionId(u64);
impl SessionId {
    pub fn get(self) -> u64 {
        self.0
    }
}
pub enum SessionArg {
    Literal(String),
    Input(RelayInputId),
}
pub struct InvocationSpec {
    pub program: PathBuf,
    pub args: Vec<SessionArg>,
    pub executable_sha256: [u8; 32],
    pub profile_id: String,
}
impl InvocationSpec {
    fn validate(&self) -> Result<()> {
        if !self.program.is_absolute()
            || self.args.len() > 64
            || self.profile_id.is_empty()
            || self.profile_id.len() > 128
            || !self.profile_id.is_ascii()
            || self.profile_id.contains('\0')
        {
            return Err(error(
                "INVOCATION_DENIED",
                "Invalid executable, profile or argument bounds",
            ));
        }
        let mut bytes = 0usize;
        let mut seen = [false; 2];
        for arg in &self.args {
            match arg {
                SessionArg::Literal(value) => {
                    bytes = bytes
                        .checked_add(value.len())
                        .ok_or_else(|| error("RESOURCE_LIMIT", "Argument count overflow"))?;
                    if bytes > 16 * 1024 || value.contains('\0') {
                        return Err(error(
                            "INVOCATION_DENIED",
                            "Argument text exceeds its bound",
                        ));
                    }
                }
                SessionArg::Input(RelayInputId(id)) => {
                    if *id > 1 || seen[usize::from(*id)] {
                        return Err(error(
                            "INVOCATION_DENIED",
                            "Duplicate or unknown input placeholder",
                        ));
                    }
                    seen[usize::from(*id)] = true;
                }
            }
        }
        if seen != [true, true] {
            return Err(error(
                "INVOCATION_DENIED",
                "Exactly two input placeholders are required",
            ));
        }
        Ok(())
    }
}
#[derive(Clone, Copy)]
pub struct SessionPolicy {
    execution: Option<Duration>,
}
impl SessionPolicy {
    pub fn byte_fixture() -> Self {
        Self {
            execution: Some(Duration::from_secs(5)),
        }
    }
    pub fn with_stage_deadline(
        mut self,
        deadline: nw_domain::execution::DeadlinePolicy,
    ) -> Result<Self> {
        self.execution = deadline.duration()?;
        Ok(self)
    }
    pub fn execution_deadline(&self) -> Option<Duration> {
        self.execution
    }
    pub fn preparation_deadline(&self) -> Duration {
        Duration::from_secs(2)
    }
    pub fn cleanup_deadline(&self) -> Duration {
        Duration::from_secs(3)
    }
}
pub type SinkFuture<'a> = Pin<Box<dyn Future<Output = Result<()>> + Send + 'a>>;
/// Methods and future polling must not block the coordinator's thread. Futures
/// must be cancellation-safe: no detached work or native ownership may outlive
/// a dropped write/finish future. Destructors obey the same nonblocking and
/// no-detached-native-ownership contract. Accepted bytes are not verified media.
pub trait AsyncChunkSink: Send + 'static {
    fn write<'a>(&'a mut self, bytes: &'a [u8]) -> SinkFuture<'a>;
    fn finish(&mut self) -> SinkFuture<'_>;
}
pub enum StdoutMode {
    Capture {
        limit: usize,
    },
    Binary {
        sink: Box<dyn AsyncChunkSink>,
        byte_limit: u64,
    },
}
/// Internal ownership callbacks must be nonblocking, nonreentrant and must not
/// panic. A consuming release is called only after actual resource settlement.
pub trait SessionCharge: Send + 'static {
    fn mark_uncertain(&mut self);
    fn release(self: Box<Self>, closed: &ClosedSession);
}
pub struct PreparedRelays {
    client: Client,
}
pub struct MediaProcessSession {
    client: Client,
}
pub struct ClosedSession {
    facts: Box<ClosedFacts>,
}
struct ClosedFacts {
    id: SessionId,
    pumps: [PumpReceipt; 2],
    child_spawned: bool,
    child_reaped: bool,
    outputs_joined: bool,
    #[cfg(all(windows, target_arch = "x86_64"))]
    failed_before_output_dispatch: bool,
    namespace_cleaned: bool,
    coordinator_joined: bool,
    stdout_bytes: u64,
    diagnostic_bytes: u64,
}
impl ClosedSession {
    fn empty(id: SessionId) -> Self {
        Self {
            facts: Box::new(ClosedFacts {
                id,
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
                coordinator_joined: false,
                stdout_bytes: 0,
                diagnostic_bytes: 0,
            }),
        }
    }
    pub fn id(&self) -> SessionId {
        self.facts.id
    }
    pub fn pumps(&self) -> &[PumpReceipt; 2] {
        &self.facts.pumps
    }
    pub fn child_spawned(&self) -> bool {
        self.facts.child_spawned
    }
    pub fn child_reaped(&self) -> bool {
        self.facts.child_reaped
    }
    pub fn outputs_joined(&self) -> bool {
        self.facts.outputs_joined
    }
    #[cfg(all(windows, target_arch = "x86_64"))]
    /// A settled native failure with no dispatched output reader.
    pub fn failed_before_output_dispatch(&self) -> bool {
        self.facts.failed_before_output_dispatch
            && self.child_spawned()
            && self.child_reaped()
            && !self.outputs_joined()
            && self.namespace_cleaned()
            && self.coordinator_joined()
    }
    #[cfg(all(windows, target_arch = "x86_64"))]
    fn native_child_settled(&self) -> bool {
        self.child_spawned()
            && self.child_reaped()
            && self.outputs_joined()
            && self.namespace_cleaned()
            && self.coordinator_joined()
    }
    pub fn namespace_cleaned(&self) -> bool {
        self.facts.namespace_cleaned
    }
    pub fn coordinator_joined(&self) -> bool {
        self.facts.coordinator_joined
    }
    pub fn stdout_bytes(&self) -> u64 {
        self.facts.stdout_bytes
    }
    pub fn diagnostic_bytes(&self) -> u64 {
        self.facts.diagnostic_bytes
    }
    pub fn namespace_kind(&self) -> &'static str {
        if cfg!(windows) {
            "NativeSingleInstancePipes"
        } else {
            "HeldDirectoryFifos"
        }
    }
}
pub struct SessionOutput {
    pub output: RunOutput,
    pub closed: ClosedSession,
}
pub enum Settlement {
    Closed(ClosedSession),
    Retained(SessionId),
}
pub struct SessionFailure {
    pub cause: DomainError,
    pub settlement: Settlement,
}

#[cfg(windows)]
fn reject_unreserved_device(charge: Box<dyn SessionCharge>) -> SessionFailure {
    let closed = ClosedSession::empty(SessionId(0));
    let released =
        std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| charge.release(&closed)));
    let cause = if released.is_ok() {
        error(
            "INVOCATION_DENIED",
            "NVIDIA device visibility requires a reserved native invocation",
        )
    } else {
        error(
            "SESSION_CHARGE_CALLBACK_FAILED",
            "Unreserved device rejection could not release its charge",
        )
    };
    SessionFailure {
        cause,
        settlement: Settlement::Closed(closed),
    }
}
pub type SessionResult<T> = std::result::Result<T, SessionFailure>;
#[derive(Default)]
pub struct RegistryStatus {
    admitted: usize,
    retained: usize,
    coordinator_threads: usize,
    input_threads: usize,
    charged_bytes: u64,
    closed_unjoined: usize,
}
impl RegistryStatus {
    pub fn admitted(&self) -> usize {
        self.admitted
    }
    pub fn retained(&self) -> usize {
        self.retained
    }
    pub fn coordinator_threads(&self) -> usize {
        self.coordinator_threads
    }
    pub fn input_threads(&self) -> usize {
        self.input_threads
    }
    pub fn charged_bytes(&self) -> u64 {
        self.charged_bytes
    }
    pub fn closed_unjoined(&self) -> usize {
        self.closed_unjoined
    }
}
pub fn reconcile_finished_sessions() -> Result<usize> {
    registry::reconcile()
}
pub fn session_registry_status() -> RegistryStatus {
    registry::status()
}
#[cfg(test)]
pub(crate) fn foundation_cases() {
    registry::foundation_cases();
    preparation_cases();
    #[cfg(all(windows, target_arch = "x86_64"))]
    {
        owned_child::readback_cases();
        owned_child::custody_cases();
    }
}
#[cfg(test)]
#[path = "../bin/nw-process-fixture/relay.rs"]
mod direct_fixture;
fn error(code: &str, message: &str) -> DomainError {
    DomainError::new(code, message)
}
fn lock<T>(value: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    value
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}
#[cfg(test)]
enum PreparationControl {
    Pause(Arc<AtomicBool>),
    AfterFirst(bool),
}
enum Preparation {
    Relays(Box<[ByteInput; 2]>, DirectoryStamp),
    #[cfg(windows)]
    Seekable(held::Preparation),
}

struct Mailbox {
    preparation: Option<Preparation>,
    invocation: Option<(InvocationSpec, StdoutMode)>,
    ready: bool,
    spawned: bool,
    cause: Option<DomainError>,
    finished: Option<SessionResult<SessionOutput>>,
    #[cfg(test)]
    direct: bool,
    #[cfg(test)]
    endpoints: Option<[String; 2]>,
    #[cfg(test)]
    preparation_control: Option<PreparationControl>,
}
struct Shared {
    id: SessionId,
    policy: SessionPolicy,
    cancel: CancellationToken,
    launch_admission: Option<launch_admission::OwnerLaunchAdmission>,
    registered: AtomicBool,
    retained: AtomicBool,
    input_threads: Arc<AtomicUsize>,
    stdout_bytes: AtomicU64,
    diagnostic_bytes: AtomicU64,
    mailbox: Mutex<Mailbox>,
}
impl Shared {
    fn new(
        id: SessionId,
        policy: SessionPolicy,
        cancel: CancellationToken,
        preparation: Preparation,
    ) -> Self {
        Self {
            id,
            policy,
            cancel: cancel.child_token(),
            launch_admission: launch_admission::current(),
            registered: AtomicBool::new(false),
            retained: AtomicBool::new(false),
            input_threads: Arc::new(AtomicUsize::new(0)),
            stdout_bytes: AtomicU64::new(0),
            diagnostic_bytes: AtomicU64::new(0),
            mailbox: Mutex::new(Mailbox {
                preparation: Some(preparation),
                invocation: None,
                ready: false,
                spawned: false,
                cause: None,
                finished: None,
                #[cfg(test)]
                direct: false,
                #[cfg(test)]
                endpoints: None,
                #[cfg(test)]
                preparation_control: None,
            }),
        }
    }
    fn fail(&self, cause: DomainError) {
        let mut mailbox = lock(&self.mailbox);
        let late_execution_deadline = cause.code == "PROCESS_TIMEOUT"
            && mailbox
                .cause
                .as_ref()
                .is_some_and(|recorded| recorded.code == "CANCELLED");
        if !late_execution_deadline {
            super::input_relay::record_failure(&mut mailbox.cause, &cause);
        }
        self.cancel.cancel();
    }
    fn cause(&self) -> DomainError {
        lock(&self.mailbox)
            .cause
            .clone()
            .unwrap_or_else(|| error("CANCELLED", "Owned byte session cancelled"))
    }
}
struct Client {
    shared: Arc<Shared>,
    armed: bool,
}
impl Drop for Client {
    fn drop(&mut self) {
        if self.armed {
            self.shared.cancel.cancel();
        }
    }
}
impl Client {
    fn retained(&self) -> SessionFailure {
        self.shared.cancel.cancel();
        let callback_failed = registry::uncertain(self.shared.id);
        let cause = if callback_failed {
            error(
                "SESSION_CHARGE_CALLBACK_FAILED",
                &format!(
                    "Charge mark panicked; retained session cause: {}",
                    self.shared.cause().code
                ),
            )
        } else {
            self.shared.cause()
        };
        SessionFailure {
            cause,
            settlement: Settlement::Retained(self.shared.id),
        }
    }
    fn take_preparation_failure(mailbox: &mut Mailbox) -> Option<SessionFailure> {
        if mailbox
            .finished
            .as_ref()
            .is_some_and(std::result::Result::is_err)
            && let Some(Err(failure)) = mailbox.finished.take()
        {
            return Some(failure);
        }
        None
    }

    fn finish_at_preparation_deadline(&self) -> SessionFailure {
        self.shared.fail(error(
            "SESSION_PREPARATION_TIMEOUT",
            "Preparation response deadline expired",
        ));
        let retained = self.retained();
        Self::take_preparation_failure(&mut lock(&self.shared.mailbox)).unwrap_or(retained)
    }

    async fn phase(&self, spawned: bool) -> SessionResult<()> {
        let stop = Instant::now() + self.shared.policy.preparation_deadline();
        loop {
            let _ = registry::reconcile();
            {
                let mut mailbox = lock(&self.shared.mailbox);
                if let Some(failure) = Self::take_preparation_failure(&mut mailbox) {
                    return Err(failure);
                }
                if if spawned {
                    mailbox.spawned
                } else {
                    mailbox.ready
                } {
                    return Ok(());
                }
            }
            if Instant::now() >= stop {
                return Err(self.finish_at_preparation_deadline());
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    }
    fn take_finished(&mut self) -> Option<SessionResult<SessionOutput>> {
        let result = lock(&self.shared.mailbox).finished.take();
        if result.is_some() {
            self.armed = false;
        }
        result
    }

    fn finish_at_cleanup_deadline(&mut self) -> SessionResult<SessionOutput> {
        let retained = self.retained();
        // Reconciliation publishes the joined result as it retires the slot.
        self.take_finished().unwrap_or(Err(retained))
    }

    async fn finish(&mut self) -> SessionResult<SessionOutput> {
        let execution = self.shared.policy.execution;
        let started = Instant::now();
        let mut cleanup = None;
        loop {
            let _ = registry::reconcile();
            if let Some(result) = self.take_finished() {
                return result;
            }
            if execution.is_some_and(|limit| started.elapsed() >= limit) {
                self.shared.fail(error(
                    "PROCESS_TIMEOUT",
                    "Owned byte execution deadline expired",
                ));
            }
            if self.shared.cancel.is_cancelled() {
                let stop = *cleanup
                    .get_or_insert_with(|| Instant::now() + self.shared.policy.cleanup_deadline());
                if Instant::now() >= stop {
                    return self.finish_at_cleanup_deadline();
                }
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    }
}
impl PreparedRelays {
    pub async fn prepare(
        inputs: [ByteInput; 2],
        parent: DirectoryStamp,
        policy: SessionPolicy,
        charge: Box<dyn SessionCharge>,
        cancel: CancellationToken,
    ) -> SessionResult<Self> {
        let client = registry::admit(
            Preparation::Relays(Box::new(inputs), parent),
            policy,
            charge,
            cancel,
        )?;
        Self::from_client(client).await
    }
    async fn from_client(client: Client) -> SessionResult<Self> {
        client.phase(false).await?;
        Ok(Self { client })
    }
}
impl MediaProcessSession {
    pub async fn spawn(
        prepared: PreparedRelays,
        invocation: InvocationSpec,
        stdout: StdoutMode,
    ) -> SessionResult<Self> {
        let mut client = prepared.client;
        if let Err(cause) = invocation.validate() {
            client.shared.fail(cause);
            return match client.finish().await {
                Err(failure) => Err(failure),
                Ok(done) => Err(SessionFailure {
                    cause: error("INVOCATION_DENIED", "Rejected invocation settled"),
                    settlement: Settlement::Closed(done.closed),
                }),
            };
        }
        lock(&client.shared.mailbox).invocation = Some((invocation, stdout));
        client.phase(true).await?;
        Ok(Self { client })
    }
    pub async fn finish(mut self) -> SessionResult<SessionOutput> {
        self.client.finish().await
    }
    pub async fn cancel_and_finish(mut self) -> SessionResult<SessionOutput> {
        self.client.shared.cancel.cancel();
        self.client.finish().await
    }
    pub fn id(&self) -> SessionId {
        self.client.shared.id
    }
}

struct PreparedInvocation {
    program: PathBuf,
    args: Vec<String>,
    executable: SourceStamp,
}
impl PreparedInvocation {
    fn new(spec: InvocationSpec, endpoints: &[String; 2], shared: &Shared) -> Result<Self> {
        let mut seen = [false; 2];
        let mut args = Vec::with_capacity(spec.args.len().min(64));
        for argument in spec.args {
            let value = match argument {
                SessionArg::Literal(value) => value,
                SessionArg::Input(RelayInputId(id)) => {
                    let index = usize::from(id);
                    if index > 1 || seen[index] {
                        return Err(error(
                            "INVOCATION_DENIED",
                            "Duplicate or unknown input placeholder",
                        ));
                    }
                    seen[index] = true;
                    endpoints[index].clone()
                }
            };
            if args.len() == 64 {
                return Err(error("INVOCATION_DENIED", "Too many native arguments"));
            }
            args.push(value);
        }
        if seen != [true, true] {
            return Err(error(
                "INVOCATION_DENIED",
                "Exactly two input placeholders are required",
            ));
        }
        Self::checked(
            spec.program,
            args,
            spec.executable_sha256,
            &spec.profile_id,
            "<frozen literals; input-0; input-1>",
            64,
            shared,
        )
    }

    fn checked(
        program: PathBuf,
        args: Vec<String>,
        executable_sha256: [u8; 32],
        profile_id: &str,
        argument_scope: &str,
        argument_limit: usize,
        shared: &Shared,
    ) -> Result<Self> {
        if !program.is_absolute()
            || args.len() > argument_limit
            || profile_id.is_empty()
            || profile_id.len() > 128
            || !profile_id.is_ascii()
            || profile_id.contains('\0')
        {
            return Err(error(
                "INVOCATION_DENIED",
                "Invalid executable, profile or argument bounds",
            ));
        }
        let mut bytes = 0usize;
        for value in &args {
            bytes = bytes
                .checked_add(value.len())
                .ok_or_else(|| error("RESOURCE_LIMIT", "Argument count overflow"))?;
            if bytes > 16 * 1024 || value.contains('\0') {
                return Err(error(
                    "INVOCATION_DENIED",
                    "Argument text exceeds its bound",
                ));
            }
        }
        let stamp = SourceStamp::capture_resolved(&program).map_err(|_| {
            error(
                "PROCESS_LAUNCH_FAILED",
                "Executable is not an admitted regular file",
            )
        })?;
        let mut reader = stamp.try_clone_file()?;
        let mut buffer = [0; 8192];
        let mut hash = Sha256::new();
        let stop = Instant::now() + shared.policy.preparation_deadline();
        loop {
            if shared.cancel.is_cancelled() || Instant::now() >= stop {
                return Err(error(
                    "CANCELLED",
                    "Executable validation cancelled or expired",
                ));
            }
            let count = reader.read(&mut buffer).map_err(crate::files::io_error)?;
            if count == 0 {
                break;
            }
            hash.update(&buffer[..count]);
        }
        stamp.revalidate()?;
        let actual: [u8; 32] = hash.finalize().into();
        if actual != executable_sha256 {
            return Err(error("COMPONENT_UNAVAILABLE", "Executable hash changed"));
        }
        tracing::info!(program = %program.display(), profile = %profile_id, executable_sha256 = %hex::encode(actual), argv = argument_scope, "stage.prepared.private");
        Ok(Self {
            program,
            args,
            executable: stamp,
        })
    }
}
