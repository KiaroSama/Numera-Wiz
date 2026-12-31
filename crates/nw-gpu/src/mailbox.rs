//! One due picture and a settlement result for the native studio workspace.

use nw_domain::time::Rational;
use std::sync::{
    Arc, Mutex,
    atomic::{AtomicBool, Ordering},
};
use std::time::Instant;

/// Minimal repaint notifier replacing `eframe::egui::Context`.
#[derive(Clone, Default)]
pub struct RepaintContext {
    notifier: Option<Arc<dyn Fn() + Send + Sync>>,
}

impl RepaintContext {
    pub fn with_notifier(f: impl Fn() + Send + Sync + 'static) -> Self {
        Self {
            notifier: Some(Arc::new(f)),
        }
    }

    pub fn request_repaint(&self) {
        if let Some(f) = &self.notifier {
            f();
        }
    }

    pub fn request_repaint_after(&self, _duration: std::time::Duration) {
        self.request_repaint();
    }
}

pub struct NativePictureFrame {
    pub width: usize,
    pub height: usize,
    pub at: Rational,
    pub rgba: Vec<u8>,
}

#[derive(Default)]
struct Slot {
    frame: Option<NativePictureFrame>,
    outcome: Option<Result<(), String>>,
    display_until: Option<Instant>,
}

impl Slot {
    fn display_allowed(&self) -> bool {
        self.display_until
            .is_none_or(|until| Instant::now() < until)
    }
}

#[derive(Clone)]
pub struct NativePictureMailbox {
    generation: u64,
    slot: Arc<Mutex<Slot>>,
    cancelled: Arc<AtomicBool>,
}

impl Default for NativePictureMailbox {
    fn default() -> Self {
        Self::for_generation(1)
    }
}

impl NativePictureMailbox {
    pub fn for_generation(generation: u64) -> Self {
        Self {
            generation,
            slot: Arc::default(),
            cancelled: Arc::default(),
        }
    }

    pub fn generation(&self) -> u64 {
        self.generation
    }

    pub fn publish(&self, frame: NativePictureFrame) {
        if !self.cancelled() {
            let mut slot = self
                .slot
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            if !self.cancelled() && slot.display_allowed() {
                slot.frame = Some(frame);
            }
        }
    }

    pub fn set_display_deadline(&self, until: Instant) {
        let mut slot = self
            .slot
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        slot.display_until = Some(until);
        if !slot.display_allowed() {
            slot.frame = None;
        }
    }

    pub fn display_allowed(&self) -> bool {
        self.slot
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .display_allowed()
    }

    pub fn finish(&self, result: Result<(), String>) {
        self.slot
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .outcome = Some(result);
    }

    pub fn take(&self) -> (Option<NativePictureFrame>, Option<Result<(), String>>) {
        let mut slot = self
            .slot
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let frame = slot
            .frame
            .take()
            .filter(|_| !self.cancelled() && slot.display_allowed());
        (frame, slot.outcome.take())
    }

    pub fn cancelled(&self) -> bool {
        self.cancelled.load(Ordering::Acquire)
    }

    pub fn cancel(&self) {
        self.cancelled.store(true, Ordering::Release);
        self.slot
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .frame = None;
    }
}
