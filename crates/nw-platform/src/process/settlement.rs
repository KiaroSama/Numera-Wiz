//! Keep the reviewed clock running until the process and both readers settle.
use nw_domain::{DomainError, Result, execution::TERMINATION_GRACE_SECONDS};
use process_wrap::tokio::ChildWrapper;
use std::{future::Future, process::ExitStatus, time::Duration};
use tokio::{task::JoinError, time::Instant};
use tokio_util::sync::CancellationToken;

const DISABLED_POST_EXIT_DRAIN_GRACE: Duration = Duration::from_secs(5);

pub(super) type Capture = (Vec<u8>, u64);
pub(super) type ReaderResults = (
    std::result::Result<Result<Capture>, JoinError>,
    std::result::Result<std::io::Result<Capture>, JoinError>,
);

pub(super) async fn complete(
    child: &mut dyn ChildWrapper,
    readers: impl Future<Output = ReaderResults>,
    deadline: Option<Instant>,
    cancel: &CancellationToken,
    sink_cancel: &CancellationToken,
    output_failed: &CancellationToken,
) -> Result<(ExitStatus, Capture, Capture)> {
    let mut family = Family::new(child)?;
    let mut readers = std::pin::pin!(readers);
    let mut captured = None;
    let ordinary = async {
        family.observe_primary().await?;
        let drain = async {
            captured = Some(readers.as_mut().await);
            family.finish().await
        };
        if deadline.is_some() {
            return drain.await;
        }
        let drain_deadline = Instant::now() + DISABLED_POST_EXIT_DRAIN_GRACE;
        match tokio::time::timeout_at(drain_deadline, drain).await {
            Ok(Err(error)) => Err(error),
            Ok(Ok(status)) if Instant::now() < drain_deadline => Ok(status),
            _ => Err(DomainError::new(
                "PROCESS_TIMEOUT",
                "Owned process output exceeded its post-exit drain deadline",
            )),
        }
    };
    let result = tokio::select! {
        biased;
        () = cancel.cancelled() => Err(cancelled()),
        () = output_failed.cancelled() => Err(DomainError::new("PROCESS_OUTPUT_REJECTED", "The streamed consumer rejected stdout")),
        () = until(deadline) => Err(timed_out()),
        result = ordinary => result,
    };
    let result = result.and_then(|status| {
        if cancel.is_cancelled() {
            return Err(cancelled());
        }
        if deadline.is_some_and(|deadline| Instant::now() >= deadline) {
            return Err(timed_out());
        }
        Ok(status)
    });
    let status = match result {
        Ok(status) => status,
        Err(error) => {
            sink_cancel.cancel();
            let grace = Instant::now() + Duration::from_secs(TERMINATION_GRACE_SECONDS);
            let drain = async {
                if let Some(captured) = captured.take() {
                    return Ok(captured);
                }
                tokio::time::timeout_at(grace, readers).await
            };
            let (family, read) = tokio::join!(tokio::time::timeout_at(grace, family.stop()), drain);
            let error = if error.code == "PROCESS_OUTPUT_REJECTED" {
                read.as_ref()
                    .ok()
                    .and_then(|(out, _)| out.as_ref().ok())
                    .and_then(|out| out.as_ref().err())
                    .cloned()
                    .unwrap_or(error)
            } else {
                error
            };
            family
                .map_err(|_| {
                    uncertain(format!(
                        "{error}. Process family cleanup exceeded its deadline"
                    ))
                })?
                .map_err(|closure| uncertain(format!("{error}. {}", closure.message)))?;
            let (out, err) =
                read.map_err(|_| capture_error("Output readers exceeded their cleanup deadline"))?;
            let _ = out.map_err(capture_error)?;
            let _ = err.map_err(capture_error)?;
            return Err(error);
        }
    };
    let (out, err) = captured.expect("Ordinary settlement joins both readers");
    Ok((
        status,
        out.map_err(capture_error)??,
        err.map_err(capture_error)?.map_err(capture_error)?,
    ))
}

async fn until(deadline: Option<Instant>) {
    match deadline {
        Some(deadline) => tokio::time::sleep_until(deadline).await,
        None => std::future::pending::<()>().await,
    }
}

fn capture_error(error: impl ToString) -> DomainError {
    DomainError::new("PROCESS_CAPTURE_FAILED", error.to_string())
}

fn cancelled() -> DomainError {
    DomainError::new("CANCELLED", "Owned process stage was cancelled")
}

fn timed_out() -> DomainError {
    DomainError::new(
        "PROCESS_TIMEOUT",
        "Owned process stage exceeded its reviewed deadline",
    )
}

fn uncertain(error: impl ToString) -> DomainError {
    DomainError::new("TREE_TERMINATION_UNCERTAIN", error.to_string())
}

struct Family<'a> {
    child: &'a mut dyn ChildWrapper,
    #[cfg(unix)]
    status: Option<ExitStatus>,
    #[cfg(unix)]
    group: rustix::process::Pid,
    #[cfg(unix)]
    signaled: bool,
}

impl<'a> Family<'a> {
    fn new(child: &'a mut dyn ChildWrapper) -> Result<Self> {
        #[cfg(unix)]
        let group = child
            .id()
            .and_then(|value| i32::try_from(value).ok())
            .and_then(rustix::process::Pid::from_raw)
            .ok_or_else(|| uncertain("Owned primary process identity is missing"))?;
        Ok(Self {
            child,
            #[cfg(unix)]
            status: None,
            #[cfg(unix)]
            group,
            #[cfg(unix)]
            signaled: false,
        })
    }

    #[cfg(unix)]
    fn primary_exited(&self) -> rustix::io::Result<bool> {
        use rustix::process::{WaitId, WaitIdOptions, waitid};
        waitid(
            WaitId::Pid(self.group),
            WaitIdOptions::EXITED | WaitIdOptions::NOHANG | WaitIdOptions::NOWAIT,
        )
        .map(|observed| observed.is_some())
    }

    #[cfg(unix)]
    async fn observe_primary(&mut self) -> Result<()> {
        while !self
            .primary_exited()
            .map_err(|error| DomainError::new("PROCESS_WAIT_FAILED", error.to_string()))?
        {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        Ok(())
    }

    #[cfg(windows)]
    async fn observe_primary(&mut self) -> Result<()> {
        // The inner process exits independently of its wrapping Job's notifications.
        self.child
            .inner_mut()
            .wait()
            .await
            .map(|_| ())
            .map_err(|error| DomainError::new("PROCESS_WAIT_FAILED", error.to_string()))
    }

    #[cfg(unix)]
    async fn finish(&mut self) -> Result<ExitStatus> {
        self.stop().await?;
        self.status
            .ok_or_else(|| uncertain("Owned primary exit is missing"))
    }

    #[cfg(windows)]
    async fn finish(&mut self) -> Result<ExitStatus> {
        self.child
            .wait()
            .await
            .map_err(|error| DomainError::new("PROCESS_WAIT_FAILED", error.to_string()))
    }

    #[cfg(unix)]
    async fn stop(&mut self) -> Result<()> {
        use rustix::{io::Errno, process::test_kill_process_group};
        while !self.signal()? {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        if self.status.is_none() {
            self.status = Some(self.child.inner_mut().wait().await.map_err(uncertain)?);
        }
        loop {
            match test_kill_process_group(self.group) {
                Err(Errno::SRCH) => return Ok(()),
                Ok(()) => {}
                #[cfg(target_os = "macos")]
                Err(Errno::PERM) => {}
                Err(error) => return Err(uncertain(error)),
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    }

    #[cfg(unix)]
    fn signal(&mut self) -> Result<bool> {
        use rustix::{
            io::Errno,
            process::{Signal, kill_process_group},
        };
        if !self.signaled {
            // Reconfirm the exact waitable leader before the last destructive group operation.
            let _primary_exited = self.primary_exited().map_err(uncertain)?;
            match kill_process_group(self.group, Signal::KILL) {
                Ok(()) | Err(Errno::SRCH) => self.signaled = true,
                // XNU can skip a zombie that exited after the waitid observation.
                #[cfg(target_os = "macos")]
                Err(Errno::PERM) => self.signaled = _primary_exited,
                Err(error) => return Err(uncertain(error)),
            }
        }
        Ok(self.signaled)
    }

    #[cfg(windows)]
    async fn stop(&mut self) -> Result<()> {
        // The exact Job handle remains held after the primary exits. The wrapper's
        // completion notification alone cannot prove that its active process count is zero.
        self.child.start_kill().map_err(uncertain)?;
        self.child.inner_mut().wait().await.map_err(uncertain)?;
        Err(uncertain(
            "The stopped Windows Job did not provide empty-family accounting",
        ))
    }
}

#[cfg(unix)]
impl Drop for Family<'_> {
    fn drop(&mut self) {
        let _ = self.signal();
    }
}
