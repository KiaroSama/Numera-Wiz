//! Edit a cue from the exact committed SubRip sidecar shown in the panel.
use super::{EntityId, Value, model};
use eframe::egui;
use std::collections::BTreeSet;

pub(super) enum Edit {
    Split(model::SplitInput),
    Retime(model::RetimeInput),
    Merge(model::MergeInput),
    Remove(model::RemoveInput),
    Add(model::AddInput),
    Move(model::MoveInput),
}

impl Edit {
    pub(super) fn request(self) -> (&'static str, serde_json::Result<Value>) {
        match self {
            Self::Split(input) => (model::SPLIT, serde_json::to_value(input)),
            Self::Retime(input) => (model::RETIME, serde_json::to_value(input)),
            Self::Merge(input) => (model::MERGE, serde_json::to_value(input)),
            Self::Remove(input) => (model::REMOVE, serde_json::to_value(input)),
            Self::Add(input) => (model::ADD, serde_json::to_value(input)),
            Self::Move(input) => (model::MOVE, serde_json::to_value(input)),
        }
    }
}

pub(super) struct Editor {
    selected: usize,
    at_ms: u32,
    start_ms: u32,
    end_ms: u32,
    merge_last: usize,
    join_text_policy: model::JoinTextPolicy,
    gap_policy: model::GapPolicy,
    edit_selection: BTreeSet<usize>,
    move_delta_ms: i32,
    add_start_ms: u32,
    add_end_ms: u32,
    add_text: String,
}

impl Editor {
    pub(super) fn new(track: &model::CaptionTrack) -> Self {
        let mut editor = Self {
            selected: 0,
            at_ms: 0,
            start_ms: 0,
            end_ms: 0,
            merge_last: 2,
            join_text_policy: model::JoinTextPolicy::default(),
            gap_policy: model::GapPolicy::default(),
            edit_selection: BTreeSet::new(),
            move_delta_ms: 0,
            add_start_ms: 0,
            add_end_ms: 1000,
            add_text: String::new(),
        };
        if let Some(cue) = track.cues.first() {
            editor.load(cue);
        }
        editor
    }

    fn load(&mut self, cue: &model::Cue) {
        self.start_ms = cue.start_ms;
        self.end_ms = cue.end_ms;
        self.at_ms = cue.start_ms + (cue.end_ms - cue.start_ms) / 2;
    }

    pub(super) fn controls(
        &mut self,
        ui: &mut egui::Ui,
        track: &model::CaptionTrack,
        sequence_id: &EntityId,
    ) -> Option<Edit> {
        if let Some(edit) = self.add_controls(ui, track, sequence_id) {
            return Some(edit);
        }
        if track.cues.is_empty() {
            return None;
        }
        let previous = self.selected;
        egui::ComboBox::from_id_salt("captured_subrip_cue")
            .selected_text(format!("Cue {}", self.selected + 1))
            .show_ui(ui, |ui| {
                for (index, cue) in track.cues.iter().enumerate() {
                    ui.selectable_value(
                        &mut self.selected,
                        index,
                        format!("Cue {} ({}–{} ms)", index + 1, cue.start_ms, cue.end_ms),
                    );
                }
            });
        let cue = track.cues.get(self.selected)?;
        if self.selected != previous {
            self.load(cue);
            self.merge_last = self.selected + 2;
        }
        ui.label(
            cue.text
                .lines()
                .next()
                .unwrap_or("")
                .chars()
                .take(80)
                .collect::<String>(),
        );
        let target = cue_target(self.selected, cue);
        let split = ui.horizontal_wrapped(|ui| {
            time(ui, "Split at", &mut self.at_ms);
            ui.add_enabled(
                (cue.start_ms < self.at_ms) && (self.at_ms < cue.end_ms),
                egui::Button::new("Split and keep text on both cues"),
            )
            .clicked()
        });
        if split.inner {
            return Some(Edit::Split(model::SplitInput {
                sequence_id: sequence_id.clone(),
                cue: target,
                at_ms: self.at_ms,
                text_split_policy: model::TextSplitPolicy::Duplicate,
            }));
        }
        let retime = ui.horizontal_wrapped(|ui| {
            time(ui, "Start", &mut self.start_ms);
            time(ui, "End", &mut self.end_ms);
            let changed = self.start_ms != cue.start_ms || self.end_ms != cue.end_ms;
            ui.add_enabled(
                changed && self.start_ms < self.end_ms,
                egui::Button::new("Set cue times"),
            )
            .clicked()
        });
        if retime.inner {
            return Some(Edit::Retime(model::RetimeInput {
                sequence_id: sequence_id.clone(),
                cue: target,
                start_ms: self.start_ms,
                end_ms: self.end_ms,
            }));
        }
        self.merge_controls(ui, track, sequence_id)
            .or_else(|| self.selection_controls(ui, track, sequence_id))
    }

    fn add_controls(
        &mut self,
        ui: &mut egui::Ui,
        track: &model::CaptionTrack,
        sequence_id: &EntityId,
    ) -> Option<Edit> {
        ui.collapsing("Add cue", |ui| {
            ui.horizontal_wrapped(|ui| {
                time(ui, "Start", &mut self.add_start_ms);
                time(ui, "End", &mut self.add_end_ms);
            });
            let label = ui.label("Cue text");
            ui.add(
                egui::TextEdit::multiline(&mut self.add_text)
                    .desired_rows(3)
                    .char_limit(model::MAX_BYTES),
            )
            .labelled_by(label.id);
            let available = track.cues.len() < model::MAX_CUES;
            if !available {
                ui.small("This track already has 128 cues.");
            }
            let ready = available
                && !self.add_text.trim().is_empty()
                && self.add_start_ms < self.add_end_ms;
            ui.add_enabled(ready, egui::Button::new("Add cue to track"))
                .clicked()
                .then(|| {
                    Edit::Add(model::AddInput {
                        sequence_id: sequence_id.clone(),
                        start_ms: self.add_start_ms,
                        end_ms: self.add_end_ms,
                        text: self.add_text.clone(),
                    })
                })
        })
        .body_returned
        .flatten()
    }

    fn merge_controls(
        &mut self,
        ui: &mut egui::Ui,
        track: &model::CaptionTrack,
        sequence_id: &EntityId,
    ) -> Option<Edit> {
        let length = track.cues.len();
        if self.selected + 2 > length {
            return None;
        }
        ui.collapsing("Merge consecutive cues", |ui| {
            ui.horizontal_wrapped(|ui| {
                let label = ui.label("Last cue");
                ui.add(
                    egui::DragValue::new(&mut self.merge_last).range(self.selected + 2..=length),
                )
                .labelled_by(label.id);
                ui.selectable_value(
                    &mut self.join_text_policy,
                    model::JoinTextPolicy::Newline,
                    "New line",
                );
                ui.selectable_value(
                    &mut self.join_text_policy,
                    model::JoinTextPolicy::Space,
                    "Space",
                );
            });
            ui.horizontal_wrapped(|ui| {
                ui.selectable_value(
                    &mut self.gap_policy,
                    model::GapPolicy::RequireContiguous,
                    "Require touching cues",
                );
                ui.selectable_value(
                    &mut self.gap_policy,
                    model::GapPolicy::IncludeGaps,
                    "Show merged text during gaps",
                );
            });
            let selected = track.cues.get(self.selected..self.merge_last)?;
            let include_gaps = self.gap_policy == model::GapPolicy::IncludeGaps;
            let compatible = selected.windows(2).all(|pair| {
                pair[0].end_ms == pair[1].start_ms
                    || (include_gaps && pair[0].end_ms < pair[1].start_ms)
            });
            if !compatible {
                ui.small("Select nonoverlapping cues and choose how to handle gaps.");
            }
            ui.add_enabled(compatible, egui::Button::new("Merge selected cues"))
                .clicked()
                .then(|| {
                    let cues = selected
                        .iter()
                        .enumerate()
                        .map(|(offset, cue)| cue_target(self.selected + offset, cue))
                        .collect();
                    Edit::Merge(model::MergeInput {
                        sequence_id: sequence_id.clone(),
                        cues,
                        join_text_policy: self.join_text_policy,
                        gap_policy: self.gap_policy,
                    })
                })
        })
        .body_returned
        .flatten()
    }

    fn selection_controls(
        &mut self,
        ui: &mut egui::Ui,
        track: &model::CaptionTrack,
        sequence_id: &EntityId,
    ) -> Option<Edit> {
        ui.collapsing("Move or remove cues", |ui| {
            egui::ScrollArea::vertical()
                .id_salt("caption-edit-selection")
                .max_height(180.0)
                .show(ui, |ui| {
                    for (index, cue) in track.cues.iter().enumerate() {
                        let mut selected = self.edit_selection.contains(&index);
                        let label =
                            format!("Cue {} ({}–{} ms)", index + 1, cue.start_ms, cue.end_ms);
                        if ui.checkbox(&mut selected, label).changed() {
                            if selected {
                                self.edit_selection.insert(index);
                            } else {
                                self.edit_selection.remove(&index);
                            }
                        }
                    }
                });
            let targets = || {
                self.edit_selection
                    .iter()
                    .filter_map(|&index| track.cues.get(index).map(|cue| cue_target(index, cue)))
                    .collect()
            };
            let has_selection = !self.edit_selection.is_empty();
            let remove = ui
                .add_enabled(has_selection, egui::Button::new("Remove selected cues"))
                .clicked();
            if remove {
                return Some(Edit::Remove(model::RemoveInput {
                    sequence_id: sequence_id.clone(),
                    cues: targets(),
                }));
            }
            let label = ui.label("Time offset");
            const MAX_OFFSET: i32 = model::MAX_TIME_MS as i32;
            ui.add(
                egui::DragValue::new(&mut self.move_delta_ms)
                    .range(-MAX_OFFSET..=MAX_OFFSET)
                    .suffix(" ms"),
            )
            .labelled_by(label.id);
            let valid_move = has_selection
                && self.move_delta_ms != 0
                && self.edit_selection.iter().all(|&index| {
                    track.cues.get(index).is_some_and(|cue| {
                        cue.start_ms
                            .checked_add_signed(self.move_delta_ms)
                            .is_some()
                            && cue
                                .end_ms
                                .checked_add_signed(self.move_delta_ms)
                                .is_some_and(|end| end <= model::MAX_TIME_MS)
                    })
                });
            ui.add_enabled(valid_move, egui::Button::new("Move selected cues"))
                .clicked()
                .then(|| {
                    Edit::Move(model::MoveInput {
                        sequence_id: sequence_id.clone(),
                        cues: targets(),
                        delta_ms: self.move_delta_ms,
                    })
                })
        })
        .body_returned
        .flatten()
    }
}

fn cue_target(index: usize, cue: &model::Cue) -> model::CueTarget {
    model::CueTarget {
        number: u16::try_from(index + 1).expect("Verified SubRip cue number"),
        start_ms: cue.start_ms,
        end_ms: cue.end_ms,
    }
}

fn time(ui: &mut egui::Ui, label: &str, value: &mut u32) {
    let label = ui.label(label);
    ui.add(
        egui::DragValue::new(value)
            .range(0..=model::MAX_TIME_MS)
            .suffix(" ms"),
    )
    .labelled_by(label.id);
}
