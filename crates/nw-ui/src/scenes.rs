//! Inspect exact source scene candidates using the normal owner command client.
use super::{Action, WizApp};
use eframe::egui;
use nw_domain::{
    commands::{self, Request},
    mux::StreamKind,
    projects::SourceSpan,
    records::Asset,
    scene_analysis::{COMMAND, Input, Report, parse_time},
};
use serde_json::{Value, json};

pub(super) struct Scenes {
    asset_id: String,
    stream: u32,
    start: String,
    end: String,
    threshold: u32,
    report: Option<Report>,
}

impl Default for Scenes {
    fn default() -> Self {
        Self {
            asset_id: String::new(),
            stream: 0,
            start: "0".into(),
            end: "2".into(),
            threshold: 10_000,
            report: None,
        }
    }
}

impl WizApp {
    pub(super) fn scenes_panel(&mut self, ui: &mut egui::Ui, asset: &Asset) {
        let mut video = asset
            .probe
            .streams
            .iter()
            .filter(|stream| stream.kind == StreamKind::Video && !stream.attached_picture());
        let Some(first) = video.next() else {
            return;
        };
        if asset.probe.is_still_image() {
            return;
        }
        let ready = self.request_idle();
        ui.collapsing("Scene changes", |ui| {
            let state = &mut self.scenes;
            if state.asset_id != asset.id {
                *state = Scenes {
                    asset_id: asset.id.clone(),
                    stream: first.index,
                    ..Default::default()
                };
            }
            let mut scan = false;
            let mut changed = false;
            ui.add_enabled_ui(ready, |ui| {
                egui::ComboBox::from_id_salt("scene-stream")
                    .selected_text(format!("Video stream {}", state.stream))
                    .show_ui(ui, |ui| {
                        for stream in std::iter::once(first).chain(video) {
                            changed |= ui
                                .selectable_value(
                                    &mut state.stream,
                                    stream.index,
                                    format!("Video stream {}", stream.index),
                                )
                                .changed();
                        }
                    });
                ui.horizontal_wrapped(|ui| {
                    for (label, field) in [
                        ("Source start", &mut state.start),
                        ("Source end", &mut state.end),
                    ] {
                        ui.label(label);
                        changed |= ui
                            .add(
                                egui::TextEdit::singleline(field)
                                    .desired_width(85.0)
                                    .char_limit(42),
                            )
                            .changed();
                    }
                    ui.label("Threshold (0.001%)");
                    changed |= ui
                        .add(
                            egui::DragValue::new(&mut state.threshold)
                                .range(1..=100_000)
                                .speed(100.0),
                        )
                        .changed();
                });
                scan = ui.button("Find scene changes").clicked();
            });
            if changed || scan {
                state.report = None;
            }
            if scan {
                let range = parse_time(&state.start).and_then(|start| {
                    Ok(SourceSpan {
                        start,
                        end: parse_time(&state.end)?,
                    })
                });
                match range {
                    Ok(range) => {
                        let input = Input {
                            asset_id: asset.id.clone(),
                            stream_index: state.stream,
                            range,
                            threshold_milli_percent: state.threshold,
                        };
                        self.query(COMMAND, json!(input), Action::SceneCandidates, ui.ctx());
                    }
                    Err(error) => self.error = Some(error.to_string()),
                }
            }
            if let Some(report) = &self.scenes.report {
                ui.label(format!(
                    "{} decoded frames · {} scene changes",
                    report.scanned_frames,
                    report.candidates.len()
                ));
                egui::ScrollArea::vertical()
                    .id_salt("scene-candidates")
                    .max_height(200.0)
                    .show(ui, |ui| {
                        for candidate in &report.candidates {
                            let score = candidate.score_milli_percent;
                            ui.label(format!(
                                "{}/{} s · tick {} · {}.{:03}%",
                                candidate.timestamp.numerator(),
                                candidate.timestamp.denominator(),
                                candidate.source_tick,
                                score / 1000,
                                score % 1000
                            ));
                        }
                    });
            }
        });
    }

    pub(super) fn receive_scenes(
        &mut self,
        result: Value,
        request: &Request,
    ) -> Result<(), String> {
        let report: Report = commands::parse(result).map_err(|error| error.to_string())?;
        let selection: Input =
            commands::parse(request.params.clone()).map_err(|error| error.to_string())?;
        if report.selection != selection
            || self.selected_asset().is_none_or(|asset| {
                asset.id != selection.asset_id || asset.identity.sha256 != report.source_sha256
            })
        {
            return Err("Scene report differs from the selected source or captured range".into());
        }
        self.scenes.report = Some(report);
        Ok(())
    }
}
