//! Save a single verified sequence-resolution image through the shared client.
use super::*;
use nw_domain::{
    download::{InlineDocument, inline_document},
    preview::{DisplayProfile, FRAME_EXPORT_COMMAND, InlineObservation, ObserveTarget},
};
use std::sync::Mutex;

type SaveOutcome = Result<String, String>;

#[derive(Default)]
pub(super) struct FrameExport {
    document: Option<(Rational, InlineDocument)>,
    pending: Option<Arc<Mutex<Option<SaveOutcome>>>>,
    notice: Option<String>,
}

impl WizApp {
    pub(super) fn project_frame_export_panel(
        &mut self,
        ui: &mut egui::Ui,
        group: &Group,
        idle: bool,
    ) {
        let state = &mut self.projects.frame_export;
        if let Some(result) = state
            .pending
            .as_ref()
            .and_then(|pending| pending.lock().ok()?.take())
        {
            state.pending = None;
            state.notice = Some(match result {
                Ok(path) => format!("Saved sequence frame to {path}"),
                Err(error) => error,
            });
        }
        let current_time = self.projects.forms.preview_at.value().ok();
        ui.horizontal_wrapped(|ui| {
            if ui.add_enabled(idle && current_time.is_some(), egui::Button::new("Prepare frame export")).clicked()
                && let Some(at) = current_time
            {
                self.projects.frame_export.document = None;
                self.projects.frame_export.notice = None;
                self.query_with_project(
                    FRAME_EXPORT_COMMAND,
                    json!({"sequence_id":group.view.sequence,"revision":group.key.revision,"at":at}),
                    Some(ProjectRef { id:group.key.project.clone(), expected_revision:None }),
                    self.project_action(Phase::FrameExport),
                    ui.ctx(),
                );
            }
            let state = &mut self.projects.frame_export;
            if let Some((at, document)) = &state.document
                && current_time == Some(*at) && !self.projects.stale
                && ui.add_enabled(state.pending.is_none(), egui::Button::new("Save frame PNG…")).clicked()
            {
                let pending = Arc::new(Mutex::new(None));
                state.pending = Some(pending.clone());
                let repaint = ui.ctx().clone();
                self.client.save_inline_document(document.clone(), Box::new(move |result| {
                    if let Ok(mut slot) = pending.lock() {
                        *slot = Some(result);
                    }
                    repaint.request_repaint();
                }));
            }
        });
        if let Some(notice) = &self.projects.frame_export.notice {
            ui.small(notice);
        }
    }

    pub(super) fn accept_project_frame_export(
        &mut self,
        request: &Request,
        result: Value,
    ) -> Result<(), String> {
        let view = self
            .projects
            .group
            .as_ref()
            .ok_or("Open a captured sequence first")?;
        let sequence = view
            .sequence
            .as_ref()
            .ok_or("Open a captured sequence first")?;
        let frame: InlineObservation =
            serde_json::from_value(result.clone()).map_err(|error| error.to_string())?;
        let ObserveTarget::TimelineFrame {
            project_id,
            sequence_id,
            revision,
            at,
        } = frame.metadata.target
        else {
            return Err("The owner returned a different export target".into());
        };
        if project_id.as_str() != view.key.project
            || view.view.sequence.as_deref() != Some(sequence_id.as_str())
            || revision.to_string() != view.key.revision
            || request.params["at"] != json!(at)
            || self.projects.forms.preview_at.value().ok() != Some(at)
            || self.projects.stale
            || frame.metadata.display_profile != DisplayProfile::TimelineExportRgba8
            || frame.metadata.width != sequence.settings.width as usize
            || frame.metadata.height != sequence.settings.height as usize
        {
            return Err(
                "The exported frame differs from the current revision, time or sequence resolution"
                    .into(),
            );
        }
        let document = inline_document(FRAME_EXPORT_COMMAND, &result)
            .map_err(|error| error.message)?
            .ok_or("The owner returned no verified PNG")?;
        self.projects.frame_export.document = Some((at, document));
        Ok(())
    }
}
