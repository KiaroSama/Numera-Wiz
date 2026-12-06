//! File intake in the shared editor preserves the captured project selection.
use super::*;
use nw_domain::{
    ingest::RegisterInput,
    projects::{EntityId, SourceSpan, import_place as model},
};

#[derive(Default)]
pub(super) struct Draft {
    media: Option<RegisterInput>,
    stream_index: u32,
}

impl WizApp {
    pub(crate) fn project_import_intake_current(&self, generation: u64) -> bool {
        self.projects.active && self.projects.generation == generation
    }

    pub(crate) fn receive_project_import_intake(
        &mut self,
        result: Value,
        receipt: Option<&str>,
    ) -> Result<(), String> {
        if !self.projects.source_form {
            self.status = "File selection closed.".into();
            return Ok(());
        }
        if receipt.is_some() {
            return Err("File intake returned an unexpected mutation receipt".into());
        }
        let media =
            serde_json::from_value::<RegisterInput>(result).map_err(|error| error.to_string())?;
        let valid = match (&media.path, &media.upload_id) {
            (Some(path), None) => !path.is_empty(),
            (None, Some(upload)) => nw_domain::projects::validate_id(upload).is_ok(),
            _ => false,
        };
        if !valid || media.probe_timeout.is_some() {
            return Err("Intake must return one native path or verified upload".into());
        }
        self.projects.import_place.media = Some(media);
        self.status = "File selected. Choose its stream and placement times.".into();
        Ok(())
    }

    pub(super) fn choose_project_import_media(&mut self, ctx: &egui::Context) {
        if self.project_ready() && self.projects.source_form {
            self.stop_project_playback();
            self.choose_media_for(Action::ProjectImportIntake(self.projects.generation), ctx);
        }
    }

    pub(super) fn project_import_place_controls(&mut self, ui: &mut egui::Ui) {
        egui::CollapsingHeader::new("Import and place a file")
            .id_salt("project-import-and-place")
            .show(ui, |ui| {
                ui.label("Use the source start, source end and placement time above. Source times begin at the file's start.");
                let ready = self.project_ready() && self.projects.group.as_ref().is_some_and(
                    |group| group.view.sequence.is_some() && group.track.is_some()
                );
                if ui.add_enabled(ready, egui::Button::new("Select file to import")).clicked() {
                    self.choose_project_import_media(ui.ctx());
                }
                let draft = &mut self.projects.import_place;
                if let Some(media) = &draft.media {
                    let name=media.path.as_ref().and_then(|path| path.rsplit(['/', '\\']).next()).unwrap_or("Verified upload");
                    ui.label(name);
                    ui.horizontal(|ui| {
                        ui.label("Physical stream index");
                        ui.add_enabled(ready, egui::DragValue::new(&mut draft.stream_index));
                    });
                }
                if ui.add_enabled(ready && draft.media.is_some(),egui::Button::new("Import and place on selected track")).clicked() {
                    match self.project_import_place_params() {
                        Ok(params) => self.mutate_project(model::COMMAND,params,ui.ctx()),
                        Err(error) => self.error=Some(error),
                    }
                }
            });
    }

    pub(super) fn project_import_place_params(&self) -> Result<Value, String> {
        let group = self
            .projects
            .group
            .as_ref()
            .ok_or("Project view is missing")?;
        let entity = |id: Option<&str>| {
            EntityId::parse(id.ok_or("Select a sequence and track")?).map_err(|error| error.message)
        };
        let draft = &self.projects.import_place;
        let forms = &self.projects.forms;
        let input = model::Input {
            media: draft.media.clone().ok_or("Select a file to import")?,
            sequence_id: entity(group.view.sequence.as_deref())?,
            track_id: entity(group.view.track.as_deref())?,
            stream_index: draft.stream_index,
            source_range: SourceSpan {
                start: forms.source_start.value()?,
                end: forms.source_end.value()?,
            },
            sequence_start: forms.sequence_start.value()?,
        };
        input.validate().map_err(|error| error.message)?;
        serde_json::to_value(input).map_err(|error| error.to_string())
    }
}
