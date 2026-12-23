//! Through-edit controls use owner-qualified pairs from the captured track and range.
use super::*;
use nw_domain::projects::{EntityId, JoinThroughEditInput, through_edits as model};

impl WizApp {
    fn through_edit_selection(&self) -> Result<model::Input, String> {
        let group = self.projects.group.as_ref().ok_or("No displayed project")?;
        let entity = |id: Option<&str>| {
            EntityId::parse(id.ok_or("Select a sequence and track")?).map_err(|error| error.message)
        };
        Ok(model::Input {
            sequence_id: entity(group.view.sequence.as_deref())?,
            track_id: entity(group.view.track.as_deref())?,
            revision: Revision::parse(&group.key.revision).map_err(|error| error.message)?,
            range: group.view.range,
        })
    }

    pub(super) fn request_project_through_edits(
        &mut self,
        ctx: &egui::Context,
    ) -> Result<(), String> {
        if !self.project_ready() {
            return Ok(());
        }
        let selection = self.through_edit_selection()?;
        let params = serde_json::to_value(selection).map_err(|error| error.to_string())?;
        let group = self.projects.group.as_ref().ok_or("No displayed project")?;
        self.projects.through_edits = None;
        self.projects.marked_through_edits.clear();
        self.query_with_project(
            model::COMMAND,
            params,
            Some(ProjectRef {
                id: group.key.project.clone(),
                expected_revision: None,
            }),
            self.project_action(Phase::ThroughEdits),
            ctx,
        );
        Ok(())
    }

    pub(super) fn accept_project_through_edits(
        &mut self,
        result: Value,
        request: &Request,
        receipt: Option<&str>,
    ) -> Result<(), String> {
        let captured = self.through_edit_selection()?;
        let matches: model::Matches =
            serde_json::from_value(result).map_err(|error| error.to_string())?;
        let policy_matches = receipt.is_none()
            && request.command.id == model::COMMAND
            && request
                .project
                .as_ref()
                .is_some_and(|project| project.id == matches.project_id.as_str())
            && self
                .projects
                .group
                .as_ref()
                .is_some_and(|group| group.key.project == matches.project_id.as_str())
            && request.params
                == serde_json::to_value(&captured).map_err(|error| error.to_string())?;
        if !policy_matches
            || matches.selection != captured
            || matches.candidates.len() >= model::MAX_SCANNED_CLIPS
            || matches.candidates.iter().any(|candidate| {
                candidate.left_id == candidate.right_id
                    || !captured.range.contains(candidate.boundary)
            })
            || matches
                .candidates
                .windows(2)
                .any(|pair| pair[0].boundary >= pair[1].boundary)
        {
            return Err(
                "Through-edit results differ from the captured track, range or revision".into(),
            );
        }
        self.projects.through_edits = Some(matches);
        Ok(())
    }

    pub(super) fn project_through_edit_controls(&mut self, ui: &mut egui::Ui, group: &Group) {
        if group.track.is_none() || self.projects.stale {
            return;
        }
        let ready = self.project_ready();
        ui.collapsing("Through edits", |ui| {
            if ui
                .add_enabled(ready, egui::Button::new("Find through edits in view"))
                .clicked()
                && let Err(error) = self.request_project_through_edits(ui.ctx())
            {
                self.error = Some(error);
            }
            let Some(matches) = &self.projects.through_edits else {
                return;
            };
            if matches.candidates.is_empty() {
                ui.label("No joinable cuts in the displayed track range.");
            }
            let can_join = ready && group.summary["read_only"] == false;
            let marked = &mut self.projects.marked_through_edits;
            let mut single = None;
            for candidate in &matches.candidates {
                ui.push_id(candidate.left_id.as_str(), |ui| {
                    ui.horizontal(|ui| {
                        let mut checked = marked.contains(&candidate.left_id);
                        if ui
                            .add_enabled(
                                can_join,
                                egui::Checkbox::new(
                                    &mut checked,
                                    format!("{} s", exact(candidate.boundary)),
                                ),
                            )
                            .changed()
                        {
                            if checked {
                                marked.insert(candidate.left_id.clone());
                            } else {
                                marked.remove(&candidate.left_id);
                            }
                        }
                        if ui
                            .add_enabled(can_join, egui::Button::new("Join through edit"))
                            .clicked()
                        {
                            single = Some(
                                json!({"left_id":candidate.left_id,"right_id":candidate.right_id}),
                            );
                        }
                    });
                });
            }
            let join_selected = ui
                .add_enabled(
                    can_join && !marked.is_empty(),
                    egui::Button::new("Join selected through edits"),
                )
                .clicked();
            if let Some(params) = single {
                self.mutate_project("clips.join_through_edit", params, ui.ctx());
            } else if join_selected {
                let input = model::JoinInput {
                    adjacent_clip_pairs: matches
                        .candidates
                        .iter()
                        .filter(|candidate| marked.contains(&candidate.left_id))
                        .map(|candidate| JoinThroughEditInput {
                            left_id: candidate.left_id.clone(),
                            right_id: candidate.right_id.clone(),
                        })
                        .collect(),
                    attribute_equality_policy: model::AttributeEquality::Exact,
                };
                self.mutate_project(model::JOIN, json!(input), ui.ctx());
            }
        });
    }
}
