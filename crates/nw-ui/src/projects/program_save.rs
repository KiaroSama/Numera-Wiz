//! Save the exact visible program range through the canonical program manifest.
use super::{Group, WizApp, egui};
use nw_domain::{commands::ProjectRef, preview::PROGRAM_PLAYBACK_COMMAND};
use serde_json::json;

impl WizApp {
    pub(super) fn program_save_panel(&mut self, ui: &mut egui::Ui, group: &Group, idle: bool) {
        let state = &self.projects.program_save;
        state.show(ui, "program");
        if state.active() {
            return;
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
        if !self.project_ready() || self.projects.source_form || self.projects.program_save.active()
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
        let Some(sequence) = group.view.sequence.as_deref() else {
            return;
        };
        let selection = match self.prepare_program_selection(group, sequence, group.view.range) {
            Ok(selection) => selection,
            Err(problem) => {
                self.error = Some(problem);
                return;
            }
        };
        let Some(request) =
            self.new_request(PROGRAM_PLAYBACK_COMMAND, json!(selection), Some(project))
        else {
            return;
        };
        let client = &self.client;
        self.projects.program_save.start(ctx, |control, reply| {
            client.save_program_preview(request, control, reply);
        });
    }
}
