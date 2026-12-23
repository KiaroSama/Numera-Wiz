//! Bind interchange exports to the displayed track and deliver verified binary bytes.
use super::*;
use nw_domain::{
    download::{InlineDocument, inline_document_for_request},
    interchange::{BinaryTrackExport, EdlInput, OtioExport, OtioSource},
};
use std::sync::Mutex;

type PendingSave = Arc<Mutex<Option<Result<String, String>>>>;

pub(super) struct TrackDocument {
    document: String,
    sources: Vec<OtioSource>,
    binary: Option<InlineDocument>,
    pending: Option<PendingSave>,
    notice: Option<String>,
}

impl TrackExchange {
    fn export_command(self) -> &'static str {
        match self {
            Self::Otio => "interchange.otio.export",
            Self::Fcp7 => "interchange.fcp7.export",
            Self::Fcpxml => "interchange.fcpxml.export",
            Self::Aaf => "interchange.aaf.export",
            Self::Omf => "interchange.omf.export",
        }
    }

    fn save_label(self) -> Option<&'static str> {
        match self {
            Self::Aaf => Some("Save AAF…"),
            Self::Omf => Some("Save OMF 2…"),
            _ => None,
        }
    }
}

impl TrackDocument {
    pub(super) fn saving(&self) -> bool {
        self.pending.is_some()
    }

    #[cfg(test)]
    pub(super) fn binary_sources_for_test(&self) -> Value {
        json!(self.sources)
    }

    fn poll_save(&mut self) {
        if let Some(result) = self
            .pending
            .as_ref()
            .and_then(|pending| pending.lock().ok()?.take())
        {
            self.pending = None;
            self.notice = Some(match result {
                Ok(path) => format!("Saved verified document to {path}"),
                Err(error) => error,
            });
        }
    }
}

impl WizApp {
    pub(super) fn submit_project_track_export(
        &mut self,
        format: TrackExchange,
        group: &Group,
        ctx: &egui::Context,
    ) {
        self.projects.track_documents.remove(&format);
        self.query_with_project(
            format.export_command(),
            json!({
                "sequence_id": group.view.sequence,
                "track_id": group.view.track,
                "revision": group.key.revision,
                "range": group.view.range,
            }),
            Some(ProjectRef {
                id: group.key.project.clone(),
                expected_revision: None,
            }),
            self.project_action(Phase::TrackExport(format)),
            ctx,
        );
    }

    pub(super) fn accept_project_track_export(
        &mut self,
        format: TrackExchange,
        request: &Request,
        result: Value,
        receipt: Option<&str>,
    ) -> Result<(), String> {
        let group = self
            .projects
            .group
            .as_ref()
            .ok_or("No displayed sequence for the track export")?;
        let selected: EdlInput =
            nw_domain::commands::parse(request.params.clone()).map_err(|error| error.message)?;

        if receipt.is_some()
            || self.projects.stale
            || request.command.id != format.export_command()
            || request
                .project
                .as_ref()
                .is_none_or(|reference| reference.id != group.key.project)
            || group.view.sequence.as_deref() != Some(selected.sequence_id.as_str())
            || group.view.track.as_deref() != Some(selected.track_id.as_str())
            || selected.revision.to_string() != group.key.revision
            || selected.range != group.view.range
        {
            return Err("Track export request differs from the displayed selection".into());
        }

        let binary = if format.is_binary() {
            let document = inline_document_for_request(request, &result)
                .map_err(|error| error.message)?
                .ok_or("Track export has no verified binary document")?;
            Some(document)
        } else {
            None
        };
        let (project, sequence, track, revision, range, document, sources) = if format.is_binary() {
            let export: BinaryTrackExport =
                serde_json::from_value(result).map_err(|error| error.to_string())?;
            (
                export.project_id,
                export.sequence_id,
                export.track_id,
                export.revision,
                export.range,
                export.document_base64,
                export.sources,
            )
        } else {
            let export: OtioExport =
                serde_json::from_value(result).map_err(|error| error.to_string())?;
            if nw_domain::projects::hash(export.document.as_bytes()) != export.document_sha256 {
                return Err("Track document does not match its SHA-256".into());
            }
            (
                export.project_id,
                export.sequence_id,
                export.track_id,
                export.revision,
                export.range,
                export.document,
                export.sources,
            )
        };
        if project.as_str() != group.key.project
            || sequence != selected.sequence_id
            || track != selected.track_id
            || revision != selected.revision
            || range != selected.range
        {
            return Err("Track document differs from the captured export request".into());
        }
        self.projects.track_documents.insert(
            format,
            TrackDocument {
                document,
                sources,
                binary,
                pending: None,
                notice: None,
            },
        );
        Ok(())
    }

    pub(super) fn project_track_document_controls(
        &mut self,
        format: TrackExchange,
        copy: &str,
        save_enabled: bool,
        ui: &mut egui::Ui,
    ) {
        let Some(document) = self.projects.track_documents.get(&format) else {
            return;
        };
        let mut save = false;
        ui.horizontal_wrapped(|ui| {
            if let Some(label) = format.save_label()
                && document.binary.is_some()
            {
                save = ui
                    .add_enabled(save_enabled, egui::Button::new(label))
                    .clicked();
            }
            if ui.button(copy).clicked() {
                ui.ctx().copy_text(document.document.clone());
            }
            if ui.button("Copy media bindings").clicked() {
                match serde_json::to_string_pretty(&document.sources) {
                    Ok(text) => ui.ctx().copy_text(text),
                    Err(error) => self.error = Some(error.to_string()),
                }
            }
        });
        if let Some(notice) = &document.notice {
            ui.small(notice);
        }
        if save {
            self.save_project_track_document(format, ui.ctx());
        }
    }

    pub(in crate::projects) fn save_project_track_document(
        &mut self,
        format: TrackExchange,
        ctx: &egui::Context,
    ) {
        if !self.project_ready()
            || self
                .projects
                .track_documents
                .values()
                .any(TrackDocument::saving)
        {
            return;
        }
        let Some(document) = self.projects.track_documents.get_mut(&format) else {
            return;
        };
        let Some(binary) = document.binary.clone() else {
            return;
        };
        let pending = Arc::new(Mutex::new(None));
        document.pending = Some(pending.clone());
        document.notice = None;
        let repaint = ctx.clone();
        self.client.save_inline_document(
            binary,
            Box::new(move |result| {
                if let Ok(mut slot) = pending.lock() {
                    *slot = Some(result);
                }
                repaint.request_repaint();
            }),
        );
    }

    pub(super) fn poll_project_track_document_saves(&mut self) {
        for document in self.projects.track_documents.values_mut() {
            document.poll_save();
        }
    }
}
