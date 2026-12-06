use crate::{Action, WizApp};
use eframe::egui;
use nw_domain::{
    records::Asset,
    video_signaling::estimate::{COMMAND, Input, Report, STRIDES, declared_native_range},
};

pub(super) struct RangeForm {
    selected: Option<u32>,
    stride: u16,
    report: Option<Report>,
}

impl Default for RangeForm {
    fn default() -> Self {
        Self {
            selected: None,
            stride: 30,
            report: None,
        }
    }
}

impl WizApp {
    pub(super) fn original_range_estimate_panel(&mut self, ui: &mut egui::Ui, asset: &Asset) {
        ui.collapsing("Estimate original video range", |ui| {
            let state = &mut self.video_signal.estimate;
            let mut changed = false;
            egui::ComboBox::from_id_salt("native-estimate-stream")
                .selected_text(state.selected.map_or_else(
                    || "Select a video stream".into(),
                    |index| format!("Stream {index}"),
                ))
                .show_ui(ui, |ui| {
                    for stream in &asset.probe.streams {
                        if declared_native_range(&asset.probe, stream.index).is_ok() {
                            changed |= ui
                                .selectable_value(
                                    &mut state.selected,
                                    Some(stream.index),
                                    format!("Stream {}", stream.index),
                                )
                                .changed();
                        }
                    }
                });
            egui::ComboBox::from_id_salt("native-estimate-stride")
                .selected_text(format!("Every {} frames", state.stride))
                .show_ui(ui, |ui| {
                    for stride in STRIDES {
                        changed |= ui
                            .selectable_value(
                                &mut state.stride,
                                stride,
                                format!("Every {stride} frames"),
                            )
                            .changed();
                    }
                });
            if changed {
                state.report = None;
            }
            let request = state
                .selected
                .filter(|index| declared_native_range(&asset.probe, *index).is_ok())
                .map(|stream_index| Input {
                    asset_id: asset.id.clone(),
                    stream_index,
                    stride: state.stride,
                });
            if request.is_none() {
                ui.small("Select a native 8-bit 4:2:0 video stream at or below 2,073,600 pixels.");
            }
            if ui
                .add_enabled(
                    self.request_idle() && request.is_some(),
                    egui::Button::new("Measure original samples"),
                )
                .clicked()
                && let Some(input) = request
            {
                self.video_signal.estimate.report = None;
                self.query(
                    COMMAND,
                    serde_json::to_value(input).expect("Range estimate input is fixed"),
                    Action::VideoRangeEstimate,
                    ui.ctx(),
                );
            }
            if let Some(report) = &self.video_signal.estimate.report {
                show_report(ui, report);
            }
        });
    }

    pub(crate) fn accept_original_range_estimate(
        &mut self,
        result: serde_json::Value,
    ) -> Result<(), String> {
        let report: Report = serde_json::from_value(result).map_err(|error| error.to_string())?;
        let state = &self.video_signal.estimate;
        if state.selected == Some(report.stream_index)
            && state.stride == report.stride
            && self.selected_asset().is_some_and(|asset| {
                asset.id == report.asset_id && asset.identity.sha256 == report.source_sha256
            })
        {
            self.video_signal.estimate.report = Some(report);
        }
        Ok(())
    }
}

fn show_report(ui: &mut egui::Ui, report: &Report) {
    ui.label(report.coverage.label());
    ui.label(format!(
        "{} samples on the 1-in-{} decoded frame grid",
        report.samples.len(),
        report.stride
    ));
    let declared = report
        .declared_range
        .map_or("Unspecified", |value| value.label());
    ui.label(format!("Declared range: {declared}"));
    ui.label(report.summary.hint.label());
    if let Some((low, high)) = report
        .summary
        .median_luma_min
        .zip(report.summary.median_luma_max)
    {
        ui.label(format!("Median native luma extrema: {low:.1} to {high:.1}"));
    }
    ui.small(format!(
        "{} limited-compatible · {} possible full-range · {} indeterminate",
        report.summary.limited_compatible_frames,
        report.summary.possible_full_range_frames,
        report.summary.indeterminate_frames,
    ));
    ui.small(&report.limitation);
    ui.collapsing("Sampled luma codes", |ui| {
        for sample in &report.samples {
            ui.label(format!(
                "Frame {} · minimum {} · maximum {}",
                sample.decoded_frame_index, sample.codes.y.min, sample.codes.y.max,
            ));
        }
    });
}
