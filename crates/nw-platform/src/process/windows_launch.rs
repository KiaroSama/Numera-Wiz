//! Serialize the Windows stdio inheritance window across all launch sites.
use std::time::{Duration, Instant};

static PROCESS_LAUNCH_GATE: std::sync::Mutex<()> = std::sync::Mutex::new(());
pub(super) static INHERITANCE_UNCERTAIN: std::sync::atomic::AtomicBool =
    std::sync::atomic::AtomicBool::new(false);

pub(super) fn acquire_launch_guard() -> std::io::Result<std::sync::MutexGuard<'static, ()>> {
    acquire_launch_guard_before(None)
}

pub(super) fn acquire_launch_guard_before(
    deadline: Option<Instant>,
) -> std::io::Result<std::sync::MutexGuard<'static, ()>> {
    let window = Instant::now() + Duration::from_secs(1);
    let stop = deadline.map_or(window, |deadline| deadline.min(window));
    loop {
        let remaining = stop.saturating_duration_since(Instant::now());
        if remaining.is_zero() {
            return Err(std::io::Error::new(
                std::io::ErrorKind::TimedOut,
                "Process launch admission expired",
            ));
        }
        match PROCESS_LAUNCH_GATE.try_lock() {
            Ok(guard) => {
                if INHERITANCE_UNCERTAIN.load(std::sync::atomic::Ordering::Acquire) {
                    return Err(std::io::Error::other(
                        "A previous launch retained uncertain inherited handles",
                    ));
                }
                return Ok(guard);
            }
            Err(std::sync::TryLockError::Poisoned(_)) => {
                return Err(std::io::Error::other(
                    "Process launch ownership was interrupted",
                ));
            }
            Err(std::sync::TryLockError::WouldBlock) => {
                std::thread::sleep(Duration::from_millis(1).min(remaining));
            }
        }
    }
}
