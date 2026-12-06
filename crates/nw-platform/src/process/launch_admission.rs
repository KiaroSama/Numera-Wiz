//! Order child launch against the dispatching owner's recovery and quarantine.
use super::{ProcessInput, SessionPolicy, child_environment};
use nw_domain::{DomainError, Result, records::FileIdentity};
#[cfg(windows)]
use process_wrap::tokio::JobObject;
#[cfg(unix)]
use process_wrap::tokio::ProcessGroup;
use process_wrap::tokio::{ChildWrapper, CommandWrap, KillOnDrop};
use std::{
    future::Future,
    path::Path,
    process::Stdio,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
};
use tokio::{
    process::Command,
    sync::{Mutex, MutexGuard, watch},
    time::Instant,
};
use tokio_util::sync::CancellationToken;

#[derive(Clone)]
pub struct OwnerLaunchAdmission {
    gate: Arc<Mutex<()>>,
    quarantined: Arc<AtomicBool>,
    recovered: Option<Arc<AtomicBool>>,
    nvidia_late_settlement: Option<Arc<NvidiaLateSettlement>>,
}

impl OwnerLaunchAdmission {
    /// Share the owner's launch gate with the proof that its cold scan finished.
    pub fn with_cold_recovery(
        gate: Arc<Mutex<()>>,
        quarantined: Arc<AtomicBool>,
        recovered: Arc<AtomicBool>,
    ) -> Self {
        Self {
            gate,
            quarantined,
            recovered: Some(recovered),
            nvidia_late_settlement: None,
        }
    }

    /// Bind the late native proof to one dispatch attempt.
    pub fn with_nvidia_late_settlement(mut self, settlement: Arc<NvidiaLateSettlement>) -> Self {
        drop(self.nvidia_late_settlement.replace(settlement));
        self
    }

    #[cfg(all(windows, target_arch = "x86_64"))]
    pub(super) fn retain_nvidia_phase(&self) -> Option<NvidiaLateProof> {
        let settlement = self.nvidia_late_settlement.as_ref()?;
        if settlement.retained.swap(true, Ordering::AcqRel) {
            settlement.outcome.send_replace(Some(Ok(false)));
            return None;
        }
        Some(NvidiaLateProof {
            settlement: settlement.clone(),
            result: None,
        })
    }

    pub async fn scope<T>(self, future: impl Future<Output = T>) -> T {
        OWNER.scope(self, future).await
    }
}

/// An opaque one-attempt witness of late native NVIDIA resource cleanup.
#[derive(Default)]
pub struct NvidiaLateSettlement {
    retained: AtomicBool,
    outcome: watch::Sender<Option<Result<bool>>>,
}

impl NvidiaLateSettlement {
    pub fn has_retained(&self) -> bool {
        self.retained.load(Ordering::Acquire)
    }

    /// Wait one native cleanup interval for the exact retained phase.
    /// Marker failure after native closure is reported independently of expiry.
    pub async fn wait(&self) -> Result<bool> {
        tokio::time::timeout(
            SessionPolicy::byte_fixture().cleanup_deadline(),
            self.wait_for_retained_outcome(),
        )
        .await
        .unwrap_or(Ok(false))
    }

    /// Observe final proof for this exact phase after a request's wait expires.
    /// Use only from an owner task that keeps the same admission fence.
    pub async fn wait_for_retained_outcome(&self) -> Result<bool> {
        if !self.has_retained() {
            return Ok(false);
        }
        let mut outcome = self.outcome.subscribe();
        let observed = outcome.wait_for(Option::is_some).await;
        match observed {
            Ok(proof) => proof.as_ref().cloned().unwrap_or(Ok(false)),
            Err(_) => Ok(false),
        }
    }
}

#[cfg(all(windows, target_arch = "x86_64"))]
pub(super) struct NvidiaLateProof {
    settlement: Arc<NvidiaLateSettlement>,
    result: Option<Result<bool>>,
}

#[cfg(all(windows, target_arch = "x86_64"))]
impl NvidiaLateProof {
    pub(super) fn prove(mut self, marker_cleanup: Result<()>) {
        self.result = Some(marker_cleanup.map(|()| true));
    }
}

#[cfg(all(windows, target_arch = "x86_64"))]
impl Drop for NvidiaLateProof {
    fn drop(&mut self) {
        self.settlement.outcome.send_if_modified(|outcome| {
            if outcome.is_some() {
                return false;
            }
            *outcome = Some(self.result.take().unwrap_or(Ok(false)));
            true
        });
    }
}

tokio::task_local! {
    static OWNER: OwnerLaunchAdmission;
}

pub(super) fn current() -> Option<OwnerLaunchAdmission> {
    OWNER.try_with(Clone::clone).ok()
}

/// Apply the dispatching owner's permanent admission gate to child launches in this future.
pub async fn with_owner_launch_admission<T>(
    gate: Arc<Mutex<()>>,
    quarantined: Arc<AtomicBool>,
    future: impl Future<Output = T>,
) -> T {
    OwnerLaunchAdmission {
        gate,
        quarantined,
        recovered: None,
        nvidia_late_settlement: None,
    }
    .scope(future)
    .await
}

pub fn owner_process_quarantined() -> DomainError {
    DomainError::new(
        "RESOURCE_LIMIT",
        "Execution capacity remains quarantined until owned-process reconciliation confirms termination",
    )
}

pub fn owner_process_recovery_pending() -> DomainError {
    let mut error = DomainError::new(
        "OWNER_BUSY",
        "Native execution is waiting for cold process recovery",
    );
    error.retryable = true;
    error
}

pub(super) async fn acquire<'a>(
    admission: Option<&'a OwnerLaunchAdmission>,
    cancel: &CancellationToken,
    cancelled: impl FnOnce() -> DomainError,
) -> Result<Option<MutexGuard<'a, ()>>> {
    let gate = if let Some(admission) = admission {
        Some(tokio::select! {
            biased;
            () = cancel.cancelled() => return Err(cancelled()),
            gate = admission.gate.lock() => gate,
        })
    } else {
        None
    };
    if cancel.is_cancelled() {
        return Err(cancelled());
    }
    if let Some(owner) = admission {
        if owner.quarantined.load(Ordering::Acquire) {
            return Err(owner_process_quarantined());
        }
        if owner
            .recovered
            .as_ref()
            .is_some_and(|ready| !ready.load(Ordering::Acquire))
        {
            return Err(owner_process_recovery_pending());
        }
    }
    Ok(gate)
}

fn cancelled_before_launch() -> DomainError {
    DomainError::new("CANCELLED", "Media stage cancelled before process launch")
}

fn timed_out_before_launch() -> DomainError {
    DomainError::new(
        "PROCESS_TIMEOUT",
        "The reviewed media stage deadline expired before launch",
    )
}

fn require_before_launch(cancel: &CancellationToken, deadline: Option<Instant>) -> Result<()> {
    if cancel.is_cancelled() {
        return Err(cancelled_before_launch());
    }
    if deadline.is_some_and(|stop| Instant::now() >= stop) {
        return Err(timed_out_before_launch());
    }
    Ok(())
}

fn launch_failure(error: std::io::Error) -> DomainError {
    DomainError::new("PROCESS_LAUNCH_FAILED", error.to_string())
}

#[cfg(windows)]
type VerifiedExecutable = super::media_session::ExecutablePin;
#[cfg(not(windows))]
type VerifiedExecutable = crate::files::SourceStamp;

fn capture_executable(
    expected: &FileIdentity,
    cancel: &CancellationToken,
) -> Result<VerifiedExecutable> {
    #[cfg(windows)]
    {
        VerifiedExecutable::capture_verified(expected, cancel)
    }
    #[cfg(not(windows))]
    {
        let stamp = VerifiedExecutable::capture_resolved(Path::new(&expected.path))?;
        let actual = stamp.identity_with_limit(cancel, 2 * 1024 * 1024 * 1024)?;
        if actual.bytes == "0" || &actual != expected {
            return Err(DomainError::new(
                "COMPONENT_CHANGED",
                "Launch executable differs from the reviewed identity",
            ));
        }
        Ok(stamp)
    }
}

async fn verify_executable(
    expected: &FileIdentity,
    deadline: Option<Instant>,
    cancel: &CancellationToken,
) -> Result<VerifiedExecutable> {
    let token = cancel.child_token();
    let owned = token.clone();
    let expected = expected.clone();
    let verification = tokio::task::spawn_blocking(move || capture_executable(&expected, &owned));
    let joined = tokio::select! {
        biased;
        () = cancel.cancelled() => Err(cancelled_before_launch()),
        result = async {
            match deadline {
                Some(stop) => tokio::time::timeout_at(stop, verification)
                    .await
                    .map_err(|_| timed_out_before_launch()),
                None => Ok(verification.await),
            }
        } => result,
    };
    token.cancel();
    joined?.map_err(|_| {
        DomainError::new(
            "PROCESS_LAUNCH_FAILED",
            "Executable verification worker failed",
        )
    })?
}

fn spawn_after_inheritance_admission<T>(
    cancel: &CancellationToken,
    deadline: Option<Instant>,
    #[cfg(windows)] acquire_inheritance: impl FnOnce() -> std::io::Result<
        std::sync::MutexGuard<'static, ()>,
    >,
    verify: impl FnOnce() -> Result<()>,
    spawn: impl FnOnce() -> std::io::Result<T>,
) -> Result<T> {
    #[cfg(windows)]
    let _inheritance = acquire_inheritance().map_err(|error| {
        if error.kind() == std::io::ErrorKind::TimedOut {
            // Expiring this wait cannot leave a child behind.
            DomainError::new("PROCESS_TIMEOUT", error.to_string())
        } else {
            launch_failure(error)
        }
    })?;
    require_before_launch(cancel, deadline)?;
    verify()?;
    require_before_launch(cancel, deadline)?;
    spawn().map_err(launch_failure)
}

pub(super) async fn spawn_owned(
    program: &Path,
    args: &[String],
    input: ProcessInput<'_>,
    deadline: Option<Instant>,
    cancel: &CancellationToken,
) -> Result<Box<dyn ChildWrapper>> {
    require_before_launch(cancel, deadline)?;
    let cwd = program.parent().ok_or_else(|| {
        DomainError::new(
            "COMPONENT_UNAVAILABLE",
            "Executable parent directory is required",
        )
    })?;
    tracing::info!(program=%program.display(),cwd=%cwd.display(),argv=?args,"stage.prepared");
    let mut command = Command::new(program);
    command
        .current_dir(cwd)
        .args(args)
        .stdin(input.stdin)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true);
    child_environment(&mut command, input.compute);
    let admission = current();
    let waiting = acquire(admission.as_ref(), cancel, cancelled_before_launch);
    let launch = match deadline {
        Some(stop) => tokio::time::timeout_at(stop, waiting).await.map_err(|_| {
            if cancel.is_cancelled() {
                cancelled_before_launch()
            } else {
                timed_out_before_launch()
            }
        })??,
        None => waiting.await?,
    };
    require_before_launch(cancel, deadline)?;
    let executable = if let Some(expected) = input.executable {
        Some(verify_executable(expected, deadline, cancel).await?)
    } else {
        None
    };
    let mut owned = CommandWrap::from(command);
    #[cfg(unix)]
    owned.wrap(ProcessGroup::leader());
    #[cfg(windows)]
    owned.wrap(JobObject);
    owned.wrap(KillOnDrop);
    let result = spawn_after_inheritance_admission(
        cancel,
        deadline,
        #[cfg(windows)]
        || super::windows_launch::acquire_launch_guard_before(deadline.map(Instant::into_std)),
        || {
            executable
                .as_ref()
                .map_or(Ok(()), VerifiedExecutable::revalidate)
        },
        || owned.spawn(),
    );
    drop(launch);
    result
}

#[cfg(all(test, windows))]
pub(super) fn cancelled_inheritance_wait_case() {
    let inheritance = super::acquire_launch_guard().unwrap();
    let cancel = CancellationToken::new();
    let waiter = cancel.child_token();
    let (started, ready) = std::sync::mpsc::channel();
    let launch = std::thread::spawn(move || {
        assert!(!waiter.is_cancelled());
        started.send(()).unwrap();
        spawn_after_inheritance_admission(
            &waiter,
            None,
            super::acquire_launch_guard,
            || panic!("Cancelled launch reached executable validation"),
            || {
                Err::<(), _>(std::io::Error::other(
                    "Cancelled launch reached its spawn callback",
                ))
            },
        )
    });
    ready
        .recv_timeout(std::time::Duration::from_secs(1))
        .unwrap();
    cancel.cancel();
    drop(inheritance);
    assert_eq!(launch.join().unwrap().unwrap_err().code, "CANCELLED");

    let cancel = CancellationToken::new();
    let message = "The launch wait expired";
    for (kind, expected_code) in [
        (std::io::ErrorKind::TimedOut, "PROCESS_TIMEOUT"),
        (std::io::ErrorKind::Other, "PROCESS_LAUNCH_FAILED"),
    ] {
        let blocked = spawn_after_inheritance_admission::<()>(
            &cancel,
            None,
            || Err(std::io::Error::new(kind, message)),
            || panic!("Inheritance guard failure reached executable validation"),
            || panic!("Inheritance guard failure reached the spawn callback"),
        )
        .unwrap_err();
        assert_eq!(blocked.code, expected_code);
        assert_eq!(blocked.message, message);
    }
    let failed = spawn_after_inheritance_admission(
        &cancel,
        None,
        super::acquire_launch_guard,
        || Ok(()),
        || Err::<(), _>(std::io::Error::new(std::io::ErrorKind::TimedOut, message)),
    )
    .unwrap_err();
    assert_eq!(failed.code, "PROCESS_LAUNCH_FAILED");
    assert_eq!(failed.message, message);
    let expired = spawn_after_inheritance_admission::<()>(
        &cancel,
        Some(Instant::now()),
        super::acquire_launch_guard,
        || panic!("An expired media stage reached executable validation"),
        || panic!("An expired media stage reached its spawn callback"),
    )
    .unwrap_err();
    assert_eq!(expired.code, "PROCESS_TIMEOUT");

    let unverified = spawn_after_inheritance_admission::<()>(
        &cancel,
        None,
        super::acquire_launch_guard,
        || {
            Err(DomainError::new(
                "COMPONENT_CHANGED",
                "The held executable changed",
            ))
        },
        || panic!("An unverified executable reached native spawn"),
    )
    .unwrap_err();
    assert_eq!(unverified.code, "COMPONENT_CHANGED");
}
