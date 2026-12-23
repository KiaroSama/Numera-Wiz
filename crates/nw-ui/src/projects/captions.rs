//! Captured sequence captions share the CLI's verified SubRip and WebVTT sidecars.
use super::*;
use nw_domain::{
    commands,
    download::{InlineDocument, inline_document},
    projects::{EntityId, captions as model},
};
use std::sync::Mutex;

mod cue_editor;

type FileResult = Arc<Mutex<Option<Result<String, String>>>>;

enum FileAction {
    Open(FileResult),
    Save(FileResult),
}

pub(super) struct Draft {
    captured: model::Sidecar,
    language: String,
    document: String,
    track: model::CaptionTrack,
    cue_editor: cue_editor::Editor,
    sidecar: Option<InlineDocument>,
    webvtt: Option<InlineDocument>,
    pending: Option<FileAction>,
    notice: Option<String>,
}

impl Draft {
    fn matches(&self, group: &Group) -> bool {
        group.key.project == self.captured.project_id.as_str()
            && group.view.sequence.as_deref() == Some(self.captured.sequence_id.as_str())
            && group.key.revision == self.captured.revision.to_string()
    }

    fn finish_file_action(&mut self) {
        let (opening, result) = match &self.pending {
            Some(FileAction::Open(slot)) => {
                (true, slot.lock().ok().and_then(|mut value| value.take()))
            }
            Some(FileAction::Save(slot)) => {
                (false, slot.lock().ok().and_then(|mut value| value.take()))
            }
            None => return,
        };
        if let Some(result) = result {
            self.pending = None;
            self.notice = Some(match result {
                Ok(document) if opening => {
                    self.document = document;
                    "File loaded into the caption draft.".into()
                }
                Ok(path) => format!("Saved verified sidecar to {path}"),
                Err(error) => error,
            });
        }
    }
}

impl WizApp {
    pub(super) fn load_project_captions(&mut self, ctx: &egui::Context) -> Result<(), String> {
        self.load_project_caption_document(model::EXPORT, ctx)
    }

    pub(super) fn load_project_caption_vtt(&mut self, ctx: &egui::Context) -> Result<(), String> {
        self.load_project_caption_document(model::EXPORT_VTT, ctx)
    }

    fn load_project_caption_document(
        &mut self,
        command: &str,
        ctx: &egui::Context,
    ) -> Result<(), String> {
        if !self.project_ready() {
            return Ok(());
        }
        let group = self.projects.group.as_ref().ok_or("No displayed project")?;
        let selection = model::ExportInput {
            sequence_id: EntityId::parse(
                group.view.sequence.as_deref().ok_or("Select a sequence")?,
            )
            .map_err(|error| error.message)?,
            revision: Revision::parse(&group.key.revision).map_err(|error| error.message)?,
        };
        self.query_with_project(
            command,
            serde_json::to_value(selection).map_err(|error| error.to_string())?,
            Some(ProjectRef {
                id: group.key.project.clone(),
                expected_revision: None,
            }),
            self.project_action(Phase::Captions),
            ctx,
        );
        Ok(())
    }

    pub(super) fn accept_project_captions(
        &mut self,
        result: Value,
        request: &Request,
        receipt: Option<&str>,
    ) -> Result<(), String> {
        let captured: model::Sidecar =
            commands::parse(result.clone()).map_err(|error| error.message)?;
        let input: model::ExportInput =
            commands::parse(request.params.clone()).map_err(|error| error.message)?;
        let group = self.projects.group.as_ref().ok_or("No displayed project")?;
        if !matches!(
            request.command.id.as_str(),
            model::EXPORT | model::EXPORT_VTT
        ) || receipt.is_some()
            || request
                .project
                .as_ref()
                .is_none_or(|project| project.id != captured.project_id.as_str())
            || input.sequence_id != captured.sequence_id
            || input.revision != captured.revision
            || group.key.project != captured.project_id.as_str()
            || group.key.revision != captured.revision.to_string()
            || group.view.sequence.as_deref() != Some(captured.sequence_id.as_str())
        {
            return Err("Caption sidecar differs from the captured sequence and revision".into());
        }
        let sidecar =
            inline_document(&request.command.id, &result).map_err(|error| error.message)?;
        if request.command.id == model::EXPORT_VTT {
            let draft = self
                .projects
                .captions
                .as_mut()
                .filter(|draft| draft.matches(group))
                .ok_or("Load the committed captions before preparing WebVTT")?;
            if captured.language != draft.captured.language
                || captured.document
                    != draft
                        .track
                        .webvtt_document()
                        .map_err(|error| error.message)?
            {
                return Err("WebVTT differs from the committed cues".into());
            }
            draft.webvtt = sidecar;
            return Ok(());
        }
        let track = model::parse_srt(&captured.language, &captured.document)
            .map_err(|error| error.message)?;
        self.projects.captions = Some(Draft {
            language: captured.language.clone(),
            document: captured.document.clone(),
            captured,
            cue_editor: cue_editor::Editor::new(&track),
            track,
            sidecar,
            webvtt: None,
            pending: None,
            notice: None,
        });
        Ok(())
    }

    pub(super) fn project_captions_controls(&mut self, ui: &mut egui::Ui, group: &Group) {
        let Some(sequence) = group.sequence.as_ref() else {
            return;
        };
        let ready = self.project_ready();
        let writable = ready && !sequence.locked && group.summary["read_only"] == false;
        let mut load = false;
        let mut prepare_vtt = false;
        let mut update = None;
        let mut cue_edit = None;
        let mut open_file = false;
        let mut save_file = None;
        if let Some(draft) = &mut self.projects.captions {
            draft.finish_file_action();
        }
        ui.collapsing("SubRip captions", |ui| {
            let Some(draft) = self
                .projects
                .captions
                .as_mut()
                .filter(|draft| draft.matches(group))
            else {
                load = ui
                    .add_enabled(ready, egui::Button::new("Load sequence captions"))
                    .clicked();
                return;
            };
            let busy = draft.pending.is_some();
            let editable = writable && !busy;
            ui.horizontal(|ui| {
                ui.label("Language");
                ui.add_enabled(
                    editable,
                    egui::TextEdit::singleline(&mut draft.language)
                        .char_limit(35)
                        .desired_width(100.0),
                );
            });
            ui.add_enabled(
                editable,
                egui::TextEdit::multiline(&mut draft.document)
                    .hint_text("SubRip cue numbers, millisecond ranges and text")
                    .desired_rows(8)
                    .char_limit(model::MAX_BYTES),
            );
            ui.horizontal_wrapped(|ui| {
                open_file = ui
                    .add_enabled(editable, egui::Button::new("Open SubRip file"))
                    .clicked();
                let changed = draft.document != draft.captured.document
                    || draft.language != draft.captured.language;
                if ui
                    .add_enabled(
                        editable && changed,
                        egui::Button::new("Apply caption edits"),
                    )
                    .clicked()
                {
                    update = Some(model::UpdateInput {
                        sequence_id: draft.captured.sequence_id.clone(),
                        language: draft.language.clone(),
                        document: draft.document.clone(),
                    });
                }
                if ui
                    .add_enabled(editable && changed, egui::Button::new("Reset draft"))
                    .clicked()
                {
                    draft.language.clone_from(&draft.captured.language);
                    draft.document.clone_from(&draft.captured.document);
                }
                if ui
                    .add_enabled(
                        ready && !busy && draft.sidecar.is_some(),
                        egui::Button::new("Save committed sidecar"),
                    )
                    .clicked()
                {
                    save_file = draft.sidecar.clone();
                }
                if let Some(webvtt) = &draft.webvtt {
                    if ui
                        .add_enabled(ready && !busy, egui::Button::new("Save WebVTT"))
                        .clicked()
                    {
                        save_file = Some(webvtt.clone());
                    }
                } else {
                    prepare_vtt = ui
                        .add_enabled(
                            ready && !busy && !draft.track.cues.is_empty(),
                            egui::Button::new("Prepare WebVTT"),
                        )
                        .clicked();
                }
            });
            if let Some(notice) = &draft.notice {
                ui.small(notice);
            }
            let clean = draft.document == draft.captured.document
                && draft.language == draft.captured.language;
            ui.collapsing("Edit committed cues", |ui| {
                if !clean {
                    ui.label("Apply or reset the draft to edit committed cues.");
                }
                ui.add_enabled_ui(editable && clean, |ui| {
                    cue_edit =
                        draft
                            .cue_editor
                            .controls(ui, &draft.track, &draft.captured.sequence_id);
                });
            });
        });
        if load && let Err(error) = self.load_project_captions(ui.ctx()) {
            self.error = Some(error);
        }
        if prepare_vtt && let Err(error) = self.load_project_caption_vtt(ui.ctx()) {
            self.error = Some(error);
        }
        if let Some(input) = update {
            match model::parse_srt(&input.language, &input.document).and_then(|_| {
                serde_json::to_value(input)
                    .map_err(|error| nw_domain::projects::invalid(error.to_string()))
            }) {
                Ok(params) => self.mutate_project(model::UPDATE, params, ui.ctx()),
                Err(error) => self.error = Some(error.message),
            }
        }
        if let Some(edit) = cue_edit {
            let (command, params) = edit.request();
            match params {
                Ok(params) => self.mutate_project(command, params, ui.ctx()),
                Err(error) => self.error = Some(error.to_string()),
            }
        }
        if open_file || save_file.is_some() {
            let slot = Arc::new(Mutex::new(None));
            let retained = slot.clone();
            let repaint = ui.ctx().clone();
            let reply = Box::new(move |result| {
                if let Ok(mut value) = slot.lock() {
                    *value = Some(result);
                }
                repaint.request_repaint();
            });
            let draft = self
                .projects
                .captions
                .as_mut()
                .expect("Captured caption draft");
            draft.notice = None;
            draft.pending = Some(if open_file {
                FileAction::Open(retained)
            } else {
                FileAction::Save(retained)
            });
            if open_file {
                self.client.choose_caption_file(reply);
            } else if let Some(document) = save_file {
                self.client.save_inline_document(document, reply);
            }
        }
    }
}
