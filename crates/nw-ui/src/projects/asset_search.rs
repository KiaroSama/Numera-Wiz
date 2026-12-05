use super::*;
use nw_domain::projects::asset_query::{Condition, Field, Filter, MAX_CONDITIONS, Operator, Sort};

pub(super) struct Draft {
    filter: Filter,
    all_bins: bool,
    sort: Sort,
}

enum Edit {
    Filter(Option<(Option<Filter>, bool, Sort)>),
    Preset(asset_presets::Edit),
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
            sort: Sort::default(),
        }
    }
}

impl Draft {
    pub(super) fn for_view(view: &View) -> Self {
        let mut draft = Self {
            all_bins: view.filter_all_bins,
            sort: view.asset_sort,
            ..Self::default()
        };
        if let Some(filter) = &view.asset_filter {
            draft.filter = filter.clone();
        }
        draft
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
            && group.view.has_asset_view_options()
            && ui
                .add_enabled(
                    self.request_idle(),
                    egui::Button::new("Clear filter and refresh"),
                )
                .clicked()
        {
            let mut view = self.projects.restored_view(group);
            view.clear_asset_view_options();
            view.revision = None;
            self.project_navigate(Navigation::Open(Box::new(view)), ui.ctx());
            return true;
        }
        let Draft {
            filter: draft,
            all_bins,
            sort,
        } = &mut self.projects.asset_filter_draft;
        let presets = &mut self.projects.asset_presets;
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
                    if *all_bins {
                        *sort = Sort::default();
                    }
                    ui.add_enabled_ui(!*all_bins, |ui| {
                        egui::ComboBox::from_id_salt("asset-sort")
                            .selected_text(sort_label(*sort))
                            .show_ui(ui, |ui| {
                                for order in [Sort::NameAsc, Sort::NameDesc] {
                                    ui.selectable_value(sort, order, sort_label(order));
                                }
                            });
                    });
                    let sort_only = *sort != Sort::default()
                        && draft.conditions.len() == 1
                        && draft.conditions[0].text.is_empty();
                    let validity = draft.validate();
                    if let Err(error) = &validity
                        && !sort_only
                    {
                        ui.small(&error.message);
                    }
                    let action = if sort_only {
                        "Apply sort"
                    } else {
                        "Apply filter"
                    };
                    if ui
                        .add_enabled(validity.is_ok() || sort_only, egui::Button::new(action))
                        .clicked()
                    {
                        ui.close();
                        let filter = validity.is_ok().then(|| draft.clone());
                        return Some(Edit::Filter(Some((filter, *all_bins, *sort))));
                    }
                    if ui
                        .add_enabled(
                            group.view.has_asset_view_options(),
                            egui::Button::new("Reset filter and sort"),
                        )
                        .clicked()
                    {
                        ui.close();
                        return Some(Edit::Filter(None));
                    }
                    presets.show(ui, &group.view).map(Edit::Preset)
                })
                .inner
                .flatten()
            })
            .inner;
        match applied {
            Some(Edit::Filter(options)) => {
                let mut view = group.view.clone();
                view.bin_query = None;
                view.clear_asset_view_options();
                if let Some((filter, all_bins, sort)) = options {
                    view.asset_filter = filter;
                    view.filter_all_bins = all_bins;
                    view.asset_sort = sort;
                }
                self.project_reselect(view, ui.ctx());
            }
            Some(Edit::Preset(edit)) => self.edit_asset_preset(edit, group, ui.ctx()),
            None => return false,
        }
        true
    }
}

fn sort_label(sort: Sort) -> &'static str {
    match sort {
        Sort::NameAsc => "Display name ascending",
        Sort::NameDesc => "Display name descending",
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
