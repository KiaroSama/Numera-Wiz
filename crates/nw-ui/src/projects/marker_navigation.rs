//! Move the local playhead only for a matching authoritative sequence query.
use super::*;
use nw_domain::projects::{EntityId, marker_navigation as model};

impl WizApp {
    pub(super) fn sequence_marker_navigation_without_clip(
        &mut self,
        ui: &mut egui::Ui,
        group: &Group,
    ) {
        if group.sequence.is_some() && group.clip.is_none() {
            ui.collapsing("Timeline markers", |ui| {
                self.project_marker_navigation_buttons(ui, group);
            });
        }
    }

    pub(super) fn project_marker_navigation_buttons(&mut self, ui: &mut egui::Ui, group: &Group) {
        let ready = self.project_ready() && group.sequence.is_some();
        ui.horizontal(|ui| {
            for (direction, label) in [
                (model::Direction::Previous, "Go to previous marker"),
                (model::Direction::Next, "Go to next marker"),
            ] {
                if ui.add_enabled(ready, egui::Button::new(label)).clicked() {
                    self.request_project_marker_navigation(group, direction, ui.ctx());
                }
            }
        });
    }

    pub(super) fn request_project_marker_navigation(
        &mut self,
        group: &Group,
        direction: model::Direction,
        ctx: &egui::Context,
    ) {
        if !self.project_ready() {
            return;
        }
        match self.marker_navigation_selection(group, direction) {
            Ok(input) => self.query_with_project(
                model::COMMAND,
                json!(input),
                Some(ProjectRef {
                    id: group.key.project.clone(),
                    expected_revision: None,
                }),
                self.project_action(Phase::MarkerNavigation),
                ctx,
            ),
            Err(error) => self.error = Some(error),
        }
    }

    fn marker_navigation_selection(
        &self,
        group: &Group,
        direction: model::Direction,
    ) -> Result<model::Input, String> {
        let sequence = group
            .view
            .sequence
            .as_ref()
            .ok_or("Open a sequence first")?;
        Ok(model::Input {
            sequence_id: EntityId::parse(sequence.clone()).map_err(|error| error.message)?,
            revision: Revision::parse(&group.key.revision).map_err(|error| error.message)?,
            at: self.projects.forms.preview_at.value()?,
            direction,
        })
    }

    pub(super) fn accept_project_marker_navigation(
        &mut self,
        request: &Request,
        result: Value,
        receipt: Option<&str>,
    ) -> Result<(), String> {
        let current = self
            .projects
            .group
            .as_ref()
            .ok_or("Open a sequence first")?;
        let requested: model::Input =
            serde_json::from_value(request.params.clone()).map_err(|error| error.to_string())?;
        let found: model::Neighbor =
            serde_json::from_value(result).map_err(|error| error.to_string())?;
        if !self.projects.active
            || self.projects.stale
            || receipt.is_some()
            || request.command.id != model::COMMAND
            || request
                .project
                .as_ref()
                .is_none_or(|reference| reference.id != current.key.project)
            || found.project_id.as_str() != current.key.project
            || found.selection != requested
            || self.marker_navigation_selection(current, requested.direction)? != requested
            || current
                .sequence
                .as_ref()
                .is_none_or(|sequence| sequence.settings.frame_rate != found.frame_rate)
        {
            return Err("The marker search differs from the current sequence or playhead".into());
        }
        let Some(marker) = found.marker else {
            self.status = match requested.direction {
                model::Direction::Previous => "No earlier marker on this sequence.".into(),
                model::Direction::Next => "No later marker on this sequence.".into(),
            };
            return Ok(());
        };
        if !requested.direction.includes(marker.at, requested.at) {
            return Err("The marker is outside the requested direction".into());
        }
        nw_domain::projects::grid_tick(marker.at, found.frame_rate)
            .map_err(|error| error.message)?;
        self.set_project_playhead(marker.at);
        Ok(())
    }
}
