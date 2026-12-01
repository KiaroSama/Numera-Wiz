use super::*;
use nw_domain::projects::asset_query::{Condition, Field, Filter, MAX_CONDITIONS, Operator};

pub(super) struct Draft {
    filter: Filter,
    all_bins: bool,
}

fn blank_condition() -> Condition {
    Condition {
        field: Field::Name,
        operator: Operator::Contains,
        text: String::new(),
    }
}

impl Default for Draft {
    fn default() -> Self {
        Self {
            filter: Filter {
                conditions: vec![blank_condition()],
                match_all: true,
                case_sensitive: false,
            },
            all_bins: false,
        }
    }
}

impl Draft {
    pub(super) fn for_view(view: &View) -> Self {
        match view.asset_filter.as_ref() {
            Some(filter) => Self {
                filter: filter.clone(),
                all_bins: view.filter_all_bins,
            },
            None => Self::default(),
        }
    }
}

impl WizApp {
    pub(super) fn project_asset_search(
        &mut self,
        ui: &mut egui::Ui,
        group: &Group,
        ready: bool,
    ) -> bool {
        if self.projects.stale
            && self.projects.navigation.is_none()
            && self.projects.staging.is_none()
            && group.view.asset_filter.is_some()
            && ui
                .add_enabled(
                    self.request_idle(),
                    egui::Button::new("Clear filter and refresh"),
                )
                .clicked()
        {
            let mut view = self.projects.restored_view(group);
            view.asset_filter = None;
            view.filter_all_bins = false;
            view.revision = None;
            self.project_navigate(Navigation::Open(Box::new(view)), ui.ctx());
            return true;
        }
        let Draft {
            filter: draft,
            all_bins,
        } = &mut self.projects.asset_filter_draft;
        let applied = ui
            .add_enabled_ui(ready, |ui| {
                ui.menu_button("Filter items", |ui| {
                    let mut remove = None;
                    let removable = draft.conditions.len() > 1;
                    for (index, condition) in draft.conditions.iter_mut().enumerate() {
                        ui.push_id(index, |ui| {
                            ui.horizontal(|ui| {
                                egui::ComboBox::from_id_salt("field")
                                    .selected_text(field_label(condition.field))
                                    .show_ui(ui, |ui| {
                                        for field in [Field::Name, Field::Kind] {
                                            ui.selectable_value(
                                                &mut condition.field,
                                                field,
                                                field_label(field),
                                            );
                                        }
                                    });
                                egui::ComboBox::from_id_salt("operator")
                                    .selected_text(operator_label(condition.operator))
                                    .show_ui(ui, |ui| {
                                        for operator in [
                                            Operator::Contains,
                                            Operator::Equals,
                                            Operator::StartsWith,
                                            Operator::EndsWith,
                                            Operator::DoesNotContain,
                                        ] {
                                            ui.selectable_value(
                                                &mut condition.operator,
                                                operator,
                                                operator_label(operator),
                                            );
                                        }
                                    });
                            });
                            ui.horizontal(|ui| {
                                ui.add(
                                    egui::TextEdit::singleline(&mut condition.text)
                                        .hint_text("Filter text")
                                        .char_limit(128)
                                        .desired_width(130.0),
                                );
                                if ui
                                    .add_enabled(removable, egui::Button::new("Remove"))
                                    .clicked()
                                {
                                    remove = Some(index);
                                }
                            });
                        });
                    }
                    if let Some(index) = remove {
                        draft.conditions.remove(index);
                    }
                    if ui
                        .add_enabled(
                            draft.conditions.len() < MAX_CONDITIONS,
                            egui::Button::new("Add condition"),
                        )
                        .clicked()
                    {
                        draft.conditions.push(blank_condition());
                    }
                    ui.checkbox(&mut draft.match_all, "Match all conditions");
                    ui.checkbox(&mut draft.case_sensitive, "Match case");
                    ui.checkbox(all_bins, "Search all project bins");
                    let validity = draft.validate();
                    if let Err(error) = &validity {
                        ui.small(&error.message);
                    }
                    if ui
                        .add_enabled(validity.is_ok(), egui::Button::new("Apply filter"))
                        .clicked()
                    {
                        ui.close();
                        return Some(Some((draft.clone(), *all_bins)));
                    }
                    if ui
                        .add_enabled(
                            group.view.asset_filter.is_some(),
                            egui::Button::new("Clear filter"),
                        )
                        .clicked()
                    {
                        ui.close();
                        return Some(None);
                    }
                    None
                })
                .inner
                .flatten()
            })
            .inner;
        let Some(filter) = applied else {
            return false;
        };
        let mut view = group.view.clone();
        view.bin_query = None;
        view.filter_all_bins = filter.as_ref().is_some_and(|(_, all)| *all);
        view.asset_filter = filter.map(|(filter, _)| filter);
        self.project_reselect(view, ui.ctx());
        true
    }
}

fn field_label(field: Field) -> &'static str {
    match field {
        Field::Name => "Display name",
        Field::Kind => "Item kind",
    }
}

fn operator_label(operator: Operator) -> &'static str {
    match operator {
        Operator::Contains => "Contains",
        Operator::Equals => "Equals",
        Operator::StartsWith => "Starts with",
        Operator::EndsWith => "Ends with",
        Operator::DoesNotContain => "Does not contain",
    }
}
