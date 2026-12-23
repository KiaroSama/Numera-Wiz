//! Project note editing shares the captured revision and mutation receipt workflow.
use super::*;
use nw_domain::{commands, projects::notes as model};

pub(super) struct Draft {
    captured: model::Note,
    edited: String,
}

impl Draft {
    fn matches(&self, group: &Group) -> bool {
        self.captured.project_id.as_str() == group.key.project
            && Revision::parse(&group.key.revision).ok() == Some(self.captured.revision)
    }
}

impl WizApp {
    pub(super) fn project_notes(&mut self, ui: &mut egui::Ui, group: &Group) {
        let ready = self.project_ready();
        let mut save = None;
        let mut load = false;
        ui.collapsing("Project notes", |ui| {
            let draft = self
                .projects
                .note
                .as_mut()
                .filter(|draft| draft.matches(group));
            if let Some(draft) = draft {
                let changed = draft.edited != draft.captured.body;
                ui.add_enabled(
                    ready,
                    egui::TextEdit::multiline(&mut draft.edited)
                        .desired_rows(6)
                        .char_limit(model::MAX_BYTES),
                );
                let valid = model::validate(&draft.edited);
                if let Err(error) = &valid {
                    ui.small(&error.message);
                }
                ui.horizontal_wrapped(|ui| {
                    if ui
                        .add_enabled(
                            ready && changed && valid.is_ok(),
                            egui::Button::new("Save note"),
                        )
                        .clicked()
                    {
                        save = Some(draft.edited.clone());
                    }
                    if ui
                        .add_enabled(ready && changed, egui::Button::new("Reset draft"))
                        .clicked()
                    {
                        draft.edited.clone_from(&draft.captured.body);
                    }
                });
            } else {
                load = ui
                    .add_enabled(ready, egui::Button::new("Load project note"))
                    .clicked();
            }
        });
        if load {
            self.query_with_project(
                model::GET,
                json!({"revision":group.key.revision}),
                Some(ProjectRef {
                    id: group.key.project.clone(),
                    expected_revision: None,
                }),
                Action::ProjectNote,
                ui.ctx(),
            );
        }
        if let Some(body) = save {
            self.mutate_project(model::UPDATE, json!({"body":body}), ui.ctx());
        }
    }

    pub(crate) fn receive_project_note(
        &mut self,
        result: Value,
        request: &Request,
    ) -> Result<(), String> {
        let note: model::Note = commands::parse(result).map_err(|error| error.to_string())?;
        let input: model::GetInput =
            commands::parse(request.params.clone()).map_err(|error| error.to_string())?;
        if note.revision != input.revision
            || request
                .project
                .as_ref()
                .is_none_or(|project| project.id != note.project_id.as_str())
        {
            return Err("Project note differs from the captured revision".into());
        }
        model::validate(&note.body).map_err(|error| error.to_string())?;
        self.projects.note = Some(Draft {
            edited: note.body.clone(),
            captured: note,
        });
        Ok(())
    }
}
