//! Shared bin and Inspector controls for checking exact registered originals.
use super::*;
use nw_domain::projects::{EntityId, source_availability as model};

#[derive(Default)]
pub(super) struct Draft {
    project: String,
    revision: String,
    selected: BTreeSet<EntityId>,
    pub(super) report: Option<model::Report>,
}

impl Draft {
    fn bind(&mut self, group: &Group) {
        if self.project != group.key.project || self.revision != group.key.revision {
            self.project.clone_from(&group.key.project);
            self.revision.clone_from(&group.key.revision);
            self.selected.clear();
            self.report = None;
        }
    }
}

impl WizApp {
    pub(super) fn project_bin_availability(&mut self, ui: &mut egui::Ui, group: &Group) {
        self.projects.source_availability.bind(group);
        let ready = self.project_ready();
        let stale = self.projects.stale;
        let draft = &mut self.projects.source_availability;
        if draft.selected.is_empty()
            && draft.report.is_none()
            && !group
                .bins
                .items
                .iter()
                .any(|item| item.kind == "source_binding")
        {
            return;
        }
        let scan = ui
            .collapsing("Source availability", |ui| {
                egui::ScrollArea::vertical()
                    .id_salt("project-original-selection")
                    .max_height(144.0)
                    .show(ui, |ui| {
                        for item in group
                            .bins
                            .items
                            .iter()
                            .filter(|item| item.kind == "source_binding")
                        {
                            let mut selected = draft.selected.contains(&item.id);
                            if ui
                                .add_enabled(
                                    ready
                                        && (selected || draft.selected.len() < model::MAX_SOURCES),
                                    egui::Checkbox::new(
                                        &mut selected,
                                        format!("{} · {}", item.name, item.id.as_str()),
                                    ),
                                )
                                .changed()
                            {
                                if selected {
                                    draft.selected.insert(item.id.clone());
                                } else {
                                    draft.selected.remove(&item.id);
                                }
                            }
                        }
                    });
                ui.label(format!("{} selected source bindings", draft.selected.len()));
                if ui
                    .add_enabled(
                        ready && !draft.selected.is_empty(),
                        egui::Button::new("Check selected originals"),
                    )
                    .clicked()
                {
                    return true;
                }
                if ui
                    .add_enabled(
                        ready && !draft.selected.is_empty(),
                        egui::Button::new("Clear source selection"),
                    )
                    .clicked()
                {
                    draft.selected.clear();
                }
                if let Some(report) = draft.report.as_ref().filter(|_| !stale) {
                    egui::ScrollArea::vertical()
                        .id_salt("project-original-status")
                        .max_height(144.0)
                        .show(ui, |ui| {
                            for row in &report.items {
                                ui.label(format!(
                                    "{} · {}",
                                    row.source_binding_id,
                                    label(row.status)
                                ));
                            }
                        });
                }
                false
            })
            .body_returned
            .unwrap_or(false);
        if scan {
            let ids = draft.selected.iter().cloned().collect();
            self.submit_project_availability(group, ids, ui.ctx());
        }
    }

    pub(super) fn project_inspector_availability(&mut self, ui: &mut egui::Ui, group: &Group) {
        let Some(id) = group
            .source
            .as_ref()
            .filter(|source| source["source_kind"] == "registered")
            .and_then(|source| source["id"].as_str())
            .and_then(|id| EntityId::parse(id).ok())
        else {
            return;
        };
        self.projects.source_availability.bind(group);
        if ui
            .add_enabled(
                self.project_ready(),
                egui::Button::new("Check original file"),
            )
            .clicked()
        {
            self.submit_project_availability(group, vec![id.clone()], ui.ctx());
        }
        if !self.projects.stale
            && let Some(row) = self
                .projects
                .source_availability
                .report
                .as_ref()
                .and_then(|report| report.items.iter().find(|row| row.source_binding_id == id))
        {
            ui.label(format!("Last original check: {}", label(row.status)));
        }
    }

    pub(super) fn submit_project_availability(
        &mut self,
        group: &Group,
        source_ids: Vec<EntityId>,
        ctx: &egui::Context,
    ) {
        if !self.project_ready() {
            return;
        }
        let input = Revision::parse(&group.key.revision).and_then(|revision| {
            let input = model::Input {
                revision,
                source_ids,
            };
            input.validate()?;
            Ok(input)
        });
        let input = match input {
            Ok(input) => input,
            Err(error) => {
                self.error = Some(error.message);
                return;
            }
        };
        self.projects.source_availability.bind(group);
        self.projects.source_availability.report = None;
        self.query_with_project(
            model::COMMAND,
            json!(input),
            Some(ProjectRef {
                id: group.key.project.clone(),
                expected_revision: None,
            }),
            self.project_action(Phase::SourceAvailability),
            ctx,
        );
    }

    pub(super) fn accept_project_availability(
        &mut self,
        result: Value,
        request: &Request,
        receipt: Option<&str>,
    ) -> Result<(), String> {
        let report: model::Report =
            serde_json::from_value(result).map_err(|error| error.to_string())?;
        let captured: model::Input =
            serde_json::from_value(request.params.clone()).map_err(|error| error.to_string())?;
        captured.validate().map_err(|error| error.message)?;
        let group = self
            .projects
            .group
            .as_ref()
            .ok_or("No displayed project for source availability")?;
        if self.projects.stale
            || receipt.is_some()
            || request.command.id != model::COMMAND
            || request
                .project
                .as_ref()
                .is_none_or(|project| project.id != group.key.project)
            || report.project_id.as_str() != group.key.project
            || report.selection != captured
            || captured.revision.to_string() != group.key.revision
            || !report
                .items
                .iter()
                .map(|row| &row.source_binding_id)
                .eq(&captured.source_ids)
        {
            return Err(
                "The source availability report differs from the captured project or selection"
                    .into(),
            );
        }
        self.projects.source_availability.report = Some(report);
        Ok(())
    }
}

fn label(status: model::Status) -> &'static str {
    match status {
        model::Status::Available => "Verified original available",
        model::Status::Missing => "Original missing",
        model::Status::Changed => "Original changed",
        model::Status::Unavailable => "Original unavailable",
        model::Status::Unsupported => "No supported original",
        model::Status::ByteBudget => "Scan byte limit reached",
    }
}
