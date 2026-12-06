//! The shared Inspector shows original and project source timecode for the exact selection.
use super::*;
use nw_domain::projects::{EntityId, source_timecode as model};

pub(super) struct Editor {
    pub(super) report: model::Report,
    start: String,
    tape: String,
    numeric_drop_frame: bool,
}

impl Editor {
    fn new(report: model::Report) -> Self {
        let (start, tape) = match &report.interpretation {
            Some(known) => (
                known.timecode.clone(),
                known.tape_name.clone().unwrap_or_default(),
            ),
            None => match &report.original {
                model::Original::Declared { timecode, .. } => (timecode.clone(), String::new()),
                _ => (String::new(), String::new()),
            },
        };
        Self {
            report,
            start,
            tape,
            numeric_drop_frame: false,
        }
    }

    fn controls(
        &mut self,
        ui: &mut egui::Ui,
        ready: bool,
    ) -> Option<Result<model::UpdateInput, String>> {
        ui.add_enabled_ui(ready, |ui| {
            ui.collapsing("Edit project source timecode", |ui| {
                if ui
                    .add_enabled(
                        self.report.interpretation.is_some(),
                        egui::Button::new("Restore original timecode"),
                    )
                    .clicked()
                {
                    return Some(Ok(self.request(model::Change::Reset)));
                }
                let Some(rate) = self.report.declared_stream_rate else {
                    ui.small("Set requires a supported declared picture rate.");
                    return None;
                };
                ui.label(format!("Declared picture rate: {} fps", exact(rate)));
                ui.label("Start timecode or frame count since midnight");
                ui.add(egui::TextEdit::singleline(&mut self.start).char_limit(11));
                let numeric =
                    !self.start.is_empty() && self.start.bytes().all(|byte| byte.is_ascii_digit());
                ui.add_enabled(
                    numeric,
                    egui::Checkbox::new(&mut self.numeric_drop_frame, "Drop-frame count"),
                );
                ui.label("Tape name (optional)");
                ui.add(egui::TextEdit::singleline(&mut self.tape).char_limit(128));
                if ui.button("Save project timecode").clicked() {
                    return Some(
                        model::Origin::from_text(&self.start, numeric && self.numeric_drop_frame)
                            .map(|origin| {
                                self.request(model::Change::Set {
                                    origin,
                                    rate,
                                    tape_name: (!self.tape.is_empty()).then(|| self.tape.clone()),
                                })
                            })
                            .map_err(|error| error.message),
                    );
                }
                None
            })
            .body_returned
            .flatten()
        })
        .inner
    }

    fn request(&self, change: model::Change) -> model::UpdateInput {
        model::UpdateInput {
            source_binding_id: self.report.source_binding_id.clone(),
            asset_id: self.report.asset_id.clone(),
            change,
        }
    }
}

impl WizApp {
    pub(super) fn project_source_timecode(&mut self, ui: &mut egui::Ui, group: &Group) {
        let Some(selection) = selection(group) else {
            return;
        };
        let ready = self.project_ready();
        if ui
            .add_enabled(ready, egui::Button::new("Inspect original timecode"))
            .clicked()
        {
            self.submit_project_source_timecode(selection, ui.ctx());
        }
        if self.projects.stale {
            return;
        }
        let Some(editor) = self
            .projects
            .source_timecode
            .as_mut()
            .filter(|editor| matches_group(&editor.report, group))
        else {
            return;
        };
        let report = &editor.report;
        match &report.original {
            model::Original::Declared {
                timecode,
                basis,
                rate,
                drop_frame,
                ..
            } => {
                ui.label(format!(
                    "Original timecode: {timecode} at {} fps ({})",
                    exact(*rate),
                    if *drop_frame {
                        "drop-frame"
                    } else {
                        "non-drop"
                    }
                ));
                ui.small(match basis {
                    model::Basis::VideoStreamTag => "Registered picture stream tag",
                    model::Basis::SinglePictureContainerTag => {
                        "Registered single-picture container tag"
                    }
                });
            }
            model::Original::Missing => {
                ui.small("The registered original has no declared timecode for this picture.");
            }
            model::Original::Unavailable { reason } => {
                ui.small(match reason {
                    model::Issue::ConflictingTags => {
                        "The registered original contains conflicting timecode tags."
                    }
                    model::Issue::AmbiguousContainerTag => {
                        "The container timecode cannot be assigned to this picture stream."
                    }
                    model::Issue::UnsupportedRate => {
                        "The original has no supported, consistent timecode rate."
                    }
                    model::Issue::InvalidTimecode => {
                        "The original timecode is invalid at its declared rate."
                    }
                });
            }
        }
        if let Some(interpretation) = &report.interpretation {
            ui.label(format!(
                "Project source timecode: {}",
                interpretation.timecode
            ));
            if let Some(tape) = &interpretation.tape_name {
                ui.label(format!("Project tape: {tape}"));
            }
        }
        if let Some(change) = editor.controls(ui, ready) {
            match change {
                Ok(input) => self.update_project_source_timecode(input, ui.ctx()),
                Err(error) => self.error = Some(error),
            }
        }
    }

    pub(super) fn update_project_source_timecode(
        &mut self,
        input: model::UpdateInput,
        ctx: &egui::Context,
    ) {
        match input.interpretation() {
            Ok(_) => self.mutate_project(model::UPDATE, json!(input), ctx),
            Err(error) => self.error = Some(error.message),
        }
    }

    pub(super) fn submit_project_source_timecode(
        &mut self,
        selection: model::Input,
        ctx: &egui::Context,
    ) {
        let Some(group) = self.projects.group.as_ref() else {
            return;
        };
        self.query_with_project(
            model::COMMAND,
            json!(selection),
            Some(ProjectRef {
                id: group.key.project.clone(),
                expected_revision: None,
            }),
            self.project_action(Phase::SourceTimecode),
            ctx,
        );
    }

    pub(super) fn accept_project_source_timecode(
        &mut self,
        result: Value,
        request: &Request,
        receipt: Option<&str>,
    ) -> Result<(), String> {
        let report: model::Report =
            serde_json::from_value(result).map_err(|error| error.to_string())?;
        let selected: model::Input =
            serde_json::from_value(request.params.clone()).map_err(|error| error.to_string())?;
        if self.projects.stale
            || receipt.is_some()
            || request.command.id != model::COMMAND
            || request
                .project
                .as_ref()
                .is_none_or(|reference| reference.id != report.project_id.as_str())
            || report.selection != selected
            || self
                .projects
                .group
                .as_ref()
                .is_none_or(|group| !matches_group(&report, group))
        {
            return Err(
                "The timecode report differs from the captured project, occurrence or original"
                    .into(),
            );
        }
        self.projects.source_timecode = Some(Editor::new(report));
        Ok(())
    }
}

fn selection(group: &Group) -> Option<model::Input> {
    let source = group.source.as_ref()?;
    if source["source_kind"] != "registered" || source["media_kind"] != "video" {
        return None;
    }
    Some(model::Input {
        clip_id: EntityId::parse(group.view.clip.as_deref()?).ok()?,
        revision: Revision::parse(&group.key.revision).ok()?,
    })
}

fn matches_group(report: &model::Report, group: &Group) -> bool {
    report.project_id.as_str() == group.key.project
        && selection(group).as_ref() == Some(&report.selection)
        && group.source.as_ref().is_some_and(|source| {
            source["id"] == report.source_binding_id.as_str()
                && source["asset_id"] == report.asset_id.as_str()
                && source["content_sha256"] == report.source_sha256
                && source["probe_sha256"] == report.probe_sha256
                && source["stream_index"].as_u64() == Some(u64::from(report.stream_index))
        })
}
