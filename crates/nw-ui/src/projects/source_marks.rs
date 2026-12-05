//! Source in and out marks derive from verified presentation timing, including VFR.
use super::*;
use nw_domain::{
    media::asset_relative_source_time, preview, projects::SourcePatchCollision,
    shortcuts::Action as EditKey,
};

impl WizApp {
    pub(super) fn project_source_mark_controls(&mut self, ui: &mut egui::Ui, asset: &Asset) {
        let ready = self
            .projects
            .stream
            .and_then(|stream| self.displayed_source_frame(&asset.id, stream))
            .is_some()
            && self.project_ready();
        ui.horizontal_wrapped(|ui| {
            for (mark, label) in [(SourceMark::In, "Mark In"), (SourceMark::Out, "Mark Out")] {
                if ui.add_enabled(ready, egui::Button::new(label)).clicked() {
                    self.request_source_mark(mark, asset, ui.ctx());
                }
            }
        });
        if !ready {
            ui.small("Decode a frame from the selected video stream to set its in or out mark.");
        }
        self.project_reverse_match_control(ui, asset);
    }

    pub(super) fn project_source_keys(&mut self, asset: &Asset, ctx: &egui::Context) {
        if !self.project_ready() || !self.projects.shortcuts.allows_keys(ctx) {
            return;
        }
        for (key, mark) in [
            (EditKey::MarkIn, SourceMark::In),
            (EditKey::MarkOut, SourceMark::Out),
        ] {
            if self.projects.shortcuts.pressed(ctx, key) {
                self.request_source_mark(mark, asset, ctx);
                return;
            }
        }
        for (key, collision) in [
            (EditKey::InsertSource, SourcePatchCollision::Insert),
            (EditKey::OverwriteSource, SourcePatchCollision::Overwrite),
        ] {
            if self.projects.shortcuts.pressed(ctx, key) {
                self.place_source_patch_from_shortcut(asset, collision, ctx);
                return;
            }
        }
    }

    fn request_source_mark(&mut self, mark: SourceMark, asset: &Asset, ctx: &egui::Context) {
        let Some(stream) = self.projects.stream else {
            return;
        };
        let Some(frame) = self.displayed_source_frame(&asset.id, stream) else {
            self.status = "Decode the selected source frame before marking it.".into();
            return;
        };
        let input = preview::ObserveInput::source(asset.id.clone(), stream, frame);
        match serde_json::to_value(input) {
            Ok(params) => self.query(
                preview::OBSERVE_COMMAND,
                params,
                self.project_action(Phase::SourceMark(mark)),
                ctx,
            ),
            Err(error) => self.error = Some(error.to_string()),
        }
    }

    pub(super) fn accept_project_source_mark(
        &mut self,
        mark: SourceMark,
        result: Value,
        request: &Request,
    ) -> Result<(), String> {
        if !self.projects.source_form
            || !self.projects.forms.registered
            || request.command.id != preview::OBSERVE_COMMAND
        {
            return Err("Reopen the source monitor before marking a frame.".into());
        }
        nw_domain::download::inline_document(preview::OBSERVE_COMMAND, &result)
            .map_err(|error| error.message)?
            .ok_or("The frame did not return verified preview bytes")?;
        let reply: preview::InlineObservation =
            serde_json::from_value(result).map_err(|error| error.to_string())?;
        let Some(asset) = self.projects.asset.as_deref() else {
            return Err("Select a source".into());
        };
        let preview::ObserveTarget::RegisteredSource {
            asset_id,
            stream_index,
            frame_index,
        } = reply.metadata.target
        else {
            return Err("Invalid observation target for source marks".into());
        };
        if asset_id != asset.id
            || request.params["target"]
                != json!({"kind":"registered_source","asset_id":asset_id,"stream_index":stream_index,"frame_index":frame_index})
            || self.projects.stream != Some(stream_index)
            || self.displayed_source_frame(&asset.id, stream_index) != Some(frame_index)
            || reply.metadata.actual_frame_index != Some(frame_index)
            || reply.metadata.source_sha256.as_deref() != Some(asset.identity.sha256.as_str())
        {
            return Err("The observed frame no longer matches the selected source.".into());
        }
        let timing = reply
            .metadata
            .timing
            .ok_or("Original frame timing is unavailable")?;
        let mut position = timing
            .pts
            .ok_or("The source frame has no observed timestamp")?;
        if mark == SourceMark::Out {
            let duration = timing
                .duration
                .filter(|duration| *duration > Rational::ZERO)
                .ok_or("The exclusive end of this source frame could not be verified")?;
            position = position
                .checked_add(duration)
                .map_err(|error| error.message)?;
        }
        let position = asset_relative_source_time(asset, stream_index, position)
            .map_err(|error| error.message)?;
        let forms = &mut self.projects.forms;
        let (field, other) = match mark {
            SourceMark::In => (&mut forms.source_start, &mut forms.source_end),
            SourceMark::Out => (&mut forms.source_end, &mut forms.source_start),
        };
        if !forms.asset_relative {
            let other_relative = other.value().ok().and_then(|original| {
                asset_relative_source_time(asset, stream_index, original).ok()
            });
            *other = other_relative.map_or_else(|| forms::ExactForm::new("", "1"), time_field);
            forms.asset_relative = true;
        }
        *field = time_field(position);
        self.status = format!(
            "Source {} set at {} seconds.",
            if mark == SourceMark::In { "In" } else { "Out" },
            exact(position)
        );
        Ok(())
    }
}

pub(super) fn time_field(value: Rational) -> forms::ExactForm {
    forms::ExactForm::new(
        &value.numerator().to_string(),
        &value.denominator().to_string(),
    )
}
