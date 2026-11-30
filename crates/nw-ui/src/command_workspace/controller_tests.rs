use super::*;
use crate::{CommandClient, Reply, Response, SaveReply};
use std::sync::{Arc, Mutex};

const PROJECT: &str = "10000000-0000-4000-8000-000000000001";
const PARENT_BIN: &str = "10000000-0000-4000-8000-000000000002";

#[derive(Default)]
struct Capture(Mutex<Option<(Request, Reply)>>);

impl CommandClient for Capture {
    fn send(&self, request: Request, reply: Reply) {
        let mut pending = self.0.lock().unwrap();
        assert!(pending.is_none(), "Expected at most one owner request");
        *pending = Some((request, reply));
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
            .0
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
        self.0.lock().unwrap().is_none()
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

    app.open_commands(&ctx);
    let probe = commands::descriptor("media.probe").unwrap();
    let bin = commands::descriptor("bins.add").unwrap();
    port.complete(
        "commands.list",
        json!({"commands": [probe.catalog_entry(), bin.catalog_entry()]}),
    );
    app.receive(&ctx);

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
    let scope_request = port.complete("access.replay_scope.create", json!({"replay_scope": scope}));
    assert!(scope_request.project.is_none() && scope_request.idempotency_key.is_none());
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
    assert!(!app.request_idle());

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
}
