//! Select exact captured tracks for a copy of the visible timeline range.
use super::*;
use nw_domain::projects::{
    EntityId,
    subsequence::{COMMAND, Input, MAX_TRACKS},
};

#[derive(Default)]
pub(super) struct Draft {
    name: String,
    tracks: BTreeSet<EntityId>,
}

impl WizApp {
    pub(super) fn subsequence_controls(&mut self, ui: &mut egui::Ui, group: &Group) {
        let Some(sequence) = group.view.sequence.as_deref() else {
            return;
        };
        if group.tracks.next.is_some()
            || group.tracks.accuracy != "exact"
            || group.tracks.total != group.tracks.items.len()
            || group.tracks.items.is_empty()
        {
            return;
        }
        let ready = self.project_ready() && group.summary["read_only"] == false;
        ui.collapsing("Make subsequence", |ui| {
            let draft = &mut self.projects.subsequence;
            ui.horizontal(|ui| {
                ui.label("New sequence name");
                ui.add_enabled(
                    ready,
                    egui::TextEdit::singleline(&mut draft.name).char_limit(128),
                );
            });
            for track in &group.tracks.items {
                let mut selected = draft.tracks.contains(&track.id);
                let enabled =
                    ready && !track.locked && (selected || draft.tracks.len() < MAX_TRACKS);
                if ui
                    .push_id(track.id.as_str(), |ui| {
                        ui.add_enabled(enabled, egui::Checkbox::new(&mut selected, &track.name))
                    })
                    .inner
                    .changed()
                {
                    if selected {
                        draft.tracks.insert(track.id.clone());
                    } else {
                        draft.tracks.remove(&track.id);
                    }
                }
            }
            if ui
                .add_enabled(
                    ready && !draft.name.is_empty() && !draft.tracks.is_empty(),
                    egui::Button::new("Copy visible range to new sequence"),
                )
                .clicked()
            {
                let input = EntityId::parse(sequence).and_then(|sequence_id| {
                    let input = Input {
                        sequence_id,
                        track_ids: draft.tracks.iter().cloned().collect(),
                        range: group.view.range,
                        name: draft.name.clone(),
                        source_removal: false,
                    };
                    input.validate()?;
                    Ok(input)
                });
                match input {
                    Ok(input) => self.mutate_project(COMMAND, json!(input), ui.ctx()),
                    Err(error) => self.error = Some(error.message),
                }
            }
        });
    }
}
