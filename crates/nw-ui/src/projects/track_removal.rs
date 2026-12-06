//! Shared project controls and view selection for empty-track removal.
use super::*;
use nw_domain::projects::track_remove::{COMMAND, Input};

impl WizApp {
    pub(super) fn project_track_removal(&mut self, ui: &mut egui::Ui, group: &Group) {
        let Some(track) = group
            .tracks
            .items
            .iter()
            .find(|track| Some(track.id.as_str()) == group.view.track.as_deref())
        else {
            return;
        };
        let Some(selection) = &group.track else {
            return;
        };
        let eligible = self.project_ready()
            && group
                .sequence
                .as_ref()
                .is_some_and(|sequence| !sequence.locked && sequence.track_count > 1)
            && !track.locked
            && track.clip_count == 0;
        if eligible {
            ui.collapsing("Remove track", |ui| {
                ui.label(format!("Remove the empty track “{}”?", track.name));
                if ui.button("Remove empty track").clicked() {
                    let input = Input::empty(selection.sequence_id.clone(), track.id.clone());
                    self.mutate_project(COMMAND, json!(input), ui.ctx());
                }
            });
        }
    }
}

pub(super) fn clear_removed_track(request: &Request, view: &mut View) {
    if request.command.id == COMMAND
        && view
            .track
            .as_deref()
            .is_some_and(|id| request.params["track_ids"][0].as_str() == Some(id))
    {
        view.track = None;
        view.clip = None;
    }
}
