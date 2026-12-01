//! Edit a cue from the exact committed SubRip sidecar shown in the panel.
use super::{EntityId, Value, model};
use eframe::egui;

pub(super) enum Edit {
    Split(model::SplitInput),
    Retime(model::RetimeInput),
}

impl Edit {
    pub(super) fn request(self) -> (&'static str, serde_json::Result<Value>) {
        match self {
            Self::Split(input) => (model::SPLIT, serde_json::to_value(input)),
            Self::Retime(input) => (model::RETIME, serde_json::to_value(input)),
        }
    }
}

pub(super) struct Editor {
    selected: usize,
    at_ms: u32,
    start_ms: u32,
    end_ms: u32,
}

impl Editor {
    pub(super) fn new(track: &model::CaptionTrack) -> Self {
        let mut editor = Self {
            selected: 0,
            at_ms: 0,
            start_ms: 0,
            end_ms: 0,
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
        retime.inner.then(|| {
            Edit::Retime(model::RetimeInput {
                sequence_id: sequence_id.clone(),
                cue: target,
                start_ms: self.start_ms,
                end_ms: self.end_ms,
            })
        })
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
