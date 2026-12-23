//! The process-wide worker is prepared before a user-wide GPU claim is admitted.
use std::{
    collections::VecDeque,
    io,
    panic::{AssertUnwindSafe, catch_unwind},
    sync::{Arc, Condvar, Mutex, PoisonError},
};

type Work = Box<dyn FnOnce() + Send + 'static>;

#[derive(Default)]
struct Queue {
    pending: Mutex<VecDeque<Work>>,
    ready: Condvar,
}

#[derive(Clone)]
pub(crate) struct CleanupOwner(Arc<Queue>);

impl CleanupOwner {
    pub(super) fn prepare() -> io::Result<Self> {
        static OWNER: Mutex<Option<CleanupOwner>> = Mutex::new(None);
        let mut current = OWNER.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(owner) = current.as_ref() {
            return Ok(owner.clone());
        }
        let owner = Self::start(|worker| {
            std::thread::Builder::new()
                .name("nw-nvidia-cleanup".into())
                .spawn(worker)
                .map(drop)
        })?;
        *current = Some(owner.clone());
        Ok(owner)
    }

    pub(super) fn start(spawn: impl FnOnce(Work) -> io::Result<()>) -> io::Result<Self> {
        let owner = Self(Arc::default());
        let worker = owner.clone();
        spawn(Box::new(move || worker.run()))?;
        Ok(owner)
    }

    pub(crate) fn defer(&self, work: impl FnOnce() + Send + 'static) {
        // Every payload keeps its original user-wide claim. That lock bounds
        // production handoffs while the worker settles the preceding claimant.
        self.0
            .pending
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push_back(Box::new(work));
        self.0.ready.notify_one();
    }

    fn run(self) {
        loop {
            let pending = self
                .0
                .pending
                .lock()
                .unwrap_or_else(PoisonError::into_inner);
            let mut ready = self
                .0
                .ready
                .wait_while(pending, |work| work.is_empty())
                .unwrap_or_else(PoisonError::into_inner);
            let work = ready.pop_front();
            drop(ready);
            if let Some(work) = work
                && catch_unwind(AssertUnwindSafe(work)).is_err()
            {
                tracing::error!("The retained NVIDIA cleanup operation panicked");
            }
        }
    }
}
