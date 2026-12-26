//! Coordinate owner requests, replay and pending UI actions.
use super::*;

impl WizApp {
    pub(super) fn refresh_assets(&mut self, ctx: &egui::Context) {
        self.query(
            "assets.list",
            json!({"replace_snapshot":self.assets_snapshot}),
            Action::Assets,
            ctx,
        );
    }
    pub(super) fn refresh_jobs(&mut self, ctx: &egui::Context) {
        self.query(
            "jobs.list",
            json!({"replace_snapshot":self.jobs_snapshot}),
            Action::Jobs,
            ctx,
        );
    }
    pub(super) fn dispatch(&mut self, request: Request, action: Action, ctx: &egui::Context) {
        if self.waiting {
            return;
        }
        if let Some(pending) = &self.pending
            && (pending.action != action
                || serde_json::to_vec(&pending.request).ok() != serde_json::to_vec(&request).ok())
        {
            return;
        }
        if matches!(action, Action::CommandOutput | Action::CommandCredential)
            && serde_json::to_vec(&request)
                .is_ok_and(|bytes| bytes.len() > nw_domain::commands::MAX_COMMAND_BYTES)
        {
            self.error = Some("RESOURCE_LIMIT: Request exceeds 1 MiB".into());
            return;
        }
        self.error = None;
        self.waiting = true;
        self.pending = Some(Pending {
            request: request.clone(),
            action,
        });
        let inbox = self.inbox.clone();
        let repaint = ctx.clone();
        let request_id = request.request_id.clone();
        let reply: Reply = Box::new(move |response| {
            if let Ok(mut slot) = inbox.lock() {
                *slot = Some(Received {
                    request_id: Some(request_id),
                    action,
                    response,
                });
            }
            repaint.request_repaint();
        });
        if action == Action::CommandCredential {
            self.client.deliver_credential_file(request, reply);
        } else {
            self.client.send(request, reply);
        }
    }
    pub(super) fn query(&mut self, id: &str, params: Value, action: Action, ctx: &egui::Context) {
        self.query_with_project(id, params, None, action, ctx);
    }
    pub(super) fn request_idle(&self) -> bool {
        !self.waiting && self.pending.is_none() && self.deferred.is_none()
    }
    pub(super) fn workspace_switch_allowed(&self) -> bool {
        self.request_idle()
            && !self.folder.open
            && !self.batch.open
            && self.artifact_manifest.is_none()
            && self.selection_report.is_none()
            && self.save_control.is_none()
    }
    pub(super) fn cleanup_actions_allowed(&self, ctx: &egui::Context) -> bool {
        !self.projects.active
            && !self.command_workspace.open
            && self.request_idle()
            && !ctx.text_edit_focused()
    }
    fn action_allowed(&self, action: Action, ctx: &egui::Context) -> bool {
        match action {
            Action::CommandCatalog
            | Action::CommandSchema
            | Action::CommandOutput
            | Action::CommandCredential => self.command_workspace.open,
            Action::Scope => self.deferred.is_some(),
            Action::PresentationEvents => self.event_window.open,
            Action::PreferencesGet | Action::PreferencesSet => true,
            _ if self.command_workspace.open => false,
            Action::Project(_)
            | Action::ProjectSceneCandidates(_)
            | Action::ProjectNote
            | Action::ProjectAssetLog
            | Action::AssetPresets
            | Action::ShortcutMap => self.projects.active,
            Action::SourcePreview if self.projects.active => self.project_monitor_asset().is_some(),
            #[cfg(target_arch = "wasm32")]
            Action::SourceSegment if self.projects.active => self.project_monitor_asset().is_some(),
            _ if self.projects.active => false,
            Action::Plan(_)
            | Action::Submit
            | Action::Output(_)
            | Action::SelectionReport(_)
            | Action::BatchOutput(_, _)
            | Action::BatchPlan(_)
            | Action::BatchSubmit
            | Action::Register
            | Action::Intake
            | Action::FolderBatchPlan(_)
            | Action::FolderRegister => !ctx.text_edit_focused(),
            _ => true,
        }
    }
    pub(super) fn new_request(
        &mut self,
        id: &str,
        params: Value,
        project: Option<ProjectRef>,
    ) -> Option<Request> {
        let Some(sequence) = self.sequence.checked_add(1) else {
            self.error = Some("Request identity exhausted; reopen the application.".into());
            return None;
        };
        self.sequence = sequence;
        let mut request = Request::query(id, params);
        request.request_id = format!("{}-{}", self.session, sequence);
        request.project = project;
        if let Err(error) = request.validate() {
            self.error = Some(format!("{}: {}", error.code, error.message));
            return None;
        }
        Some(request)
    }
    pub(super) fn query_with_project(
        &mut self,
        id: &str,
        params: Value,
        project: Option<ProjectRef>,
        action: Action,
        ctx: &egui::Context,
    ) {
        if self.waiting
            || self.pending.is_some()
            || !self.action_allowed(action, ctx)
            || (self.deferred.is_some() && !matches!(action, Action::Scope))
        {
            return;
        }
        if let Some(request) = self.new_request(id, params, project) {
            self.dispatch(request, action, ctx);
        }
    }
    pub(super) fn mutate(&mut self, id: &str, params: Value, action: Action, ctx: &egui::Context) {
        self.mutate_with_project(id, params, None, action, ctx);
    }
    pub(super) fn mutate_with_project(
        &mut self,
        id: &str,
        params: Value,
        project: Option<ProjectRef>,
        action: Action,
        ctx: &egui::Context,
    ) -> bool {
        if !self.request_idle() || !self.action_allowed(action, ctx) {
            return false;
        }
        let Some(request) = self.new_request(id, params, project) else {
            return false;
        };
        self.dispatch_mutation(request, action, ctx)
    }
    pub(super) fn dispatch_mutation(
        &mut self,
        mut request: Request,
        action: Action,
        ctx: &egui::Context,
    ) -> bool {
        // Allocate the complete intent identity before scope bootstrap; no continuation
        // rereads a selected project, form, expected revision or idempotency key.
        request.idempotency_key = Some(request.request_id.clone());
        let Some(scope) = self.scope.clone() else {
            self.deferred = Some(DeferredIntent { request, action });
            self.query("access.replay_scope.create", json!({}), Action::Scope, ctx);
            if self.pending.is_none() {
                self.deferred = None;
                return false;
            }
            return true;
        };
        request.replay_scope = Some(scope);
        self.dispatch(request, action, ctx);
        true
    }
    pub(super) fn retry_pending(&mut self, ctx: &egui::Context) {
        if !self.waiting
            && let Some(pending) = &self.pending
            && pending.action != Action::CommandCredential
        {
            let request = pending.request.clone();
            let action = pending.action;
            self.dispatch(request, action, ctx);
        }
    }
}
