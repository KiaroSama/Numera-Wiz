//! Order actual child launch against the dispatching owner's quarantine.
use super::{ProcessInput, child_environment};
use nw_domain::{DomainError, Result};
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
    sync::{Mutex, MutexGuard},
};
use tokio_util::sync::CancellationToken;

#[derive(Clone)]
pub(super) struct OwnerLaunchAdmission {
    gate: Arc<Mutex<()>>,
    quarantined: Arc<AtomicBool>,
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
    OWNER
        .scope(OwnerLaunchAdmission { gate, quarantined }, future)
        .await
}

pub fn owner_process_quarantined() -> DomainError {
    DomainError::new(
        "RESOURCE_LIMIT",
        "Execution capacity remains quarantined until owned-process reconciliation confirms termination",
    )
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
    if admission.is_some_and(|owner| owner.quarantined.load(Ordering::Acquire)) {
        return Err(owner_process_quarantined());
    }
    Ok(gate)
}

fn cancelled_before_launch() -> DomainError {
    DomainError::new("CANCELLED", "Media stage cancelled before process launch")
}

fn launch_failure(error: std::io::Error) -> DomainError {
    DomainError::new("PROCESS_LAUNCH_FAILED", error.to_string())
}

fn spawn_after_inheritance_admission<T>(
    cancel: &CancellationToken,
    spawn: impl FnOnce() -> std::io::Result<T>,
) -> Result<T> {
    #[cfg(windows)]
    let _inheritance = super::acquire_launch_guard().map_err(launch_failure)?;
    if cancel.is_cancelled() {
        return Err(cancelled_before_launch());
    }
    spawn().map_err(launch_failure)
}

pub(super) async fn spawn_owned(
    program: &Path,
    args: &[String],
    input: ProcessInput<'_>,
    cancel: &CancellationToken,
) -> Result<Box<dyn ChildWrapper>> {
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
    let launch = acquire(admission.as_ref(), cancel, cancelled_before_launch).await?;
    let mut owned = CommandWrap::from(command);
    #[cfg(unix)]
    owned.wrap(ProcessGroup::leader());
    #[cfg(windows)]
    owned.wrap(JobObject);
    owned.wrap(KillOnDrop);
    let result = spawn_after_inheritance_admission(cancel, || owned.spawn());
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
        spawn_after_inheritance_admission(&waiter, || {
            Err::<(), _>(std::io::Error::other(
                "Cancelled launch reached its spawn callback",
            ))
        })
    });
    ready
        .recv_timeout(std::time::Duration::from_secs(1))
        .unwrap();
    cancel.cancel();
    drop(inheritance);
    assert_eq!(launch.join().unwrap().unwrap_err().code, "CANCELLED");
}
