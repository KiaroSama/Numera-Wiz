//! Reap finished coordinators even when all clients and their runtimes are gone.
use super::{lock, reconcile_slots, registry};
use std::{
    io,
    sync::Mutex,
    thread::{self, Thread},
    time::Duration,
};

pub(super) fn prepare() -> io::Result<Thread> {
    static WORKER: Mutex<Option<Thread>> = Mutex::new(None);
    let mut worker = lock(&WORKER);
    if let Some(thread) = worker.as_ref() {
        return Ok(thread.clone());
    }
    let handle = thread::Builder::new()
        .name("nw-relay-retirement".into())
        .spawn(run)?;
    let thread = handle.thread().clone();
    *worker = Some(thread.clone());
    Ok(thread)
}

fn run() {
    loop {
        if let Err(cause) = reconcile_slots(true) {
            tracing::error!(code=%cause.code, "Retained media coordinator could not be joined");
        }
        let active = lock(registry())
            .slots
            .iter()
            .flatten()
            .any(|slot| slot.autonomous && !slot.joining && slot.coordinator.is_some());
        if active {
            thread::park_timeout(Duration::from_millis(10));
        } else {
            thread::park();
        }
    }
}
