//! Edit a cue from the exact committed SubRip sidecar shown in the panel.
use super::{EntityId, Value, model};
use eframe::egui;

pub(super) enum Edit {
    Split(model::SplitInput),
    Retime(model::RetimeInput),
    Merge(model::MergeInput),
}

impl Edit {
    pub(super) fn request(self) -> (&'static str, serde_json::Result<Value>) {
        match self {
            Self::Split(input) => (model::SPLIT, serde_json::to_value(input)),
            Self::Retime(input) => (model::RETIME, serde_json::to_value(input)),
            Self::Merge(input) => (model::MERGE, serde_json::to_value(input)),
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
        let target = model::CueTarget {
            number: u16::try_from(self.selected + 1).expect("Verified SubRip cue number"),
            start_ms: cue.start_ms,
            end_ms: cue.end_ms,
        };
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
                        .map(|(offset, cue)| model::CueTarget {
                            number: u16::try_from(self.selected + offset + 1)
                                .expect("Verified SubRip cue number"),
                            start_ms: cue.start_ms,
                            end_ms: cue.end_ms,
                        })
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
