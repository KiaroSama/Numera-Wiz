//! Shared scene preview, selection and revision-bound application for the inspected video clip.
use super::*;
use nw_domain::{
    commands,
    projects::SourceSpan,
    scene_analysis::{self, ApplyInput, Input, Mode, Report, parse_time},
};

#[derive(Default)]
pub(super) struct State {
    generation: Option<u64>,
    start: String,
    end: String,
    threshold: u32,
    ticks: BTreeSet<String>,
    report: Option<Report>,
}

fn source(group: &Group) -> Option<(&str, u32, &str)> {
    let data = group.source.as_ref()?;
    if data["source_kind"] != "registered" || data["media_kind"] != "video" {
        return None;
    }
    Some((
        data["asset_id"].as_str()?,
        data["stream_index"].as_u64()?.try_into().ok()?,
        data["content_sha256"].as_str()?,
    ))
}

impl WizApp {
    pub(super) fn project_scenes(&mut self, ui: &mut egui::Ui, group: &Group, edit_ready: bool) {
        let (Some((asset, stream, _)), Some(clip_id), Some(clip)) =
            (source(group), group.view.clip.as_ref(), group.clip.as_ref())
        else {
            return;
        };
        let ready = self.project_ready();
        let state = &mut self.projects.scene_edit;
        if state.generation != Some(group.key.generation) {
            *state = State {
                generation: Some(group.key.generation),
                start: "0".into(),
                end: exact(
                    clip.source_range
                        .end
                        .min(Rational::new(120, 1).expect("Fixed positive limit")),
                ),
                threshold: 10_000,
                ..Default::default()
            };
        }
        let mut scan = None;
        let mut apply = None;
        ui.collapsing("Scene changes in source clip", |ui| {
            ui.add_enabled_ui(ready, |ui| {
                let mut changed = false;
                ui.horizontal_wrapped(|ui| {
                    for (label, field) in [
                        ("Original start", &mut state.start),
                        ("Original end", &mut state.end),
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
                let find = ui.button("Preview scene candidates").clicked();
                if find || changed {
                    state.report = None;
                    state.ticks.clear();
                }
                if find {
                    scan = Some(parse_time(&state.start).and_then(|start| {
                        let range = SourceSpan {
                            start,
                            end: parse_time(&state.end)?,
                        };
                        range.duration()?;
                        Ok(Input {
                            asset_id: asset.into(),
                            stream_index: stream,
                            range,
                            threshold_milli_percent: state.threshold,
                        })
                    }));
                }
            });
            if let Some(report) = &state.report {
                ui.label(format!(
                    "{} decoded frames · {} scene changes",
                    report.scanned_frames,
                    report.candidates.len()
                ));
                egui::ScrollArea::vertical()
                    .id_salt("project-scene-candidates")
                    .max_height(170.0)
                    .show(ui, |ui| {
                        for candidate in &report.candidates {
                            let mut checked = state.ticks.contains(&candidate.source_tick);
                            let score = candidate.score_milli_percent;
                            let label = format!(
                                "{} s · tick {} · {}.{:03}%",
                                exact(candidate.timestamp),
                                candidate.source_tick,
                                score / 1000,
                                score % 1000
                            );
                            if ui.checkbox(&mut checked, label).changed() {
                                if checked {
                                    state.ticks.insert(candidate.source_tick.clone());
                                } else {
                                    state.ticks.remove(&candidate.source_tick);
                                }
                            }
                        }
                    });
                ui.horizontal_wrapped(|ui| {
                    for (mode, label) in [
                        (Mode::Cuts, "Cut selected scenes"),
                        (Mode::Markers, "Mark selected scenes"),
                        (Mode::Subclips, "Create scene subclips"),
                    ] {
                        if ui
                            .add_enabled(
                                edit_ready && !state.ticks.is_empty(),
                                egui::Button::new(label),
                            )
                            .clicked()
                        {
                            apply = Some(ApplyInput {
                                clip_id: nw_domain::projects::EntityId::parse(clip_id.clone())
                                    .expect("Correlated clip ID"),
                                mode,
                                selection: report.selection.clone(),
                                source_sha256: report.source_sha256.clone(),
                                ffmpeg_sha256: report.ffmpeg_sha256.clone(),
                                ticks: state.ticks.iter().cloned().collect(),
                            });
                        }
                    }
                });
            }
        });
        if let Some(scan) = scan {
            match scan {
                Ok(input) => self.query(
                    scene_analysis::COMMAND,
                    json!(input),
                    Action::ProjectSceneCandidates(group.key.generation),
                    ui.ctx(),
                ),
                Err(error) => self.error = Some(error.to_string()),
            }
        }
        if let Some(apply) = apply {
            self.mutate_project(scene_analysis::APPLY_COMMAND, json!(apply), ui.ctx());
        }
    }

    pub(crate) fn receive_project_scenes(
        &mut self,
        generation: u64,
        result: Value,
        request: &Request,
    ) -> Result<(), String> {
        let Some(group) = self
            .projects
            .group
            .as_ref()
            .filter(|group| group.key.generation == generation)
        else {
            return Ok(());
        };
        let selection: Input =
            commands::parse(request.params.clone()).map_err(|error| error.to_string())?;
        let report: Report = commands::parse(result).map_err(|error| error.to_string())?;
        if report.selection != selection
            || source(group)
                != Some((
                    selection.asset_id.as_str(),
                    selection.stream_index,
                    report.source_sha256.as_str(),
                ))
        {
            return Err("Scene scan source, stream or captured range differs".into());
        }
        self.projects.scene_edit.report = Some(report);
        Ok(())
    }
}
