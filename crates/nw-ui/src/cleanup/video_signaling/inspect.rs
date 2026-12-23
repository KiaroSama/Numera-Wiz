//! Inspect the registered video declarations without starting a media process.
use crate::{Action, WizApp};
use eframe::egui;
use nw_domain::{
    commands::Request,
    mux::StreamKind,
    records::Asset,
    video_signaling::inspect::{COMMAND, Report},
};
use serde_json::{Value, json};

#[derive(Default)]
pub(crate) struct DeclarationForm {
    stream: Option<u32>,
    report: Option<Report>,
}

impl WizApp {
    pub(in crate::cleanup) fn declared_video_panel(&mut self, ui: &mut egui::Ui, asset: &Asset) {
        if asset.probe.is_still_image() {
            return;
        }
        let videos = asset
            .probe
            .streams
            .iter()
            .filter(|stream| stream.kind == StreamKind::Video && !stream.attached_picture());
        if videos.clone().next().is_none() {
            return;
        }
        ui.collapsing("Declared video signaling", |ui| {
            let idle = self.request_idle();
            let state = &mut self.video_signal.inspection;
            ui.add_enabled_ui(idle, |ui| {
                egui::ComboBox::from_id_salt("declaration-video-stream")
                    .selected_text(state.stream.map_or_else(
                        || "Select a video stream".into(),
                        |index| format!("Stream {index}"),
                    ))
                    .show_ui(ui, |ui| {
                        for video in videos {
                            if ui
                                .selectable_value(
                                    &mut state.stream,
                                    Some(video.index),
                                    format!("Stream {}", video.index),
                                )
                                .changed()
                            {
                                state.report = None;
                            }
                        }
                    });
            });
            let requested = state.stream.filter(|_| {
                ui.add_enabled(idle, egui::Button::new("Read declarations"))
                    .clicked()
            });
            if let Some(report) = &state.report {
                show(ui, report);
            }
            if let Some(stream) = requested {
                self.query(
                    COMMAND,
                    json!({"asset_id":asset.id,"stream_index":stream}),
                    Action::VideoSignalInspect,
                    ui.ctx(),
                );
            }
        });
    }

    pub(crate) fn accept_declared_video(
        &mut self,
        request: &Request,
        result: Value,
        receipt: Option<&str>,
    ) -> Result<(), String> {
        let report: Report = serde_json::from_value(result).map_err(|error| error.to_string())?;
        let asset = self
            .selected_asset()
            .ok_or("Video declarations have no selected asset")?;
        if receipt.is_some()
            || request.command.id != COMMAND
            || request.params["asset_id"] != asset.id
            || request.params["stream_index"] != report.stream_index
            || report.asset_id != asset.id
            || report.source_sha256 != asset.identity.sha256
            || Some(report.stream_index) != self.video_signal.inspection.stream
        {
            return Err("Video declarations belong to a different source or request".into());
        }
        self.video_signal.inspection.report = Some(report);
        Ok(())
    }
}

fn show(ui: &mut egui::Ui, report: &Report) {
    let aspect = report
        .sample_aspect_ratio
        .map(|ratio| format!("{}:{}", ratio.numerator(), ratio.denominator()));
    egui::Grid::new("video-declaration-values").show(ui, |ui| {
        for (name, value) in [
            ("Codec", Some(report.codec.as_str())),
            ("Pixel format", report.pixel_format.as_deref()),
            ("Color range", report.color_range.map(|range| range.label())),
            ("Color primaries", report.color_primaries.as_deref()),
            ("Transfer function", report.color_transfer.as_deref()),
            ("Color matrix", report.color_matrix.as_deref()),
            ("Sample aspect ratio", aspect.as_deref()),
        ] {
            ui.label(name);
            ui.label(value.unwrap_or("Unspecified"));
            ui.end_row();
        }
    });
}
