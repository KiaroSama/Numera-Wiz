//! Seek from the exact selected Source Monitor frame without changing source marks.
use super::*;
use nw_domain::projects::{EntityId, reverse_match as model};

impl WizApp {
    fn reverse_match_selection(&self, asset: &Asset) -> Result<model::Input, String> {
        let group = self
            .projects
            .group
            .as_ref()
            .ok_or("Select a sequence and picture track")?;
        if !group
            .track
            .as_ref()
            .is_some_and(|track| track.kind == TrackKind::Video)
        {
            return Err("Select a picture track".into());
        }
        let track = group
            .view
            .track
            .as_deref()
            .ok_or("Select a picture track")?;
        let stream_index = self
            .projects
            .stream
            .ok_or("Select a physical source video stream")?;
        let frame_index = self
            .displayed_source_frame(&asset.id, stream_index)
            .ok_or("Decode the selected source frame")?;
        let sequence = group.view.sequence.as_deref().ok_or("Select a sequence")?;
        let input = model::Input {
            sequence_id: EntityId::parse(sequence).map_err(|error| error.message)?,
            track_id: EntityId::parse(track).map_err(|error| error.message)?,
            revision: Revision::parse(&group.key.revision).map_err(|error| error.message)?,
            asset_id: asset.id.clone(),
            source_sha256: asset.identity.sha256.clone(),
            stream_index,
            frame_index,
        };
        input.validate().map_err(|error| error.message)?;
        Ok(input)
    }

    pub(super) fn project_reverse_match_control(&mut self, ui: &mut egui::Ui, asset: &Asset) {
        let selection = self.reverse_match_selection(asset);
        if ui
            .add_enabled(
                self.project_ready() && selection.is_ok(),
                egui::Button::new("Reverse Match Frame on selected track"),
            )
            .clicked()
            && let Ok(selection) = selection
        {
            self.submit_project_reverse_match(selection, ui.ctx());
        }
    }

    pub(super) fn submit_project_reverse_match(
        &mut self,
        selection: model::Input,
        ctx: &egui::Context,
    ) {
        let group = self.projects.group.as_ref().expect("Captured project");
        self.query_with_project(
            model::COMMAND,
            json!(selection),
            Some(ProjectRef {
                id: group.key.project.clone(),
                expected_revision: None,
            }),
            self.project_action(Phase::ReverseMatch),
            ctx,
        );
    }

    pub(super) fn accept_project_reverse_match(
        &mut self,
        result: Value,
        request: &Request,
        receipt: Option<&str>,
        ctx: &egui::Context,
    ) -> Result<(), String> {
        let found: model::Match =
            serde_json::from_value(result).map_err(|error| error.to_string())?;
        let requested: model::Input =
            serde_json::from_value(request.params.clone()).map_err(|error| error.to_string())?;
        let asset = self
            .project_monitor_asset()
            .ok_or("The source selection changed")?;
        let group = self
            .projects
            .group
            .clone()
            .ok_or("The timeline selection changed")?;
        if self.projects.stale
            || receipt.is_some()
            || request.command.id != model::COMMAND
            || request
                .project
                .as_ref()
                .is_none_or(|reference| reference.id != group.key.project)
            || found.project_id.as_str() != group.key.project
            || found.selection != requested
            || found.selection != self.reverse_match_selection(asset)?
            || found.source_pts < Rational::ZERO
        {
            return Err(
                "Reverse match differs from the displayed source, track or project revision".into(),
            );
        }
        let track = group.track.as_ref().ok_or("The picture track changed")?;
        nw_domain::projects::grid_tick(found.timeline_at, track.grid)
            .map_err(|error| error.message)?;
        let mut view = group.view.clone();
        view.clip = Some(found.clip_id.to_string());
        if !view.range.contains(found.timeline_at) {
            let width = view
                .range
                .end
                .checked_sub(view.range.start)
                .map_err(|error| error.message)?;
            let end = found
                .timeline_at
                .checked_add(width)
                .map_err(|error| error.message)?;
            view.range = TimeRange {
                start: found.timeline_at,
                end,
            };
            self.projects.forms.viewport_start = source_marks::time_field(view.range.start);
            self.projects.forms.viewport_end = source_marks::time_field(view.range.end);
        }
        self.projects.source_form = false;
        self.projects.clip_selection = None;
        self.set_project_playhead(found.timeline_at);
        self.project_reselect(view, ctx);
        Ok(())
    }
}
