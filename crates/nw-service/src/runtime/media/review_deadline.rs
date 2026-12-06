//! Bound cooperative work while keeping the ordinary media supervisor alive through settlement.
use nw_domain::{DomainError, Result};
use std::time::Instant;
use tokio_util::{sync::CancellationToken, task::AbortOnDropHandle};

pub(super) struct ReviewDeadline<'a> {
    deadline: Instant,
    caller: &'a CancellationToken,
    phase: CancellationToken,
    _timer: AbortOnDropHandle<()>,
}

impl<'a> ReviewDeadline<'a> {
    pub(super) fn new(deadline: Instant, caller: &'a CancellationToken) -> Self {
        let phase = caller.child_token();
        let timeout = phase.clone();
        let timer = AbortOnDropHandle::new(tokio::spawn(async move {
            tokio::time::sleep_until(deadline.into()).await;
            timeout.cancel();
        }));
        Self {
            deadline,
            caller,
            phase,
            _timer: timer,
        }
    }

    pub(super) fn phase(&self) -> &CancellationToken {
        &self.phase
    }

    pub(super) fn check(&self) -> Result<()> {
        if self.caller.is_cancelled() {
            return Err(DomainError::new("CANCELLED", "Media review cancelled"));
        }
        if Instant::now() >= self.deadline {
            return Err(DomainError::new(
                "RESOURCE_LIMIT",
                "Media review exceeds its 30-second admission",
            ));
        }
        Ok(())
    }

    pub(super) fn settled<T>(&self, result: Result<T>) -> Result<T> {
        match result {
            Err(error) if error.code != "CANCELLED" => Err(error),
            result => {
                self.check()?;
                result
            }
        }
    }
}

#[cfg(test)]
pub(in crate::runtime) async fn exercise_media_review_deadline() {
    use std::time::Duration;

    let fixture = tempfile::tempdir().unwrap();
    let source = fixture.path().join("identity.bin");
    std::fs::write(&source, b"media review identity").unwrap();

    let caller = CancellationToken::new();
    let active = ReviewDeadline::new(Instant::now() + Duration::from_secs(30), &caller);
    active
        .settled(nw_platform::files::identity(&source, active.phase()))
        .unwrap();

    let expired = ReviewDeadline::new(Instant::now() + Duration::from_millis(5), &caller);
    tokio::time::timeout(Duration::from_secs(3), expired.phase().cancelled())
        .await
        .unwrap();
    assert!(!caller.is_cancelled());
    assert!(!active.phase().is_cancelled());

    let identity = nw_platform::files::identity(&source, expired.phase());
    assert_eq!(identity.as_ref().unwrap_err().code, "CANCELLED");
    assert_eq!(
        expired.settled(identity).unwrap_err().code,
        "RESOURCE_LIMIT"
    );
    assert_eq!(expired.settled(Ok(())).unwrap_err().code, "RESOURCE_LIMIT");
    let uncertain = DomainError::new("TREE_TERMINATION_UNCERTAIN", "Fixture closure uncertain");
    assert_eq!(
        expired.settled::<()>(Err(uncertain)).unwrap_err().code,
        "TREE_TERMINATION_UNCERTAIN"
    );

    caller.cancel();
    assert!(active.phase().is_cancelled());
    assert_eq!(active.settled(Ok(())).unwrap_err().code, "CANCELLED");
}
