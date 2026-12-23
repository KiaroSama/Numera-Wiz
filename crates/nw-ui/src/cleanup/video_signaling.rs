mod estimate;
mod inspect;
mod sar;

use crate::{Action, WizApp};
use eframe::egui;
use nw_domain::{
    records::Asset,
    video_signaling::{COMMAND, Input, Patch, Range, declared_range},
};

#[derive(Default)]
pub(crate) struct VideoSignalForm {
    stream: Option<u32>,
    estimate: estimate::RangeForm,
    inspection: inspect::DeclarationForm,
    aspect: sar::AspectForm,
}

impl WizApp {
    pub(super) fn video_signaling_panel(&mut self, ui: &mut egui::Ui, asset: &Asset) {
        ui.collapsing("AVC video range signaling", |ui| {
            let selected = &mut self.video_signal.stream;
            let mut changed = false;
            egui::ComboBox::from_id_salt("range-video-stream")
                .selected_text(
                    selected
                        .map_or_else(|| "Select a video stream".into(), |index| format!("Stream {index}")),
                )
                .show_ui(ui, |ui| {
                    for stream in &asset.probe.streams {
                        if let Ok(range) = declared_range(&asset.probe, stream.index) {
                            changed |= ui
                                .selectable_value(
                                    selected,
                                    Some(stream.index),
                                    format!("Stream {} · {}", stream.index, range.label()),
                                )
                                .changed();
                        }
                    }
                });
            let eligible = selected
                .and_then(|index| declared_range(&asset.probe, index).ok().map(|range| (index, range)));
            if changed {
                self.changed();
            }
            let Some((stream_index, source_range)) = eligible else {
                ui.small("Select an explicitly tagged 8-bit 4:2:0 AVC track in Matroska.");
                return;
            };
            let range = match source_range {
                Range::Full => Range::Limited,
                Range::Limited => Range::Full,
            };
            ui.label(format!("Declared input range: {}", source_range.label()));
            ui.small("Range signal only. The reviewed output must retain the original decoded sample values.");
            if ui
                .add_enabled(
                    !self.waiting && self.pending.is_none() && !self.output.trim().is_empty(),
                    egui::Button::new(format!("Review {} range signal", range.label())),
                )
                .clicked()
            {
                let input = Input {
                    asset_id: asset.id.clone(),
                    output: self.output.clone(),
                    patch: Patch::SignalOnly { stream_index, range },
                };
                self.query(
                    COMMAND,
                    serde_json::to_value(input).expect("Video range input has a fixed wire shape"),
                    Action::Plan(self.generation),
                    ui.ctx(),
                );
            }
        });
        self.original_range_estimate_panel(ui, asset);
        self.sample_aspect_ratio_panel(ui, asset);
    }
}
