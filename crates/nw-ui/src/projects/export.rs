//! Review and queue the same timeline export contracts as the typed CLI.
use super::*;
use nw_domain::media::CaptionMux;
use nw_domain::media_execution::decode_reviewed_media_plan;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) enum TimelineExportMode {
    #[default]
    Mixed,
    MixedWithCaptions,
    Finite,
}

impl TimelineExportMode {
    fn command(self) -> &'static str {
        match self {
            Self::Mixed | Self::MixedWithCaptions => "timeline.render_mixed",
            Self::Finite => "timeline.render",
        }
    }
}

impl WizApp {
    pub(super) fn review_timeline_export(&mut self, ctx: &egui::Context) {
        if !self.project_ready() || self.projects.source_form {
            return;
        }
        let group = self.projects.group.as_ref().expect("Ready group");
        let Some(sequence) = &group.view.sequence else {
            return;
        };
        let mode = self.projects.export_mode;
        let mut params = json!({"sequence_id":sequence,"revision":group.key.revision,
            "range":group.view.range,"output":{"container":"matroska","video_codec":"ffv1",
                "audio_codec":"pcm_s16le","destination":{"kind":"download"}}});
        match mode {
            TimelineExportMode::Mixed => params["contract_kind"] = json!("media_v2"),
            TimelineExportMode::MixedWithCaptions => {
                params["contract_kind"] = json!("media_v2");
                params["output"]["captions"] = json!(CaptionMux::Subrip);
            }
            TimelineExportMode::Finite => params["output"]["audio"] = json!("silence"),
        }
        let project = ProjectRef {
            id: group.key.project.clone(),
            expected_revision: None,
        };
        self.projects.export_review = None;
        self.query_with_project(
            mode.command(),
            params,
            Some(project),
            self.project_action(Phase::ExportReview),
            ctx,
        );
    }
    pub(super) fn accept_timeline_export(
        &mut self,
        result: Value,
        request: &Request,
    ) -> Result<(), String> {
        let raw = serde_json::to_string(&result).map_err(|error| error.to_string())?;
        let plan = decode_reviewed_media_plan(&raw).map_err(|error| error.message)?;
        let group = self
            .projects
            .group
            .as_ref()
            .ok_or("No displayed project to export")?;
        let (mode, project, sequence, revision, range) = match &plan {
            ReviewedMediaPlan::V1(plan) => {
                let capture = &plan.payload.capture;
                (
                    TimelineExportMode::Finite,
                    &capture.project_id,
                    &capture.sequence_id,
                    &capture.project_revision,
                    capture.range,
                )
            }
            ReviewedMediaPlan::V2(plan) => {
                let capture = &plan.payload.capture;
                let expected = serde_json::to_value(&plan.payload.output)
                    .map_err(|error| error.to_string())?;
                if request.params["output"] != expected {
                    return Err("Export plan differs from the requested output settings".into());
                }
                (
                    match plan.payload.output.captions {
                        Some(CaptionMux::Subrip) => TimelineExportMode::MixedWithCaptions,
                        None => TimelineExportMode::Mixed,
                    },
                    &capture.project_id,
                    &capture.sequence_id,
                    &capture.project_revision,
                    capture.range,
                )
            }
        };
        if mode != self.projects.export_mode
            || mode.command() != request.command.id
            || project.as_str() != group.key.project
            || group.view.sequence.as_deref() != Some(sequence.as_str())
            || revision.to_string() != group.key.revision
            || request.params["range"] != json!(range)
            || range != group.view.range
        {
            return Err("Export plan differs from the selected mode, sequence or range".into());
        }
        self.projects.export_review = Some(plan);
        Ok(())
    }

    pub(super) fn queue_timeline_export(&mut self, ctx: &egui::Context) {
        if !self.project_ready() || self.projects.source_form {
            return;
        }
        let Some(plan) = &self.projects.export_review else {
            return;
        };
        let raw = match plan {
            ReviewedMediaPlan::V1(plan) => serde_json::to_string(plan),
            ReviewedMediaPlan::V2(plan) => serde_json::to_string(plan),
        };
        match raw {
            Ok(raw) => self.mutate(
                "jobs.submit",
                json!({"media_plan_json":raw}),
                self.project_action(Phase::ExportSubmit),
                ctx,
            ),
            Err(error) => self.error = Some(error.to_string()),
        }
    }

    pub(super) fn timeline_export_controls(&mut self, ui: &mut egui::Ui, group: &Group) {
        ui.collapsing("Export timeline range", |ui| {
            let idle = self.project_ready() && !self.projects.source_form;
            ui.label(format!(
                "{}–{} seconds · FFV1 / PCM",
                exact(group.view.range.start),
                exact(group.view.range.end)
            ));
            if ui
                .add_enabled(idle, egui::Button::new("Review export"))
                .clicked()
            {
                self.review_timeline_export(ui.ctx());
            }
            if let Some(plan) = &self.projects.export_review {
                ui.label(match plan {
                    ReviewedMediaPlan::V1(plan) => format!(
                        "{} video frames with silence",
                        plan.payload.output.video_frames
                    ),
                    ReviewedMediaPlan::V2(plan) => {
                        let sources = plan.payload.sources.len();
                        match &plan.payload.captions {
                            Some(captions) => format!(
                                "{sources} registered streams · {} SubRip cues ({})",
                                captions.cue_count, captions.matroska_language
                            ),
                            None => format!("{sources} registered streams"),
                        }
                    }
                });
                if ui
                    .add_enabled(idle, egui::Button::new("Queue reviewed export"))
                    .clicked()
                {
                    self.queue_timeline_export(ui.ctx());
                }
            }
            let reviewed_mode = self.projects.export_mode;
            ui.add_enabled_ui(self.project_ready() && !self.projects.source_form, |ui| {
                ui.horizontal_wrapped(|ui| {
                    ui.label("Export mode");
                    ui.selectable_value(
                        &mut self.projects.export_mode,
                        TimelineExportMode::Mixed,
                        "Mixed picture and sound",
                    );
                    ui.selectable_value(
                        &mut self.projects.export_mode,
                        TimelineExportMode::MixedWithCaptions,
                        "Mixed with SubRip captions",
                    );
                    ui.selectable_value(
                        &mut self.projects.export_mode,
                        TimelineExportMode::Finite,
                        "Solid color with silence",
                    );
                });
            });
            if self.projects.export_mode != reviewed_mode {
                self.projects.export_review = None;
            }
        });
    }
}
