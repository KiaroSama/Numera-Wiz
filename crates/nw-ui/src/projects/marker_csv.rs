//! Prepare and save verified sequence marker CSV in the shared editor.
use super::*;
use nw_domain::{
    download::{InlineDocument, inline_document},
    projects::{EntityId, marker_csv as model},
};
use std::sync::Mutex;

type PendingSave = Arc<Mutex<Option<Result<String, String>>>>;

pub(super) struct Prepared {
    input: model::Input,
    pub(super) document: InlineDocument,
    count: usize,
}

#[derive(Default)]
pub(super) struct Draft {
    marker_ids: String,
    pub(super) prepared: Option<Prepared>,
    pending: Option<PendingSave>,
    notice: Option<String>,
}

impl Draft {
    pub(super) fn request(&self, group: &Group) -> Result<model::Input, String> {
        let sequence = group
            .view
            .sequence
            .as_deref()
            .ok_or("Open a sequence first")?;
        let marker_ids = self
            .marker_ids
            .split(|c: char| c == ',' || c.is_whitespace())
            .filter(|value| !value.is_empty())
            .map(EntityId::parse)
            .collect::<nw_domain::Result<_>>()
            .map_err(|error| error.message)?;
        let input = model::Input {
            sequence_id: EntityId::parse(sequence).map_err(|error| error.message)?,
            revision: Revision::parse(&group.key.revision).map_err(|error| error.message)?,
            marker_ids,
            format: model::Format::Csv,
        };
        input.validate().map_err(|error| error.message)?;
        Ok(input)
    }

    fn poll_save(&mut self) {
        if let Some(result) = self
            .pending
            .as_ref()
            .and_then(|pending| pending.lock().ok()?.take())
        {
            self.pending = None;
            self.notice = Some(match result {
                Ok(path) => format!("Saved marker CSV to {path}"),
                Err(error) => error,
            });
        }
    }
}

impl WizApp {
    pub(super) fn project_marker_csv_panel(&mut self, ui: &mut egui::Ui, group: &Group) {
        if group.view.sequence.is_none() {
            return;
        }
        self.projects.marker_csv.poll_save();
        ui.collapsing("Export sequence markers as CSV", |ui| {
            let idle = self.project_ready();
            if ui
                .add_enabled(idle, egui::Button::new("Load marker IDs"))
                .clicked()
            {
                self.query_project_markers(group, None, ui.ctx());
            }
            if let Some(page) = &self.projects.marker_page {
                ui.menu_button("Add a marker ID from this page", |ui| {
                    for marker in &page.items {
                        if ui.button(&marker.name).clicked() {
                            let selection = &mut self.projects.marker_csv.marker_ids;
                            if !selection
                                .split(|c: char| c == ',' || c.is_whitespace())
                                .any(|id| id == marker.id.as_str())
                            {
                                if !selection.is_empty() {
                                    selection.push(' ');
                                }
                                selection.push_str(marker.id.as_str());
                            }
                            ui.close();
                        }
                    }
                });
            }
            ui.label("Marker IDs (blank includes all markers)");
            ui.add(
                egui::TextEdit::multiline(&mut self.projects.marker_csv.marker_ids)
                    .char_limit(model::MAX_MARKERS * 37)
                    .desired_rows(2),
            );
            let input = self.projects.marker_csv.request(group);
            if let Err(message) = &input {
                ui.small(message);
            }
            if ui
                .add_enabled(
                    idle && input.is_ok(),
                    egui::Button::new("Prepare marker CSV"),
                )
                .clicked()
                && let Ok(input) = &input
            {
                self.submit_project_marker_csv(group, input, ui.ctx());
            }
            let state = &mut self.projects.marker_csv;
            if let Some(prepared) = &state.prepared
                && input.as_ref().ok() == Some(&prepared.input)
                && !self.projects.stale
            {
                ui.label(format!("{} markers ready to save", prepared.count));
                if ui
                    .add_enabled(
                        state.pending.is_none(),
                        egui::Button::new("Save marker CSV…"),
                    )
                    .clicked()
                {
                    let pending = Arc::new(Mutex::new(None));
                    state.pending = Some(pending.clone());
                    let repaint = ui.ctx().clone();
                    self.client.save_inline_document(
                        prepared.document.clone(),
                        Box::new(move |result| {
                            if let Ok(mut slot) = pending.lock() {
                                *slot = Some(result);
                            }
                            repaint.request_repaint();
                        }),
                    );
                }
            }
            if let Some(notice) = &state.notice {
                ui.small(notice);
            }
        });
    }

    pub(super) fn submit_project_marker_csv(
        &mut self,
        group: &Group,
        input: &model::Input,
        ctx: &egui::Context,
    ) {
        self.projects.marker_csv.prepared = None;
        self.projects.marker_csv.notice = None;
        self.query_with_project(
            model::COMMAND,
            json!(input),
            Some(ProjectRef {
                id: group.key.project.clone(),
                expected_revision: None,
            }),
            self.project_action(Phase::MarkerCsv),
            ctx,
        );
    }

    pub(super) fn accept_project_marker_csv(
        &mut self,
        request: &Request,
        result: Value,
        receipt: Option<&str>,
    ) -> Result<(), String> {
        let current = self
            .projects
            .group
            .as_ref()
            .ok_or("Open a sequence first")?;
        let requested: model::Input =
            serde_json::from_value(request.params.clone()).map_err(|error| error.to_string())?;
        let export: model::Export =
            serde_json::from_value(result.clone()).map_err(|error| error.to_string())?;
        if self.projects.stale
            || receipt.is_some()
            || request.command.id != model::COMMAND
            || request
                .project
                .as_ref()
                .is_none_or(|reference| reference.id != current.key.project)
            || export.project_id.as_str() != current.key.project
            || export.selection != requested
            || self.projects.marker_csv.request(current)? != requested
            || current
                .sequence
                .as_ref()
                .is_none_or(|sequence| sequence.settings.frame_rate != export.frame_rate)
        {
            return Err(
                "The marker CSV differs from the current revision, selection or sequence rate"
                    .into(),
            );
        }
        let document = inline_document(model::COMMAND, &result)
            .map_err(|error| error.message)?
            .ok_or("The owner returned no verified marker CSV")?;
        self.projects.marker_csv.prepared = Some(Prepared {
            input: requested,
            document,
            count: export.marker_ids.len(),
        });
        Ok(())
    }
}
