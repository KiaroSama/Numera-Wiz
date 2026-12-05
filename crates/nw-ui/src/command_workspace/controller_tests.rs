use super::*;
use crate::{CommandClient, Reply, Response, SaveReply};
use std::{
    collections::BTreeSet,
    sync::{Arc, Mutex},
};

const PROJECT: &str = "10000000-0000-4000-8000-000000000001";
const PARENT_BIN: &str = "10000000-0000-4000-8000-000000000002";

#[derive(Default)]
struct Capture {
    request: Mutex<Option<(Request, Reply)>>,
    credential: Mutex<Option<(Request, Reply)>>,
    native_owner: bool,
}

impl CommandClient for Capture {
    fn send(&self, request: Request, reply: Reply) {
        assert!(!credential_issuance(&request.command.id));
        let mut pending = self.request.lock().unwrap();
        assert!(pending.is_none(), "Expected at most one owner request");
        *pending = Some((request, reply));
    }

    fn supports_native_owner_access(&self) -> bool {
        self.native_owner
    }

    fn deliver_credential_file(&self, request: Request, reply: Reply) {
        assert!(self.native_owner);
        assert!(
            self.credential
                .lock()
                .unwrap()
                .replace((request, reply))
                .is_none()
        );
    }

    fn choose_media(&self, _: Reply) {
        panic!("Command workspace fixture does not use the file picker");
    }

    fn save_artifact(
        &self,
        _: nw_domain::artifacts::ArtifactManifest,
        _: Option<String>,
        _: Arc<nw_domain::download::SaveControl>,
        _: SaveReply,
    ) {
        panic!("Command workspace fixture does not save artifacts");
    }
}

impl Capture {
    fn take(&self, id: &str) -> (Request, Reply) {
        let (request, reply) = self
            .request
            .lock()
            .unwrap()
            .take()
            .expect("Expected owner request");
        assert_eq!(request.command.id, id);
        (request, reply)
    }

    fn complete(&self, id: &str, result: Value) -> Request {
        let (request, reply) = self.take(id);
        reply(Ok(Response::success(&request.request_id, result)));
        request
    }

    fn is_empty(&self) -> bool {
        self.request.lock().unwrap().is_none() && self.credential.lock().unwrap().is_none()
    }
}

fn empty_page(projection: &str) -> Value {
    json!({
        "schema_version": 1, "project_revision": null, "snapshot_id": "controller-page",
        "snapshot_expires_at": "30", "projection": projection, "event_cursor": null,
        "items": [], "next_cursor": null, "total_count": 0, "count_accuracy": "exact"
    })
}

pub(super) fn commands_from_projects_review_and_retry_canonical_requests() {
    let ctx = egui::Context::default();
    let port = Arc::new(Capture::default());
    let mut app = WizApp::with_context(&ctx, port.clone(), "commands-controller".into());
    port.complete("assets.list", empty_page("assets.summary.v1"));
    app.receive(&ctx);
    port.complete("jobs.list", empty_page("jobs.summary.v1"));
    app.receive(&ctx);
    app.enter_projects(&ctx);
    port.complete("projects.list", empty_page("projects.summary.v1"));
    app.receive(&ctx);
    assert!(app.projects.active && app.request_idle());

    let probe = commands::descriptor("media.probe").unwrap();
    for read in ["commands.list", "commands.schema"] {
        app.open_commands(&ctx);
        if read == "commands.schema" {
            port.complete(
                "commands.list",
                json!({"commands": [probe.catalog_entry()]}),
            );
            app.receive(&ctx);
            app.select_command(probe.id.clone(), &ctx);
        }
        assert!(!app.can_close_commands());
        let (failed, reply) = port.take(read);
        reply(Err("Owner connection unavailable".into()));
        app.receive(&ctx);
        assert!(app.can_close_commands());

        app.retry_pending(&ctx);
        let (retried, reply) = port.take(read);
        assert_eq!(
            serde_json::to_vec(&retried).unwrap(),
            serde_json::to_vec(&failed).unwrap(),
        );
        assert!(!app.can_close_commands());
        reply(Err("Owner connection still unavailable".into()));
        app.receive(&ctx);
        app.close_commands(&ctx);
        assert!(!app.command_workspace.open && app.projects.active);
        assert!(app.request_idle() && app.error.is_none() && port.is_empty());
    }
    app.open_commands(&ctx);
    let bin = commands::descriptor("bins.add").unwrap();
    let active = commands::active_registry();
    let entries: Vec<_> = active.iter().map(Descriptor::catalog_entry).collect();
    port.complete("commands.list", json!({"commands": entries}));
    app.receive(&ctx);
    let protected = [
        "access.credentials.issue",
        "access.tokens.issue",
        "access.replay_scope.create",
    ];
    let expected: BTreeSet<_> = active
        .iter()
        .filter(|descriptor| !protected.contains(&descriptor.id.as_str()))
        .map(|descriptor| descriptor.id.as_str())
        .collect();
    let offered: BTreeSet<_> = app
        .command_workspace
        .catalog
        .iter()
        .map(|row| row.id.as_str())
        .collect();
    assert_eq!(offered, expected);
    assert_eq!(offered.len(), app.command_workspace.catalog.len());
    for descriptor in &active {
        if protected.contains(&descriptor.id.as_str()) {
            continue;
        }
        app.select_command(descriptor.id.clone(), &ctx);
        let request = port.complete("commands.schema", json!(descriptor));
        assert_eq!(request.params["id"], descriptor.id);
        app.receive(&ctx);
        assert_eq!(
            app.command_workspace
                .descriptor
                .as_ref()
                .map(|selected| selected.id.as_str()),
            Some(descriptor.id.as_str())
        );
    }

    app.select_command("media.probe".into(), &ctx);
    let schema = port.complete("commands.schema", json!(probe));
    assert_eq!(schema.params, json!({"id": "media.probe"}));
    app.receive(&ctx);
    assert_eq!(
        app.command_workspace.descriptor.as_ref().unwrap().id,
        "media.probe"
    );
    let probe_params = json!({"path": "/fixtures/source clip.mkv"});
    app.command_workspace.params = probe_params.to_string();
    app.review_command().unwrap();
    assert!(port.is_empty(), "Review must not call the owner");
    app.submit_command(&ctx);
    let probe_result = json!({"format": "matroska", "streams": []});
    let request = port.complete("media.probe", probe_result.clone());
    assert_eq!(request.params, probe_params);
    assert!(request.project.is_none());
    assert!(request.replay_scope.is_none() && request.idempotency_key.is_none());
    app.receive(&ctx);
    let result: Value = serde_json::from_str(&app.command_workspace.result).unwrap();
    assert_eq!(result, json!({"result": probe_result, "receipt_id": null}));

    app.select_command("bins.add".into(), &ctx);
    let schema = port.complete("commands.schema", json!(bin));
    assert_eq!(schema.params, json!({"id": "bins.add"}));
    app.receive(&ctx);
    let bin_params = json!({"parent_id": PARENT_BIN, "name": "Camera originals"});
    app.command_workspace.params = bin_params.to_string();
    app.command_workspace.project_id = PROJECT.into();
    app.command_workspace.revision = "41".into();
    app.review_command().unwrap();
    assert!(port.is_empty());
    let reviewed = &app.command_workspace.review.as_ref().unwrap().request;
    assert_eq!(reviewed.params, bin_params);
    let project = reviewed.project.as_ref().unwrap();
    assert_eq!(project.id, PROJECT);
    assert_eq!(project.expected_revision.as_deref(), Some("41"));
    let reviewed_id = reviewed.request_id.clone();
    let reviewed_digest = reviewed.structural_digest();

    app.submit_command(&ctx);
    let scope = format!("c2NvcGU.{}", "A".repeat(43));
    let (scope_request, reply) = port.take("access.replay_scope.create");
    assert!(scope_request.project.is_none() && scope_request.idempotency_key.is_none());
    reply(Err("Write scope acknowledgement unavailable".into()));
    app.receive(&ctx);
    assert!(!app.can_close_commands());
    app.close_commands(&ctx);
    assert!(app.command_workspace.open && app.deferred.is_some());
    app.retry_pending(&ctx);
    let (contradictory_scope, reply) = port.take("access.replay_scope.create");
    assert_eq!(
        serde_json::to_vec(&contradictory_scope).unwrap(),
        serde_json::to_vec(&scope_request).unwrap(),
    );
    let mut contradictory = Response::success(
        &contradictory_scope.request_id,
        json!({"replay_scope":scope}),
    );
    contradictory.error = Some(nw_domain::DomainError::new("OWNER_BUSY", "Owner is busy"));
    reply(Ok(contradictory));
    app.receive(&ctx);
    assert!(app.scope.is_none() && app.deferred.is_some() && !app.request_idle());
    assert!(
        port.is_empty(),
        "Contradictory scope must not send a mutation"
    );
    app.retry_pending(&ctx);
    let scope_retry = port.complete("access.replay_scope.create", json!({"replay_scope": scope}));
    assert_eq!(
        serde_json::to_vec(&scope_retry).unwrap(),
        serde_json::to_vec(&scope_request).unwrap(),
    );
    app.command_workspace.revision = "42".into();
    app.receive(&ctx);
    let (first, reply) = port.take("bins.add");
    assert_eq!(first.request_id, reviewed_id);
    assert_eq!(first.structural_digest(), reviewed_digest);
    assert_eq!(first.idempotency_key.as_deref(), Some(reviewed_id.as_str()));
    assert_eq!(first.replay_scope.as_deref(), Some(scope.as_str()));
    let first_wire = serde_json::to_vec(&first).unwrap();
    reply(Err("Connection lost after sending the request".into()));
    app.receive(&ctx);
    assert!(!app.can_close_commands() && !app.request_idle());
    app.close_commands(&ctx);
    assert!(app.command_workspace.open);

    app.retry_pending(&ctx);
    let (retry, reply) = port.take("bins.add");
    assert_eq!(serde_json::to_vec(&retry).unwrap(), first_wire);
    reply(Ok(Response::success(
        &retry.request_id,
        json!({"revision": "42"}),
    )));
    app.receive(&ctx);
    assert!(
        !app.request_idle(),
        "A write without a receipt is unconfirmed"
    );

    app.retry_pending(&ctx);
    let (retry, reply) = port.take("bins.add");
    assert_eq!(serde_json::to_vec(&retry).unwrap(), first_wire);
    let mut contradictory = Response::success(&retry.request_id, json!({"revision": "42"}));
    contradictory.receipt_id = Some("receipt-bin-add".into());
    contradictory.error = Some(nw_domain::DomainError::new("OWNER_BUSY", "Owner is busy"));
    let previous_result = app.command_workspace.result.clone();
    reply(Ok(contradictory));
    app.receive(&ctx);
    assert!(!app.request_idle() && !app.can_close_commands());
    assert_eq!(app.command_workspace.result, previous_result);

    app.retry_pending(&ctx);
    let (retry, reply) = port.take("bins.add");
    assert_eq!(serde_json::to_vec(&retry).unwrap(), first_wire);
    let mut accepted = Response::success(&retry.request_id, json!({"revision": "42"}));
    accepted.receipt_id = Some("receipt-bin-add".into());
    reply(Ok(accepted));
    app.receive(&ctx);
    let result: Value = serde_json::from_str(&app.command_workspace.result).unwrap();
    assert_eq!(
        result,
        json!({"result": {"revision": "42"}, "receipt_id": "receipt-bin-add"})
    );
    assert!(app.request_idle() && port.is_empty() && app.projects.active);
    native_owner_protected_actions();
}

fn native_owner_protected_actions() {
    let ctx = egui::Context::default();
    let port = Arc::new(Capture {
        native_owner: true,
        ..Default::default()
    });
    let mut app = WizApp::with_context(&ctx, port.clone(), "native-access-controller".into());
    port.complete("assets.list", empty_page("assets.summary.v1"));
    app.receive(&ctx);
    port.complete("jobs.list", empty_page("jobs.summary.v1"));
    app.receive(&ctx);
    app.open_commands(&ctx);
    let ids = [
        "access.credentials.issue",
        "access.tokens.issue",
        "access.replay_scope.create",
    ];
    let active = commands::active_registry();
    let rows: Vec<_> = active.iter().map(Descriptor::catalog_entry).collect();
    port.complete("commands.list", json!({"commands":rows}));
    app.receive(&ctx);
    let expected: BTreeSet<_> = active
        .iter()
        .map(|descriptor| descriptor.id.as_str())
        .collect();
    let offered: BTreeSet<_> = app
        .command_workspace
        .catalog
        .iter()
        .map(|row| row.id.as_str())
        .collect();
    assert_eq!(offered, expected);
    assert_eq!(app.command_workspace.catalog.len(), expected.len());

    for (id, params, outcome) in [
        (ids[0], json!({"profile":"agent"}), "cancel"),
        (ids[0], json!({"profile":"agent"}), "unconfirmed"),
        (
            ids[1],
            json!({"for_access_profile":"agent","port":43800}),
            "saved",
        ),
    ] {
        app.select_command(id.into(), &ctx);
        port.complete("commands.schema", json!(commands::descriptor(id).unwrap()));
        app.receive(&ctx);
        app.command_workspace.params = params.to_string();
        app.review_command().unwrap();
        assert!(
            port.is_empty(),
            "Review cannot open delivery or issue a credential"
        );
        app.submit_command(&ctx);
        assert!(!app.can_close_commands());
        assert!(port.request.lock().unwrap().is_none());
        let (request, reply) = port.credential.lock().unwrap().take().unwrap();
        assert_eq!(request.command.id, id);
        assert_eq!(request.params, params);
        assert!(request.idempotency_key.is_none() && request.replay_scope.is_none());
        let secret = "untrusted-result-must-stay-hidden";
        match outcome {
            "cancel" => reply(Ok(Response::error(
                &request.request_id,
                nw_domain::DomainError::new("CANCELLED", secret),
            ))),
            "unconfirmed" => reply(Err(secret.into())),
            "saved" => reply(Ok(Response::success(
                &request.request_id,
                json!({
                    "file":"/fixture/credential.token", "token_id":"a".repeat(64),
                    "bearer":secret, "profile":{"unexpected":secret},
                }),
            ))),
            _ => unreachable!(),
        }
        app.receive(&ctx);
        app.retry_pending(&ctx);
        assert!(app.request_idle() && port.is_empty());
        assert!(!app.error.as_deref().unwrap_or_default().contains(secret));
        assert!(!app.command_workspace.result.contains(secret));
        if outcome == "saved" {
            let metadata: Value = serde_json::from_str(&app.command_workspace.result).unwrap();
            assert_eq!(
                metadata["result"],
                json!({"file":"/fixture/credential.token","token_id":"a".repeat(64)})
            );
        } else {
            assert!(app.command_workspace.result.is_empty());
        }
    }

    let explicit = ids[2];
    app.scope = Some("automatic-editor-scope".into());
    app.select_command(explicit.into(), &ctx);
    port.complete(
        "commands.schema",
        json!(commands::descriptor(explicit).unwrap()),
    );
    app.receive(&ctx);
    app.review_command().unwrap();
    app.submit_command(&ctx);
    let request = port.complete(
        explicit,
        json!({"replay_scope":"explicit-owner-scope","expires_in_seconds":604800}),
    );
    assert_eq!(request.params, json!({}));
    assert!(
        request.project.is_none()
            && request.idempotency_key.is_none()
            && request.replay_scope.is_none()
    );
    app.receive(&ctx);
    assert!(
        app.command_workspace
            .result
            .contains("explicit-owner-scope")
    );
    assert_eq!(app.scope.as_deref(), Some("automatic-editor-scope"));
    assert!(app.request_idle() && port.is_empty());
}
