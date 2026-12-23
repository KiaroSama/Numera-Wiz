//! Present the owner's checked scope pixels without recomputing the signal.
use super::*;
use nw_domain::{
    projects::{EntityId, ProjectId},
    scopes::{
        COMMAND, STATISTICS_COMMAND, ScopeKind, ScopeRequest, ScopeResult, SignalProfile,
        StatisticsRequest, StatisticsResult,
    },
};

pub(super) enum ScopeMode {
    Raster(ScopeKind),
    Statistics,
}

pub(super) struct ScopeImage {
    selection: ScopeRequest,
    texture: egui::TextureHandle,
}

fn label(kind: ScopeKind) -> &'static str {
    match kind {
        ScopeKind::LumaHistogram => "Luma histogram",
        ScopeKind::LumaWaveform => "Luma waveform",
        ScopeKind::RgbParade => "RGB parade",
        ScopeKind::ChromaVectorscope => "Chroma vectorscope",
    }
}

impl WizApp {
    pub(super) fn request_timeline_scope(
        &mut self,
        mode: ScopeMode,
        ctx: &egui::Context,
    ) -> Result<(), String> {
        let group = self
            .projects
            .group
            .as_ref()
            .ok_or("Open a captured sequence first")?;
        let generation = self
            .projects
            .scope_generation
            .checked_add(1)
            .ok_or("Reopen the workspace to request another scope")?;
        let mut params = json!({
            "sequence_id":group.view.sequence,
            "revision":group.key.revision,
            "at":self.projects.forms.preview_at.value()?,
            "generation":generation,
        });
        let (command, phase) = match mode {
            ScopeMode::Raster(kind) => {
                params["kind"] = json!(kind);
                (COMMAND, Phase::ScopeImage)
            }
            ScopeMode::Statistics => (STATISTICS_COMMAND, Phase::ScopeStatistics),
        };
        let project = ProjectRef {
            id: group.key.project.clone(),
            expected_revision: None,
        };
        self.projects.scope_generation = generation;
        self.projects.scope_image = None;
        self.projects.scope_statistics = None;
        self.query_with_project(
            command,
            params,
            Some(project),
            self.project_action(phase),
            ctx,
        );
        Ok(())
    }

    fn scope_is_current(
        &self,
        project: &ProjectId,
        sequence: &EntityId,
        revision: Revision,
        at: Rational,
        generation: u32,
    ) -> bool {
        self.projects.group.as_ref().is_some_and(|group| {
            group.key.project == project.as_str()
                && group.view.sequence.as_deref() == Some(sequence.as_str())
                && group.key.revision == revision.to_string()
        }) && !self.projects.stale
            && self.projects.scope_generation == generation
            && self.projects.forms.preview_at.value().ok() == Some(at)
    }

    pub(super) fn accept_timeline_scope(
        &mut self,
        request: &Request,
        result: Value,
        ctx: &egui::Context,
    ) -> Result<(), String> {
        let frame: ScopeResult =
            serde_json::from_value(result).map_err(|error| error.to_string())?;
        let expected: ScopeRequest =
            serde_json::from_value(request.params.clone()).map_err(|error| error.to_string())?;
        if frame.selection != expected
            || !self.scope_is_current(
                &frame.project_id,
                &expected.sequence_id,
                expected.revision,
                expected.at,
                expected.generation,
            )
        {
            return Err("Signal scope differs from the current captured frame".into());
        }
        if frame.interval.start != expected.at || frame.interval.end <= expected.at {
            return Err("Invalid signal scope frame interval".into());
        }
        let rgba = frame.verified_rgba().map_err(|error| error.message)?;
        let image = egui::ColorImage::from_rgba_unmultiplied([frame.width, frame.height], &rgba);
        let texture = ctx.load_texture(
            "timeline-signal-scope",
            image,
            egui::TextureOptions::NEAREST,
        );
        self.projects.scope_image = Some(ScopeImage {
            selection: expected,
            texture,
        });
        Ok(())
    }

    pub(super) fn accept_signal_statistics(
        &mut self,
        request: &Request,
        result: Value,
    ) -> Result<(), String> {
        let measured: StatisticsResult =
            serde_json::from_value(result).map_err(|error| error.to_string())?;
        let expected: StatisticsRequest =
            serde_json::from_value(request.params.clone()).map_err(|error| error.to_string())?;
        if measured.selection != expected
            || !self.scope_is_current(
                &measured.project_id,
                &expected.sequence_id,
                expected.revision,
                expected.at,
                expected.generation,
            )
            || measured.signal_profile != SignalProfile::MonitorRgb8ToBt709Limited
            || measured.interval.start != expected.at
            || measured.interval.end <= expected.at
        {
            return Err("Signal statistics differ from the current captured frame".into());
        }
        measured
            .statistics
            .validate()
            .map_err(|error| error.message)?;
        self.projects.scope_statistics = Some(measured);
        Ok(())
    }

    pub(super) fn timeline_scope_controls(&mut self, ui: &mut egui::Ui, group: &Group, idle: bool) {
        ui.collapsing("Signal scopes", |ui| {
            ui.horizontal_wrapped(|ui| {
                for kind in [
                    ScopeKind::LumaHistogram,
                    ScopeKind::LumaWaveform,
                    ScopeKind::RgbParade,
                    ScopeKind::ChromaVectorscope,
                ] {
                    if ui
                        .add_enabled(idle, egui::Button::new(label(kind)))
                        .clicked()
                        && let Err(error) =
                            self.request_timeline_scope(ScopeMode::Raster(kind), ui.ctx())
                    {
                        self.error = Some(error);
                    }
                }
                if ui
                    .add_enabled(idle, egui::Button::new("Signal statistics"))
                    .clicked()
                    && let Err(error) = self.request_timeline_scope(ScopeMode::Statistics, ui.ctx())
                {
                    self.error = Some(error);
                }
            });
            if let Some(scope) = &self.projects.scope_image
                && self.projects.forms.preview_at.value().ok() == Some(scope.selection.at)
                && scope.selection.revision.to_string() == group.key.revision
                && !self.projects.stale
            {
                let profile = match scope.selection.kind.signal_profile() {
                    SignalProfile::MonitorRgb8FullRange => "RGB full range",
                    SignalProfile::MonitorRgb8ToBt709Limited => "BT.709 limited",
                };
                ui.small(format!(
                    "{} · {profile} · {} s",
                    label(scope.selection.kind),
                    exact(scope.selection.at)
                ));
                let (width, height) = scope.selection.kind.dimensions();
                let rendered_width = ui.available_width().clamp(1.0, width as f32);
                ui.image((
                    scope.texture.id(),
                    egui::vec2(
                        rendered_width,
                        rendered_width * height as f32 / width as f32,
                    ),
                ));
            }
            if let Some(measured) = &self.projects.scope_statistics
                && self.scope_is_current(
                    &measured.project_id,
                    &measured.selection.sequence_id,
                    measured.selection.revision,
                    measured.selection.at,
                    measured.selection.generation,
                )
            {
                ui.small(format!(
                    "BT.709 limited · {} s",
                    exact(measured.selection.at)
                ));
                egui::Grid::new("monitor-levels").show(ui, |ui| {
                    for heading in ["Code", "Min", "P10", "Mean", "P90", "Max"] {
                        ui.label(heading);
                    }
                    ui.end_row();
                    for (channel, levels) in [
                        ("Y", measured.statistics.y),
                        ("Cb", measured.statistics.cb),
                        ("Cr", measured.statistics.cr),
                    ] {
                        ui.label(channel);
                        ui.monospace(levels.min.to_string());
                        ui.monospace(levels.p10.to_string());
                        ui.monospace(levels.mean.to_string());
                        ui.monospace(levels.p90.to_string());
                        ui.monospace(levels.max.to_string());
                        ui.end_row();
                    }
                });
            }
        });
    }
}
