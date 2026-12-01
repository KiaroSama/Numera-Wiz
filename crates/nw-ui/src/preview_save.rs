//! Track one cancellable save of a captured media preview.
use crate::client::DocumentReply;
use eframe::egui;
use nw_domain::download::SaveControl;
use std::sync::{Arc, Mutex};

type SaveOutcome = Result<String, String>;

#[derive(Default)]
pub(crate) struct PreviewSave {
    control: Option<Arc<SaveControl>>,
    result: Arc<Mutex<Option<SaveOutcome>>>,
    message: Option<SaveOutcome>,
}

impl PreviewSave {
    pub(crate) fn receive(&mut self) {
        let result = self.result.lock().ok().and_then(|mut result| result.take());
        if let Some(result) = result {
            self.control = None;
            self.message = Some(result);
        }
    }

    pub(crate) fn active(&self) -> bool {
        self.control.is_some()
    }

    pub(crate) fn show(&self, ui: &mut egui::Ui, preview: &str) {
        if let Some(control) = &self.control {
            ui.horizontal(|ui| {
                ui.spinner();
                if ui
                    .add_enabled(
                        !control.is_cancelling(),
                        egui::Button::new("Cancel preview save"),
                    )
                    .clicked()
                {
                    control.cancel();
                }
            });
        } else if let Some(outcome) = &self.message {
            match outcome {
                Ok(path) => ui.label(format!("Saved verified {preview} preview to {path}")),
                Err(error) => ui.label(error),
            };
        }
    }

    pub(crate) fn start(
        &mut self,
        ctx: &egui::Context,
        save: impl FnOnce(Arc<SaveControl>, DocumentReply),
    ) {
        if self.active() {
            return;
        }
        let control = Arc::new(SaveControl::default());
        let result = self.result.clone();
        let repaint = ctx.clone();
        self.control = Some(control.clone());
        self.message = None;
        save(
            control,
            Box::new(move |outcome| {
                if let Ok(mut slot) = result.lock() {
                    *slot = Some(outcome);
                }
                repaint.request_repaint();
            }),
        );
    }
}

impl Drop for PreviewSave {
    fn drop(&mut self) {
        if let Some(control) = &self.control {
            control.cancel();
        }
    }
}
