//! Shared two-clip transition controls for the selected video clip.
use super::*;
use nw_domain::projects::{effects::PictureEffect, transitions};

impl WizApp {
    pub(super) fn project_clip_transition(&mut self, ui: &mut egui::Ui, group: &Group) {
        let (Some(clip_id), Some(clip), Some(track)) =
            (&group.view.clip, &group.clip, &group.track)
        else {
            return;
        };
        if track.kind != TrackKind::Video || !group.clip_enabled {
            return;
        }
        let editable = self.project_ready()
            && !clip.locked
            && !track.locked
            && group
                .sequence
                .as_ref()
                .is_some_and(|sequence| !sequence.locked);
        ui.collapsing("Picture transitions", |ui| {
            if let Some(item) = group.picture_effects.last()
                && let PictureEffect::DipToBlack { arm } = &item.effect
            {
                ui.label(format!("Dip to black · {} frames per side", arm.frames_per_side));
                if ui.add_enabled(editable, egui::Button::new("Remove dip to black")).clicked() {
                    self.mutate_project(
                        transitions::REMOVE,
                        json!({"clip_id":clip_id,"transition_id":item.id}),
                        ui.ctx(),
                    );
                }
                return;
            }
            let next = clip.end().ok().and_then(|end| {
                group.viewport.items.iter().find(|row| row.track_id == clip.track_id && row.sequence_start == end)
            });
            ui.add_enabled_ui(editable && next.is_some(), |ui| {
                ui.horizontal_wrapped(|ui| {
                    ui.label("Frames per side");
                    ui.add(egui::DragValue::new(&mut self.projects.forms.dip_frames).range(1..=transitions::MAX_SIDE_FRAMES));
                });
                if let Some(next) = next
                    && ui.button("Dip to black with next clip").clicked()
                {
                    self.mutate_project(
                        transitions::ADD,
                        json!({"outgoing_clip":clip_id,"incoming_clip":next.id,"frames_per_side":self.projects.forms.dip_frames}),
                        ui.ctx(),
                    );
                }
            });
            if next.is_none() {
                ui.small("Select the outgoing clip of a cut with both clips in view.");
            }
        });
    }
}
