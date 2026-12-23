//! Open the current capture's verified registered source at its observed frame ordinal.
use super::*;
use nw_domain::{
    mux::StreamKind,
    projects::{
        EntityId,
        frame_match::{COMMAND, Input, Match},
    },
};

pub(super) struct Pending {
    found: Match,
    asset: Option<Asset>,
}

impl WizApp {
    fn current_match_selection(&self) -> Result<Input, String> {
        let group = self
            .projects
            .group
            .as_ref()
            .ok_or("Select a timeline clip")?;
        if self.projects.stale
            || group.clip.is_none()
            || !group.source.as_ref().is_some_and(|source| {
                source["source_kind"] == "registered" && source["media_kind"] == "video"
            })
        {
            return Err("Select a registered picture clip in the current timeline capture".into());
        }
        let entity = |value: Option<&str>| {
            EntityId::parse(value.ok_or("Select a sequence and clip")?)
                .map_err(|error| error.message)
        };
        Ok(Input {
            sequence_id: entity(group.view.sequence.as_deref())?,
            clip_id: entity(group.view.clip.as_deref())?,
            revision: Revision::parse(&group.key.revision).map_err(|error| error.message)?,
            at: self.projects.forms.preview_at.value()?,
        })
    }

    pub(super) fn match_frame_control(&mut self, ui: &mut egui::Ui) {
        if ui
            .add_enabled(
                self.project_ready() && self.current_match_selection().is_ok(),
                egui::Button::new("Match selected clip frame"),
            )
            .clicked()
        {
            self.request_match_frame(ui.ctx());
        }
    }

    pub(super) fn request_match_frame(&mut self, ctx: &egui::Context) {
        if !self.project_ready() {
            return;
        }
        let input = match self.current_match_selection() {
            Ok(input) => input,
            Err(error) => {
                self.error = Some(error);
                return;
            }
        };
        let project = self
            .projects
            .group
            .as_ref()
            .expect("Ready group")
            .key
            .project
            .clone();
        self.projects.matched_source = None;
        self.query_with_project(
            COMMAND,
            json!(input),
            Some(ProjectRef {
                id: project,
                expected_revision: None,
            }),
            self.project_action(Phase::MatchFrame),
            ctx,
        );
    }

    pub(super) fn accept_match_frame_phase(
        &mut self,
        phase: Phase,
        request: &Request,
        result: Value,
        receipt: Option<&str>,
        ctx: &egui::Context,
    ) -> Result<(), String> {
        if receipt.is_some() {
            return Err("Match Frame accepts read results only".into());
        }
        match phase {
            Phase::MatchFrame => self.accept_match_frame(request, result, ctx),
            Phase::MatchFrameAsset => self.open_match_frame_source(request, result, ctx),
            Phase::MatchFramePreview => self.accept_match_preview(request, result, ctx),
            _ => Err("Invalid Match Frame response phase".into()),
        }
    }

    fn accept_match_frame(
        &mut self,
        request: &Request,
        result: Value,
        ctx: &egui::Context,
    ) -> Result<(), String> {
        let found: Match = serde_json::from_value(result).map_err(|error| error.to_string())?;
        self.check_match_capture(&found)?;
        if request.command.id != COMMAND
            || request.params != json!(found.selection)
            || request.project.as_ref().is_none_or(|project| {
                project.id != found.project_id.as_str() || project.expected_revision.is_some()
            })
        {
            return Err("Match Frame response differs from its read request".into());
        }
        let id = found.asset_id.clone();
        self.projects.matched_source = Some(Pending { found, asset: None });
        self.query(
            "assets.inspect",
            json!({"id":id}),
            self.project_action(Phase::MatchFrameAsset),
            ctx,
        );
        Ok(())
    }

    fn open_match_frame_source(
        &mut self,
        request: &Request,
        result: Value,
        ctx: &egui::Context,
    ) -> Result<(), String> {
        let Pending { found, .. } = self
            .projects
            .matched_source
            .take()
            .ok_or("Match Frame capture changed")?;
        self.check_match_capture(&found)?;
        let asset: Asset = serde_json::from_value(result).map_err(|error| error.to_string())?;
        if request.command.id != "assets.inspect"
            || request.params["id"] != asset.id
            || asset.id != found.asset_id
            || asset.identity.sha256 != found.source_sha256
            || !asset.probe.streams.iter().any(|stream| {
                stream.index == found.stream_index
                    && stream.kind == StreamKind::Video
                    && !stream.attached_picture()
            })
            || self.source_preview.save.active()
        {
            return Err(
                "The selected source or physical stream changed before opening Match Frame".into(),
            );
        }
        let input = nw_domain::preview::FrameInput {
            asset_id: asset.id.clone(),
            stream_index: found.stream_index,
            frame: found.frame.frame_index,
            compute: None,
        };
        self.projects.matched_source = Some(Pending {
            found,
            asset: Some(asset),
        });
        self.query(
            "media.preview_frame",
            json!(input),
            self.project_action(Phase::MatchFramePreview),
            ctx,
        );
        Ok(())
    }

    fn accept_match_preview(
        &mut self,
        request: &Request,
        result: Value,
        ctx: &egui::Context,
    ) -> Result<(), String> {
        let Pending { found, asset } = self
            .projects
            .matched_source
            .take()
            .ok_or("Match Frame capture changed")?;
        self.check_match_capture(&found)?;
        let asset = asset.ok_or("Match Frame source selection was not verified")?;
        self.accept_matched_source_preview(
            request,
            result,
            &asset,
            found.stream_index,
            found.frame.frame_index,
            ctx,
        )?;
        self.stop_project_playback();
        self.projects.source_form = true;
        self.projects.forms.registered = true;
        self.projects.stream = Some(found.stream_index);
        self.projects.asset = Some(Arc::new(asset));
        Ok(())
    }

    fn check_match_capture(&self, found: &Match) -> Result<(), String> {
        let group = self
            .projects
            .group
            .as_ref()
            .ok_or("Match Frame capture changed")?;
        let clip = group.clip.as_ref().ok_or("Match Frame clip changed")?;
        let source = group.source.as_ref().ok_or("Match Frame source changed")?;
        if source["id"] != clip.source_id.as_str()
            || source["asset_id"] != found.asset_id
            || source["content_sha256"] != found.source_sha256
            || source["stream_index"] != found.stream_index
            || found.project_id.as_str() != group.key.project
            || found.selection != self.current_match_selection()?
            || found
                .selection
                .source_point(clip)
                .map_err(|error| error.message)?
                != found.frame.source_pts
            || !nw_domain::preview::nvdec::valid_sha256(&found.source_sha256)
        {
            return Err("Match Frame does not match the captured clip or playhead".into());
        }
        nw_domain::projects::validate_id(&found.asset_id).map_err(|error| error.message)?;
        found.frame.validate().map_err(|error| error.message)
    }
}
