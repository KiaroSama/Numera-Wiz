use crate::{Action, WizApp};
use eframe::egui;
use nw_domain::{
    records::Asset,
    video_signaling::{
        COMMAND,
        sar::{Input, Patch, declared_ratio, display_ratio, parse_ratio},
    },
};

#[derive(Default)]
pub(super) struct AspectForm {
    stream: Option<u32>,
    ratio: String,
}

impl WizApp {
    pub(super) fn sample_aspect_ratio_panel(&mut self, ui: &mut egui::Ui, asset: &Asset) {
        ui.collapsing("AVC sample aspect ratio", |ui| {
            let form = &mut self.video_signal.aspect;
            let mut changed = false;
            egui::ComboBox::from_id_salt("sample-aspect-ratio-stream")
                .selected_text(form.stream.map_or_else(|| "Select a video stream".into(), |index| format!("Stream {index}")))
                .show_ui(ui, |ui| {
                    for stream in &asset.probe.streams {
                        if let Ok(ratio) = declared_ratio(&asset.probe, stream.index) {
                            changed |= ui.selectable_value(
                                &mut form.stream,
                                Some(stream.index),
                                format!("Stream {} · {}/{}", stream.index, ratio.numerator(), ratio.denominator()),
                            ).changed();
                        }
                    }
                });
            changed |= ui.add(egui::TextEdit::singleline(&mut form.ratio).hint_text("4/3")).changed();
            let stream = form.stream;
            let requested = (!form.ratio.trim().is_empty()).then(|| parse_ratio(form.ratio.trim()));
            if changed {
                self.changed();
            }
            let Some((stream_index, source)) = stream.and_then(|index| declared_ratio(&asset.probe, index).ok().map(|ratio| (index, ratio))) else {
                ui.small("Select an 8-bit 4:2:0 AVC track with a known ratio in Matroska.");
                return;
            };
            ui.label(format!("Declared sample aspect ratio: {}/{}", source.numerator(), source.denominator()));
            ui.small("Enter a numerator and denominator. The output must preserve the native decoded samples.");
            let Some(requested) = requested else { return; };
            let ratio = match requested {
                Ok(ratio) => ratio,
                Err(error) => { ui.small(error.to_string()); return; }
            };
            if ratio == source {
                ui.small("The selected stream already declares this ratio.");
                return;
            }
            let patch = Patch::SignalSampleAspectRatio { stream_index, sample_aspect_ratio: ratio };
            if let Err(error) = display_ratio(&asset.probe, patch) {
                ui.small(error.to_string());
                return;
            }
            if ui.add_enabled(
                !self.waiting && self.pending.is_none() && !self.output.trim().is_empty(),
                egui::Button::new("Review sample aspect ratio signal"),
            ).clicked() {
                let input = Input { asset_id: asset.id.clone(), output: self.output.clone(), patch };
                self.query(COMMAND, serde_json::to_value(input).expect("AVC aspect ratio input has a fixed wire shape"), Action::Plan(self.generation), ui.ctx());
            }
        });
    }
}
