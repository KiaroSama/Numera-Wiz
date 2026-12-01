//! Save the exact visible program range through the canonical program manifest.
use super::{Group, WizApp, egui};
use nw_domain::{commands::ProjectRef, download::SaveControl, preview::PROGRAM_PLAYBACK_COMMAND};
use serde_json::json;
use std::sync::{Arc, Mutex};

type SaveOutcome = Result<String, String>;

#[derive(Default)]
pub(crate) struct ProgramSave {
    control: Option<Arc<SaveControl>>,
    result: Arc<Mutex<Option<SaveOutcome>>>,
    message: Option<String>,
}

impl ProgramSave {
    pub(crate) fn receive(&mut self) {
        let result = self.result.lock().ok().and_then(|mut result| result.take());
        if let Some(result) = result {
            self.control = None;
            self.message = Some(match result {
                Ok(path) => format!("Saved verified program preview to {path}"),
                Err(error) => error,
            });
        }
    }
}

impl Drop for ProgramSave {
    fn drop(&mut self) {
        if let Some(control) = &self.control {
            control.cancel();
        }
    }
}

impl WizApp {
    pub(super) fn program_save_panel(&mut self, ui: &mut egui::Ui, group: &Group, idle: bool) {
        let state = &self.projects.program_save;
        if let Some(control) = &state.control {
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
            return;
        }
        if let Some(message) = &state.message {
            ui.label(message);
        }
        if ui
            .add_enabled(
                idle && group.sequence.is_some(),
                egui::Button::new("Save visible-range preview…"),
            )
            .clicked()
        {
            self.start_project_program_save(ui.ctx());
        }
    }

    pub(super) fn start_project_program_save(&mut self, ctx: &egui::Context) {
        if !self.project_ready()
            || self.projects.source_form
            || self.projects.program_save.control.is_some()
        {
            return;
        }
        let Some(group) = self
            .projects
            .group
            .as_ref()
            .filter(|group| group.sequence.is_some())
        else {
            return;
        };
        let project = ProjectRef {
            id: group.key.project.clone(),
            expected_revision: None,
        };
        let params = json!({"sequence_id":group.view.sequence,"revision":group.key.revision,"range":group.view.range});
        let Some(request) = self.new_request(PROGRAM_PLAYBACK_COMMAND, params, Some(project))
        else {
            return;
        };
        let state = &mut self.projects.program_save;
        let control = Arc::new(SaveControl::default());
        let result = state.result.clone();
        let repaint = ctx.clone();
        state.control = Some(control.clone());
        state.message = None;
        self.client.save_program_preview(
            request,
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
