//! Seek an exact owner-resolved gap while its timeline selection still matches.
use super::*;
use nw_domain::projects::{EntityId, gap_navigation as model};

impl WizApp {
    pub(super) fn gap_navigation_controls(&mut self, ui: &mut egui::Ui, group: &Group) {
        if group.sequence.is_none() {
            return;
        }
        ui.collapsing("Gap navigation", |ui| {
            for (track_only, previous, next) in [
                (false, "Previous sequence gap", "Next sequence gap"),
                (true, "Previous track gap", "Next track gap"),
            ] {
                if track_only && group.track.is_none() {
                    continue;
                }
                ui.horizontal_wrapped(|ui| {
                    for (label, direction) in [
                        (previous, model::Direction::Previous),
                        (next, model::Direction::Next),
                    ] {
                        if ui
                            .add_enabled(self.project_ready(), egui::Button::new(label))
                            .clicked()
                        {
                            self.request_project_gap_navigation(
                                group,
                                direction,
                                track_only,
                                ui.ctx(),
                            );
                        }
                    }
                });
            }
        });
    }

    pub(super) fn request_project_gap_navigation(
        &mut self,
        group: &Group,
        direction: model::Direction,
        track_only: bool,
        ctx: &egui::Context,
    ) {
        if !self.project_ready() {
            return;
        }
        match self.gap_selection(group, direction, track_only) {
            Ok(input) => self.query_with_project(
                model::COMMAND,
                json!(input),
                Some(ProjectRef {
                    id: group.key.project.clone(),
                    expected_revision: None,
                }),
                self.project_action(Phase::GapNavigation),
                ctx,
            ),
            Err(error) => self.error = Some(error),
        }
    }

    fn gap_selection(
        &self,
        group: &Group,
        direction: model::Direction,
        track_only: bool,
    ) -> Result<model::Input, String> {
        let sequence_id = group.view.sequence.clone().ok_or("Open a sequence first")?;
        let track_id = if track_only {
            let track = group
                .view
                .track
                .clone()
                .filter(|_| group.track.is_some())
                .ok_or("Select a captured track first")?;
            Some(EntityId::parse(track).map_err(|error| error.message)?)
        } else {
            None
        };
        let input = model::Input {
            sequence_id: EntityId::parse(sequence_id).map_err(|error| error.message)?,
            revision: Revision::parse(&group.key.revision).map_err(|error| error.message)?,
            at: self.projects.forms.preview_at.value()?,
            direction,
            track_id,
        };
        input.validate().map_err(|error| error.message)?;
        Ok(input)
    }

    pub(super) fn accept_project_gap_navigation(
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
            || self.gap_selection(current, requested.direction, requested.track_id.is_some())?
                != requested
        {
            return Err(
                "The gap search differs from the current sequence, track or playhead".into(),
            );
        }
        let Some(gap) = found.gap else {
            self.status = match requested.direction {
                model::Direction::Previous => "No earlier gap in the selection.".into(),
                model::Direction::Next => "No later gap in the selection.".into(),
            };
            return Ok(());
        };
        gap.validate().map_err(|error| error.message)?;
        if !requested.direction.includes(gap.start, requested.at) {
            return Err("The gap is outside the requested direction".into());
        }
        self.set_project_playhead(gap.start);
        Ok(())
    }
}
