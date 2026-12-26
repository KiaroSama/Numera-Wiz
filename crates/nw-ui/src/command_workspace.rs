//! Reach owner-registered operations from the same workspace on native and web.
use super::{Action, WizApp};
use crate::client::InlineDocument;
use eframe::egui;
use nw_domain::commands::{
    self, Descriptor, MAX_COMMAND_BYTES, ProjectContextRule, ProjectRef, Request, StateClass,
};
use nw_domain::download::inline_document_for_request;
use serde_json::{Value, json};
use std::sync::{Arc, Mutex};

#[cfg(test)]
#[path = "command_workspace_coverage_tests.rs"]
mod command_workspace_coverage_tests;
#[cfg(test)]
mod controller_tests;

struct CommandRow {
    id: String,
    label: String,
}

struct Review {
    request: Request,
    text: String,
    durable: bool,
}
type PendingSave = Arc<Mutex<Option<Result<String, String>>>>;

#[derive(Default)]
pub(super) struct CommandWorkspace {
    pub(super) open: bool,
    native_owner_access: bool,
    catalog: Vec<CommandRow>,
    filter: String,
    selected: Option<String>,
    descriptor: Option<Descriptor>,
    schema_text: String,
    params: String,
    project_id: String,
    revision: String,
    review: Option<Review>,
    result: String,
    document: Option<InlineDocument>,
    document_notice: Option<String>,
    pending_save: Option<PendingSave>,
}

fn credential_issuance(id: &str) -> bool {
    matches!(id, "access.credentials.issue" | "access.tokens.issue")
}

fn in_workspace(id: &str, native_owner_access: bool) -> bool {
    native_owner_access || !(credential_issuance(id) || id == "access.replay_scope.create")
}

fn required_text<'a>(value: &'a Value, key: &str) -> Result<&'a str, String> {
    value[key]
        .as_str()
        .ok_or_else(|| format!("Command entry is missing {key}"))
}

impl CommandWorkspace {
    pub(super) fn accept_catalog(&mut self, result: Value) -> Result<(), String> {
        let commands = result["commands"]
            .as_array()
            .ok_or("Expected a command catalog")?;
        let mut catalog = Vec::new();
        for command in commands {
            let id = required_text(command, "id")?;
            if in_workspace(id, self.native_owner_access) {
                catalog.push(CommandRow {
                    id: id.into(),
                    label: required_text(command, "label")?.into(),
                });
            }
        }
        catalog.sort_by(|left, right| left.id.cmp(&right.id));
        self.catalog = catalog;
        Ok(())
    }

    pub(super) fn accept_schema(&mut self, result: Value) -> Result<(), String> {
        let descriptor: Descriptor = serde_json::from_value(result).map_err(|e| e.to_string())?;
        if self.selected.as_deref() != Some(descriptor.id.as_str())
            || !in_workspace(&descriptor.id, self.native_owner_access)
        {
            return Err("Command schema does not match the selected operation".into());
        }
        self.schema_text =
            serde_json::to_string_pretty(&descriptor.params_schema).map_err(|e| e.to_string())?;
        self.descriptor = Some(descriptor);
        Ok(())
    }

    pub(super) fn accept_result(
        &mut self,
        request: &Request,
        result: Value,
        receipt: Option<&str>,
    ) {
        self.document = None;
        self.document_notice = None;
        match inline_document_for_request(request, &result) {
            Ok(document) => self.document = document,
            Err(error) => self.document_notice = Some(error.to_string()),
        }
        let message = json!({"result": result, "receipt_id": receipt});
        self.result = serde_json::to_string_pretty(&message).expect("JSON value serializes");
    }

    pub(super) fn accept_credential_result(
        &mut self,
        id: &str,
        response: Result<nw_domain::commands::Response, String>,
    ) -> Result<(), String> {
        const UNCONFIRMED: &str = "Credential file delivery could not be confirmed.";
        let response = response.map_err(|_| UNCONFIRMED.to_owned())?;
        if response.request_id != id || response.receipt_id.is_some() {
            return Err(UNCONFIRMED.into());
        }
        if !response.ok {
            let message = match response.error.as_ref().map(|error| error.code.as_str()) {
                Some("CANCELLED") => "Credential file selection cancelled.",
                Some("OUTPUT_COLLISION") => "That file already exists. No credential was issued.",
                Some("PERMISSION_DENIED") => {
                    "Credential file delivery requires native owner access."
                }
                Some("CREDENTIAL_DELIVERY_FAILED") => match response.error.as_ref() {
                    Some(error)
                        if error.message
                            == "Token file publication failed; the issued token was revoked" =>
                    {
                        "Credential file publication failed. The issued credential was revoked."
                    }
                    _ => "Credential file publication failed. Revocation could not be confirmed.",
                },
                _ => UNCONFIRMED,
            };
            return Err(message.into());
        }
        let result = response.result.ok_or(UNCONFIRMED)?;
        let file = result["file"]
            .as_str()
            .filter(|path| !path.is_empty())
            .ok_or(UNCONFIRMED)?;
        let token_id = result["token_id"]
            .as_str()
            .filter(|id| {
                id.len() == 64
                    && id
                        .bytes()
                        .all(|byte| matches!(byte, b'0'..=b'9' | b'a'..=b'f'))
            })
            .ok_or(UNCONFIRMED)?;
        self.result = serde_json::to_string_pretty(&json!({
            "result": {"file": file, "token_id": token_id}
        }))
        .map_err(|_| UNCONFIRMED.to_owned())?;
        Ok(())
    }

    pub(super) fn saving(&self) -> bool {
        self.pending_save.is_some()
    }

    pub(super) fn receive_save(&mut self) {
        let result = self
            .pending_save
            .as_ref()
            .and_then(|slot| slot.lock().ok()?.take());
        if let Some(result) = result {
            self.pending_save = None;
            self.document_notice = Some(match result {
                Ok(destination) => format!("Saved verified file to {destination}"),
                Err(error) => error,
            });
        }
    }

    fn clear_selection(&mut self) {
        self.selected = None;
        self.descriptor = None;
        self.schema_text.clear();
        self.params.clear();
        self.params.push_str("{}");
        self.project_id.clear();
        self.revision.clear();
        self.review = None;
        self.result.clear();
        self.document = None;
        self.document_notice = None;
    }

    fn parameters(&self, rule: ProjectContextRule) -> Result<(Value, Option<ProjectRef>), String> {
        let params = commands::decode_json(self.params.as_bytes())
            .map_err(|error| format!("{}: {}", error.code, error.message))?;
        let project = match rule {
            ProjectContextRule::Forbidden => None,
            ProjectContextRule::RequiredRead | ProjectContextRule::RequiredWrite => {
                Some(ProjectRef {
                    id: self.project_id.clone(),
                    expected_revision: (rule == ProjectContextRule::RequiredWrite)
                        .then(|| self.revision.clone()),
                })
            }
        };
        Ok((params, project))
    }

    fn command_picker(&mut self, ui: &mut egui::Ui) -> Option<String> {
        ui.add(
            egui::TextEdit::singleline(&mut self.filter)
                .hint_text("Filter commands…")
                .desired_width(f32::INFINITY),
        );
        let filter = self.filter.trim().to_ascii_lowercase();
        let matching: Vec<usize> = self
            .catalog
            .iter()
            .enumerate()
            .filter(|(_, row)| {
                filter.is_empty()
                    || row.id.to_ascii_lowercase().contains(&filter)
                    || row.label.to_ascii_lowercase().contains(&filter)
            })
            .map(|(i, _)| i)
            .collect();
        ui.label(
            egui::RichText::new(format!(
                "{} of {} commands",
                matching.len(),
                self.catalog.len()
            ))
            .small()
            .weak(),
        );
        let mut chosen = None;
        egui::ScrollArea::vertical()
            .id_salt("command-catalog")
            .auto_shrink([false, false])
            .show_rows(ui, 24.0, matching.len(), |ui, row_range| {
                for idx in row_range {
                    let row = &self.catalog[matching[idx]];
                    let selected = self.selected.as_deref() == Some(row.id.as_str());
                    if ui
                        .selectable_label(selected, format!("{} ({})", row.label, row.id))
                        .clicked()
                        && (!selected || self.descriptor.is_none())
                    {
                        chosen = Some(row.id.clone());
                    }
                }
            });
        chosen
    }

    fn editor(&mut self, ui: &mut egui::Ui) -> bool {
        let Some(descriptor) = self.descriptor.as_ref() else {
            return false;
        };
        ui.separator();
        ui.strong(&descriptor.label);
        ui.label(&descriptor.qualification);
        if descriptor.project_context != ProjectContextRule::Forbidden {
            ui.label("Project ID");
            ui.add(egui::TextEdit::singleline(&mut self.project_id).char_limit(128));
        }
        if descriptor.project_context == ProjectContextRule::RequiredWrite {
            ui.label("Expected project revision");
            ui.add(egui::TextEdit::singleline(&mut self.revision).char_limit(128));
        }
        ui.collapsing("Parameter schema", |ui| {
            text_panel(ui, "command-schema", &self.schema_text)
        });
        ui.label("Parameters (JSON)");
        ui.add(
            egui::TextEdit::multiline(&mut self.params)
                .code_editor()
                .char_limit(MAX_COMMAND_BYTES)
                .desired_rows(5)
                .desired_width(f32::INFINITY),
        );
        ui.button("Review request").clicked()
    }
}

fn text_panel(ui: &mut egui::Ui, id: &'static str, value: &str) {
    egui::ScrollArea::both()
        .id_salt(id)
        .max_height(220.0)
        .show(ui, |ui| {
            ui.add(egui::Label::new(egui::RichText::new(value).monospace()).selectable(true));
        });
}

impl WizApp {
    pub(super) fn open_commands(&mut self, ctx: &egui::Context) {
        if self.workspace_switch_allowed() {
            self.stop_project_playback();
            self.command_workspace = CommandWorkspace {
                open: true,
                native_owner_access: self.client.supports_native_owner_access(),
                ..Default::default()
            };
            self.query("commands.list", json!({}), Action::CommandCatalog, ctx);
        }
    }

    pub(super) fn can_close_commands(&self) -> bool {
        self.command_workspace.open
            && !self.command_workspace.saving()
            && !self.waiting
            && self.deferred.is_none()
            && self.pending.as_ref().is_none_or(|pending| {
                let request = &pending.request;
                matches!(
                    (pending.action, request.command.id.as_str()),
                    (Action::CommandCatalog, "commands.list")
                        | (Action::CommandSchema, "commands.schema")
                ) && request.idempotency_key.is_none()
                    && request.replay_scope.is_none()
            })
    }

    pub(super) fn close_commands(&mut self, ctx: &egui::Context) {
        if !self.can_close_commands() {
            return;
        }
        let discarded_read = self.pending.take().is_some();
        self.command_workspace = CommandWorkspace::default();
        self.error = None;
        if discarded_read {
            self.status.clear();
        } else if self.projects.active {
            self.refresh_project_catalog_if_open(ctx);
        } else {
            self.refresh_assets(ctx);
        }
    }

    fn select_command(&mut self, id: String, ctx: &egui::Context) {
        self.command_workspace.clear_selection();
        self.command_workspace.selected = Some(id.clone());
        self.query(
            "commands.schema",
            json!({"id": id}),
            Action::CommandSchema,
            ctx,
        );
    }

    fn review_command(&mut self) -> Result<(), String> {
        let workspace = &self.command_workspace;
        let descriptor = workspace.descriptor.as_ref().ok_or("Select a command")?;
        let (params, project) = workspace.parameters(descriptor.project_context)?;
        let id = descriptor.id.clone();
        let version = descriptor.version;
        let durable = matches!(descriptor.state_class, StateClass::DurableMutation);
        let Some(mut request) = self.new_request(&id, params, project) else {
            return Ok(());
        };
        if request.command.version != version {
            return Err("The command owner and workspace use different request versions".into());
        }
        if durable {
            request.idempotency_key = Some(request.request_id.clone());
        }
        let text = serde_json::to_string_pretty(&request).map_err(|e| e.to_string())?;
        self.error = None;
        self.command_workspace.review = Some(Review {
            request,
            text,
            durable,
        });
        Ok(())
    }

    fn submit_command(&mut self, ctx: &egui::Context) {
        if !self.request_idle() {
            return;
        }
        if let Some(review) = self.command_workspace.review.take() {
            self.command_workspace.result.clear();
            self.command_workspace.document = None;
            self.command_workspace.document_notice = None;
            if !in_workspace(
                &review.request.command.id,
                self.command_workspace.native_owner_access,
            ) {
                return;
            }
            if credential_issuance(&review.request.command.id) {
                self.dispatch(review.request, Action::CommandCredential, ctx);
            } else if review.durable {
                self.dispatch_mutation(review.request, Action::CommandOutput, ctx);
            } else {
                self.dispatch(review.request, Action::CommandOutput, ctx);
            }
        }
    }

    fn save_command_document(&mut self, ctx: &egui::Context) {
        if let Some(document) = self.command_workspace.document.clone() {
            let slot = Arc::new(Mutex::new(None));
            self.command_workspace.pending_save = Some(slot.clone());
            self.command_workspace.document_notice = None;
            let ctx = ctx.clone();
            self.client.save_inline_document(
                document,
                Box::new(move |result| {
                    if let Ok(mut saved) = slot.lock() {
                        *saved = Some(result);
                    }
                    ctx.request_repaint();
                }),
            );
        }
    }

    pub(super) fn command_workspace_ui(&mut self, ui: &mut egui::Ui) {
        let t = self.current_tokens();
        let gap = t.gap as i8;
        egui::Panel::left("commands-explorer-list")
            .default_size(340.0)
            .min_size(250.0)
            .resizable(true)
            .frame(
                crate::theme::panel_frame(t, false).outer_margin(egui::Margin {
                    left: gap,
                    right: 0,
                    top: gap,
                    bottom: gap,
                }),
            )
            .show(ui, |ui| {
                ui.heading("Commands");
                ui.label(
                    egui::RichText::new(
                        "Inspect schemas and send typed requests to the local owner.",
                    )
                    .size((t.font_size - 1.5).max(10.5))
                    .color(t.text_dim),
                );
                ui.add_space(4.0);
                if self.waiting || self.command_workspace.saving() {
                    ui.spinner();
                } else if let Some(id) = self.command_workspace.command_picker(ui) {
                    self.select_command(id, ui.ctx());
                }
            });
        egui::CentralPanel::default()
            .frame(crate::theme::panel_frame(t, true).outer_margin(egui::Margin::same(gap)))
            .show(ui, |ui| {
                egui::ScrollArea::vertical()
                    .id_salt("command-workspace")
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        if let Some(error) = &self.error {
                            ui.colored_label(ui.visuals().error_fg_color, error);
                        }
                        if self.waiting || self.command_workspace.saving() {
                            ui.spinner();
                        } else if self.pending.is_some() {
                            if ui.button("Retry captured request").clicked() {
                                self.retry_pending(ui.ctx());
                            }
                        } else if let Some(review) = &self.command_workspace.review {
                            ui.strong("Canonical request");
                            text_panel(ui, "command-review", &review.text);
                            let submit = if credential_issuance(&review.request.command.id) {
                                "Choose private credential file…"
                            } else {
                                "Send reviewed request"
                            };
                            ui.horizontal(|ui| {
                                if ui.button(submit).clicked() {
                                    self.submit_command(ui.ctx());
                                }
                                if ui.button("Back to parameters").clicked() {
                                    self.command_workspace.review = None;
                                }
                            });
                        } else if self.command_workspace.descriptor.is_some() {
                            if self.request_idle()
                                && self.command_workspace.editor(ui)
                                && let Err(error) = self.review_command()
                            {
                                self.error = Some(error);
                            }
                        } else {
                            crate::theme::card_frame(t).show(ui, |ui| {
                                ui.label(
                                    egui::RichText::new("Select a command on the left")
                                        .size(t.font_size + 1.0)
                                        .color(t.text),
                                );
                                ui.label(
                                    egui::RichText::new(
                                        "Filter the catalog to inspect JSON schemas, test owner operations, and save verified documents.",
                                    )
                                    .size(t.font_size - 1.0)
                                    .color(t.text_dim),
                                );
                            });
                        }
                        if !self.command_workspace.result.is_empty() {
                            ui.separator();
                            ui.strong("Result");
                            ui.horizontal(|ui| {
                                if ui.button("Copy result JSON").clicked() {
                                    ui.ctx().copy_text(self.command_workspace.result.clone());
                                }
                                if self.command_workspace.document.is_some()
                                    && ui
                                        .add_enabled(
                                            !self.command_workspace.saving(),
                                            egui::Button::new("Save verified file…"),
                                        )
                                        .clicked()
                                {
                                    self.save_command_document(ui.ctx());
                                }
                            });
                            if let Some(notice) = &self.command_workspace.document_notice {
                                ui.label(notice);
                            }
                            text_panel(ui, "command-result", &self.command_workspace.result);
                        }
                    });
            });
    }
}

#[cfg(test)]
pub(super) fn controller_cases() {
    tests::cases();
    controller_tests::commands_from_projects_review_and_retry_canonical_requests();
}

#[cfg(test)]
mod tests {
    use super::*;

    pub(super) fn cases() {
        active_registry_media_and_project_commands_are_reachable();
        request_parameters_keep_context_outside_the_strict_json_object();
    }

    fn active_registry_media_and_project_commands_are_reachable() {
        let descriptors = commands::active_registry();
        let rows: Vec<_> = descriptors.iter().map(Descriptor::catalog_entry).collect();
        let mut workspace = CommandWorkspace::default();
        workspace.accept_catalog(json!({"commands": rows})).unwrap();
        for descriptor in descriptors {
            let available = workspace.catalog.iter().any(|row| row.id == descriptor.id);
            if in_workspace(&descriptor.id, false) {
                assert!(available, "Missing {}", descriptor.id);
                workspace.selected = Some(descriptor.id.clone());
                workspace.accept_schema(json!(descriptor)).unwrap();
            } else {
                assert!(!available, "Exposed credential delivery {}", descriptor.id);
            }
        }
    }

    fn request_parameters_keep_context_outside_the_strict_json_object() {
        let mut workspace = CommandWorkspace {
            params: r#"{"sequence_id":"target","clips":["clip"]}"#.into(),
            project_id: "project".into(),
            revision: "41".into(),
            ..Default::default()
        };
        let (params, project) = workspace
            .parameters(ProjectContextRule::RequiredWrite)
            .unwrap();
        assert_eq!(params["sequence_id"], "target");
        assert!(params.get("project").is_none());
        assert_eq!(project.unwrap().expected_revision.as_deref(), Some("41"));
        workspace.params = r#"{"id":"1","id":"2"}"#.into();
        assert!(workspace.parameters(ProjectContextRule::Forbidden).is_err());
    }
}
