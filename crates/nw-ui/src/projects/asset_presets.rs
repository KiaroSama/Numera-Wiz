//! Principal-scoped saved filters and sorts shown in the shared project menu.
use super::*;
use nw_domain::projects::{EntityId, asset_presets as model};

#[derive(Default)]
pub(super) struct Draft {
    catalog: Option<model::Catalog>,
    name: String,
    editing: Option<(EntityId, String)>,
}

pub(super) enum Edit {
    Load,
    Save(model::Save),
    Rename(model::Rename),
    Remove(model::Remove),
    Apply(model::Preset),
}

impl Draft {
    pub(super) fn show(&mut self, ui: &mut egui::Ui, view: &View) -> Option<Edit> {
        ui.menu_button("Saved asset views", |ui| {
            if ui.button("Refresh presets").clicked() {
                ui.close();
                return Some(Edit::Load);
            }
            let catalog = self.catalog.as_ref()?;
            for preset in &catalog.presets {
                let (apply, manage) = ui
                    .push_id(preset.id.as_str(), |ui| {
                        ui.horizontal(|ui| {
                            (
                                ui.button(&preset.name).clicked(),
                                ui.small_button("Manage").clicked(),
                            )
                        })
                        .inner
                    })
                    .inner;
                if apply {
                    ui.close();
                    return Some(Edit::Apply(preset.clone()));
                }
                if manage {
                    self.editing = Some((preset.id.clone(), preset.name.clone()));
                }
            }
            if let Some((id, draft)) = self.editing.as_mut()
                && let Some(preset) = catalog.presets.iter().find(|row| row.id == *id)
            {
                ui.separator();
                ui.label(format!("Manage {}", preset.name));
                ui.add(
                    egui::TextEdit::singleline(draft)
                        .hint_text("Preset name")
                        .char_limit(128),
                );
                let name = draft.trim();
                let valid = name != preset.name && nw_domain::projects::label(name).is_ok();
                if ui
                    .add_enabled(valid, egui::Button::new("Rename preset"))
                    .clicked()
                {
                    ui.close();
                    return Some(Edit::Rename(model::Rename {
                        preset_id: id.clone(),
                        name: name.into(),
                        expected_revision: catalog.revision,
                    }));
                }
                if ui.button("Remove preset").clicked() {
                    ui.close();
                    return Some(Edit::Remove(model::Remove {
                        preset_id: id.clone(),
                        expected_revision: catalog.revision,
                    }));
                }
            }
            ui.separator();
            ui.add(
                egui::TextEdit::singleline(&mut self.name)
                    .hint_text("New preset name")
                    .char_limit(128),
            );
            let name = self.name.trim();
            let save_available = !view.filter_all_bins
                && catalog.presets.len() < model::MAX_PRESETS
                && nw_domain::projects::label(name).is_ok();
            if ui
                .add_enabled(save_available, egui::Button::new("Save current bin view"))
                .clicked()
            {
                ui.close();
                return Some(Edit::Save(model::Save {
                    expected_revision: catalog.revision,
                    name: name.into(),
                    options: model::Options {
                        filter: view.asset_filter.clone().or_else(|| {
                            view.bin_query.as_ref().map(|name| asset_query::Filter {
                                conditions: vec![asset_query::Condition {
                                    field: asset_query::Field::Name,
                                    operator: asset_query::Operator::Contains,
                                    text: name.clone(),
                                }],
                                match_all: true,
                                case_sensitive: false,
                            })
                        }),
                        sort: view.asset_sort,
                    },
                }));
            }
            None
        })
        .inner
        .flatten()
    }
}

impl WizApp {
    pub(super) fn edit_asset_preset(&mut self, edit: Edit, group: &Group, ctx: &egui::Context) {
        match edit {
            Edit::Load => self.query(model::LIST, json!({}), Action::AssetPresets, ctx),
            Edit::Save(input) => self.mutate(model::SAVE, json!(input), Action::AssetPresets, ctx),
            Edit::Rename(input) => {
                self.mutate(model::RENAME, json!(input), Action::AssetPresets, ctx)
            }
            Edit::Remove(input) => {
                self.mutate(model::REMOVE, json!(input), Action::AssetPresets, ctx)
            }
            Edit::Apply(preset) => {
                let mut view = group.view.clone();
                view.bin_query = None;
                view.filter_all_bins = false;
                view.asset_filter = preset.options.filter;
                view.asset_sort = preset.options.sort;
                view.asset_preset = Some(preset.id);
                self.project_reselect(view, ctx);
            }
        }
    }

    pub(crate) fn receive_asset_presets(
        &mut self,
        result: Value,
        receipt: Option<&str>,
        request: &Request,
        ctx: &egui::Context,
    ) -> Result<(), String> {
        let command = request.command.id.as_str();
        if (command != model::LIST) != receipt.is_some() {
            return Err("Asset view preset response has the wrong receipt state".into());
        }
        let catalog: model::Catalog =
            serde_json::from_value(result).map_err(|error| error.to_string())?;
        catalog.validate().map_err(|error| error.message)?;
        let draft = &mut self.projects.asset_presets;
        if draft
            .catalog
            .as_ref()
            .is_some_and(|active| active.revision > catalog.revision)
        {
            return Err("Returned asset view presets are older than the active settings".into());
        }
        if command == model::SAVE {
            draft.name.clear();
        }
        draft.editing = None;
        let detaching = self.projects.group.as_ref().and_then(|group| {
            let id = group.view.asset_preset.as_ref()?;
            (!catalog.presets.iter().any(|row| &row.id == id)).then(|| group.view.clone())
        });
        draft.catalog = Some(catalog);
        if let Some(mut view) = detaching.filter(|_| self.project_ready()) {
            // Preserve the applied options while moving to a fresh ad hoc snapshot.
            view.asset_preset = None;
            self.project_reselect(view, ctx);
        }
        Ok(())
    }
}
