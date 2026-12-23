//! Shared project asset logging inspector driven by the captured source identity and revision.
use super::*;
use nw_domain::{commands, projects::asset_log as model};

pub(super) struct Draft {
    captured: model::Observation,
    edited: model::Fields,
}

impl WizApp {
    pub(super) fn project_asset_log(&mut self, ui: &mut egui::Ui, group: &Group) {
        let Some(asset) = group
            .source
            .as_ref()
            .and_then(|source| source["asset_id"].as_str())
        else {
            return;
        };
        let ready = self.project_ready();
        let mut load = false;
        let mut save = None;
        ui.collapsing("Asset logging fields", |ui| {
            let draft = self.projects.asset_log.as_mut().filter(|draft| {
                draft.captured.project_id.as_str() == group.key.project
                    && Revision::parse(&group.key.revision).ok() == Some(draft.captured.revision)
                    && draft.captured.asset_id.as_str() == asset
            });
            if let Some(draft) = draft {
                let edit = &mut draft.edited;
                ui.add_enabled_ui(ready, |ui| {
                    for (label, value) in [
                        ("Description", &mut edit.description),
                        ("Tape", &mut edit.tape),
                        ("Scene", &mut edit.scene),
                        ("Take", &mut edit.take),
                        ("Comment", &mut edit.comment),
                    ] {
                        ui.horizontal_wrapped(|ui| {
                            ui.label(label);
                            ui.add(
                                egui::TextEdit::singleline(value)
                                    .char_limit(model::MAX_FIELD_BYTES),
                            );
                        });
                    }
                });
                let changed = *edit != draft.captured.fields;
                let valid = edit.validate();
                if let Err(error) = &valid {
                    ui.small(&error.message);
                }
                ui.horizontal_wrapped(|ui| {
                    if ui
                        .add_enabled(
                            ready && changed && valid.is_ok(),
                            egui::Button::new("Save logging fields"),
                        )
                        .clicked()
                    {
                        save = Some(edit.clone());
                    }
                    if ui
                        .add_enabled(ready && changed, egui::Button::new("Reset logging draft"))
                        .clicked()
                    {
                        edit.clone_from(&draft.captured.fields);
                    }
                });
            } else {
                load = ui
                    .add_enabled(ready, egui::Button::new("Load logging fields"))
                    .clicked();
            }
        });
        if load {
            self.query_with_project(
                model::INSPECT,
                json!({"asset_id":asset,"revision":group.key.revision}),
                Some(ProjectRef {
                    id: group.key.project.clone(),
                    expected_revision: None,
                }),
                Action::ProjectAssetLog,
                ui.ctx(),
            );
        }
        if let Some(fields) = save {
            self.mutate_project(
                model::UPDATE,
                json!({"asset_id":asset,"fields":fields}),
                ui.ctx(),
            );
        }
    }

    pub(crate) fn receive_project_asset_log(
        &mut self,
        result: Value,
        request: &Request,
    ) -> Result<(), String> {
        let captured: model::Observation =
            commands::parse(result).map_err(|error| error.to_string())?;
        let input: model::InspectInput =
            commands::parse(request.params.clone()).map_err(|error| error.to_string())?;
        if captured.asset_id != input.asset_id
            || captured.revision != input.revision
            || request
                .project
                .as_ref()
                .is_none_or(|project| project.id != captured.project_id.as_str())
        {
            return Err("Asset log differs from the captured source or project revision".into());
        }
        captured
            .fields
            .validate()
            .map_err(|error| error.to_string())?;
        self.projects.asset_log = Some(Draft {
            edited: captured.fields.clone(),
            captured,
        });
        Ok(())
    }
}
