//! Headless coverage tests for `command_workspace` controller, pickers, editors, and UI flows.

use super::*;
use crate::{
    avc_cleanup_coverage_tests::{empty_page, find},
    client::{CommandClient, DocumentReply, InlineDocument, Reply, SaveReply},
};
use nw_domain::{DomainError, commands::Response, projects::hash as sha256_hex};
use std::{
    collections::VecDeque,
    sync::{Arc, Mutex},
};

const VALID_PROJECT: &str = "10000000-0000-4000-8000-000000000001";

fn expect_err<T>(result: Result<T, String>) -> String {
    match result {
        Ok(_) => panic!("expected Err"),
        Err(message) => message,
    }
}

#[derive(Default)]
struct StubClient {
    sent: Mutex<VecDeque<(Request, Reply)>>,
    credentials: Mutex<VecDeque<(Request, Reply)>>,
    native_owner: bool,
    save_result: Mutex<Option<Result<String, String>>>,
    save_calls: Mutex<usize>,
}

impl CommandClient for StubClient {
    fn send(&self, request: Request, reply: Reply) {
        self.sent.lock().unwrap().push_back((request, reply));
    }

    fn supports_native_owner_access(&self) -> bool {
        self.native_owner
    }

    fn deliver_credential_file(&self, request: Request, reply: Reply) {
        self.credentials.lock().unwrap().push_back((request, reply));
    }

    fn choose_media(&self, _reply: Reply) {
        panic!("unused in command workspace coverage tests");
    }

    fn save_artifact(
        &self,
        _manifest: nw_domain::artifacts::ArtifactManifest,
        _destination: Option<String>,
        _control: Arc<nw_domain::download::SaveControl>,
        _reply: SaveReply,
    ) {
        panic!("unused in command workspace coverage tests");
    }

    fn save_inline_document(&self, _document: InlineDocument, reply: DocumentReply) {
        *self.save_calls.lock().unwrap() += 1;
        if let Some(outcome) = self.save_result.lock().unwrap().take() {
            reply(outcome);
        }
    }
}

impl StubClient {
    fn take_sent(&self, id: &str) -> (Request, Reply) {
        let (request, reply) = self
            .sent
            .lock()
            .unwrap()
            .pop_front()
            .expect("expected queued request");
        assert_eq!(request.command.id, id);
        (request, reply)
    }

    fn complete(&self, id: &str, result: Value) -> Request {
        let (request, reply) = self.take_sent(id);
        reply(Ok(Response::success(&request.request_id, result)));
        request
    }

    fn drain_sent(&self) -> usize {
        self.sent.lock().unwrap().drain(..).count()
    }
}

fn boot(native_owner: bool) -> (egui::Context, Arc<StubClient>, WizApp) {
    let ctx = egui::Context::default();
    ctx.all_styles_mut(|s| s.animation_time = 0.0);
    let port = Arc::new(StubClient {
        native_owner,
        ..Default::default()
    });
    let mut app = WizApp::with_context(&ctx, port.clone(), "cmd-ws-cov".into());
    port.complete("assets.list", empty_page("p1", "assets.summary.v1"));
    app.receive(&ctx);
    port.complete("jobs.list", empty_page("p2", "jobs.summary.v1"));
    app.receive(&ctx);
    assert!(app.request_idle());
    (ctx, port, app)
}

fn raw_input(events: Vec<egui::Event>) -> egui::RawInput {
    egui::RawInput {
        screen_rect: Some(egui::Rect::from_min_size(
            egui::Pos2::ZERO,
            egui::vec2(1440.0, 2400.0),
        )),
        events,
        ..egui::RawInput::default()
    }
}

fn click_events(pos: egui::Pos2) -> Vec<egui::Event> {
    let btn = |pressed| egui::Event::PointerButton {
        pos,
        button: egui::PointerButton::Primary,
        pressed,
        modifiers: egui::Modifiers::NONE,
    };
    vec![egui::Event::PointerMoved(pos), btn(true), btn(false)]
}

fn run_ws(
    ctx: &egui::Context,
    events: Vec<egui::Event>,
    app: &mut WizApp,
) -> Vec<egui::epaint::ClippedShape> {
    let out = ctx.run_ui(raw_input(events), |ui| app.command_workspace_ui(ui));
    let shapes = out.shapes.clone();
    out.drop_without_applying_deltas();
    shapes
}

fn click_ws(ctx: &egui::Context, app: &mut WizApp, needle: &str, exact: bool) -> bool {
    let _ = run_ws(ctx, vec![], app);
    let shapes = run_ws(ctx, vec![], app);
    let Some(pos) = find(&shapes, needle, exact) else {
        return false;
    };
    let _ = run_ws(ctx, click_events(pos), app);
    true
}

fn run_inner(
    ctx: &egui::Context,
    events: Vec<egui::Event>,
    mut draw: impl FnMut(&mut egui::Ui),
) -> Vec<egui::epaint::ClippedShape> {
    let out = ctx.run_ui(raw_input(events), |ui| {
        egui::CentralPanel::default().show(ui, |ui| draw(ui));
    });
    let shapes = out.shapes.clone();
    out.drop_without_applying_deltas();
    shapes
}

fn ffmetadata_result(text: &str) -> Value {
    json!({"ffmetadata": text, "sha256": sha256_hex(text.as_bytes())})
}

#[test]
fn catalog_schema_and_result_validation_cover_error_and_success_paths() {
    assert!(credential_issuance("access.credentials.issue"));
    assert!(credential_issuance("access.tokens.issue"));
    assert!(!credential_issuance("media.probe"));
    assert!(!in_workspace("access.credentials.issue", false));
    assert!(!in_workspace("access.replay_scope.create", false));
    assert!(in_workspace("access.credentials.issue", true));
    assert!(in_workspace("access.replay_scope.create", true));
    assert!(in_workspace("media.probe", false));

    let entry = json!({"id": "media.probe", "label": "Probe"});
    assert_eq!(required_text(&entry, "id").unwrap(), "media.probe");
    assert!(expect_err(required_text(&entry, "missing")).contains("missing"));
    assert!(expect_err(required_text(&json!({"id": 7}), "id")).contains("id"));

    let mut ws = CommandWorkspace::default();
    assert!(expect_err(ws.accept_catalog(json!({}))).contains("Expected a command catalog"));
    assert!(
        expect_err(ws.accept_catalog(json!({"commands": [{"label": "No Id"}]}))).contains("id")
    );
    assert!(
        expect_err(ws.accept_catalog(json!({"commands": [{"id": "media.probe"}]})))
            .contains("label")
    );
    ws.accept_catalog(json!({
        "commands": [
            {"id": "z.cmd", "label": "Zeta"},
            {"id": "access.credentials.issue", "label": "Issue"},
            {"id": "access.replay_scope.create", "label": "Scope"},
            {"id": "a.cmd", "label": "Alpha"}
        ]
    }))
    .unwrap();
    let ids: Vec<&str> = ws.catalog.iter().map(|r| r.id.as_str()).collect();
    assert_eq!(ids, vec!["a.cmd", "z.cmd"]);

    // Schema error and mismatch branches.
    assert!(!expect_err(ws.accept_schema(json!({"invalid": true}))).is_empty());
    let probe = commands::descriptor("media.probe").unwrap();
    assert!(expect_err(ws.accept_schema(json!(probe))).contains("does not match"));
    ws.selected = Some("access.credentials.issue".into());
    let issue = commands::descriptor("access.credentials.issue").unwrap();
    assert!(expect_err(ws.accept_schema(json!(issue))).contains("does not match"));
    ws.selected = Some("media.probe".into());
    ws.accept_schema(json!(probe)).unwrap();
    assert!(ws.descriptor.is_some() && !ws.schema_text.is_empty());

    // accept_result: plain, valid inline doc, invalid inline doc.
    let plain_req = Request::query("media.probe", json!({}));
    ws.accept_result(&plain_req, json!({"ok": true}), Some("rcpt-1"));
    assert!(ws.document.is_none() && ws.document_notice.is_none());
    assert!(ws.result.contains("rcpt-1"));

    let chap_req = Request::query("chapters.export", json!({}));
    let valid_doc = ffmetadata_result(";FFMETADATA1\n[CHAPTER]\ntitle=Intro\n");
    ws.accept_result(&chap_req, valid_doc, None);
    assert!(ws.document.is_some() && ws.document_notice.is_none());

    ws.accept_result(&chap_req, json!({"ffmetadata": "x", "sha256": "bad"}), None);
    assert!(ws.document.is_none() && ws.document_notice.is_some());

    // clear_selection resets all workspace state.
    ws.project_id = VALID_PROJECT.into();
    ws.revision = "9".into();
    ws.clear_selection();
    assert!(ws.selected.is_none() && ws.descriptor.is_none() && ws.params == "{}");
    assert!(ws.project_id.is_empty() && ws.revision.is_empty() && ws.result.is_empty());
    assert!(ws.document.is_none() && ws.document_notice.is_none());
}

#[test]
fn accept_credential_result_and_save_slot_cover_every_branch() {
    let mut ws = CommandWorkspace::default();
    let id = "req-1";
    let token_id = "b".repeat(64);
    let err = |code: &str, msg: &str| {
        let mut r = Response::error(id, DomainError::new(code, msg));
        r.request_id = id.into();
        r
    };

    let mut expect_cred = |resp, needle: &str| {
        let msg = expect_err(ws.accept_credential_result(id, resp));
        assert!(msg.contains(needle), "expected {needle:?} in {msg:?}");
    };
    expect_cred(Err("boom".into()), "confirmed");
    let mut wrong_id = Response::success("other", json!({"file": "/x", "token_id": token_id}));
    expect_cred(Ok(wrong_id.clone()), "confirmed");
    wrong_id.request_id = id.into();
    wrong_id.receipt_id = Some("rcpt".into());
    expect_cred(Ok(wrong_id), "confirmed");
    expect_cred(Ok(err("CANCELLED", "raw")), "cancelled");
    expect_cred(Ok(err("OUTPUT_COLLISION", "raw")), "already exists");
    expect_cred(Ok(err("PERMISSION_DENIED", "raw")), "native owner");
    expect_cred(
        Ok(err(
            "CREDENTIAL_DELIVERY_FAILED",
            "Token file publication failed; the issued token was revoked",
        )),
        "revoked",
    );
    expect_cred(
        Ok(err("CREDENTIAL_DELIVERY_FAILED", "other")),
        "Revocation could not be confirmed",
    );
    expect_cred(Ok(err("SOMETHING_ELSE", "raw")), "confirmed");

    let no_result = Response {
        request_id: id.into(),
        ok: true,
        result: None,
        error: None,
        receipt_id: None,
    };
    expect_cred(Ok(no_result), "confirmed");
    for (file, tok) in [("", token_id.as_str()), ("/f", "ABC")] {
        expect_cred(
            Ok(Response::success(
                id,
                json!({"file": file, "token_id": tok}),
            )),
            "confirmed",
        );
    }
    expect_cred(
        Ok(Response::success(
            id,
            json!({"file": "/f", "token_id": "A".repeat(64)}),
        )),
        "confirmed",
    );

    ws.accept_credential_result(
        id,
        Ok(Response::success(
            id,
            json!({"file": "/safe/token", "token_id": token_id, "secret": "hidden"}),
        )),
    )
    .unwrap();
    assert!(ws.result.contains("/safe/token") && !ws.result.contains("hidden"));

    // Save slot lifecycle: empty, pending, Ok, Err.
    assert!(!ws.saving());
    ws.receive_save();
    let slot = Arc::new(Mutex::new(None));
    ws.pending_save = Some(slot.clone());
    assert!(ws.saving());
    ws.receive_save();
    assert!(ws.saving());
    *slot.lock().unwrap() = Some(Ok("/tmp/out.txt".into()));
    ws.receive_save();
    assert!(!ws.saving());
    assert_eq!(
        ws.document_notice.as_deref(),
        Some("Saved verified file to /tmp/out.txt")
    );

    let err_slot = Arc::new(Mutex::new(Some(Err("disk full".into()))));
    ws.pending_save = Some(err_slot);
    ws.receive_save();
    assert!(!ws.saving());
    assert_eq!(ws.document_notice.as_deref(), Some("disk full"));
}

#[test]
fn picker_and_editor_render_filter_selection_and_context_rules() {
    let ctx = egui::Context::default();
    ctx.all_styles_mut(|s| s.animation_time = 0.0);
    let mut ws = CommandWorkspace {
        catalog: vec![
            CommandRow {
                id: "media.probe".into(),
                label: "Probe Media".into(),
            },
            CommandRow {
                id: "bins.add".into(),
                label: "Add Bin".into(),
            },
        ],
        filter: "add bin".into(),
        ..Default::default()
    };

    // Filter matches label case-insensitively and skips non-matching row.
    let shapes = run_inner(&ctx, vec![], |ui| {
        let _ = ws.command_picker(ui);
    });
    assert!(find(&shapes, "Add Bin (bins.add)", false).is_some());
    assert!(find(&shapes, "Probe Media (media.probe)", false).is_none());

    // Clicking unselected row selects it.
    let pos = find(&shapes, "Add Bin (bins.add)", false).unwrap();
    let mut chosen = None;
    let _ = run_inner(&ctx, click_events(pos), |ui| {
        chosen = ws.command_picker(ui);
    });
    assert_eq!(chosen.as_deref(), Some("bins.add"));

    // Already selected with descriptor=None still emits Some; with descriptor=Some emits None.
    ws.selected = Some("bins.add".into());
    let mut rechosen = None;
    let _ = run_inner(&ctx, click_events(pos), |ui| {
        rechosen = ws.command_picker(ui);
    });
    assert_eq!(rechosen.as_deref(), Some("bins.add"));

    ws.descriptor = Some(commands::descriptor("bins.add").unwrap());
    let mut suppressed = Some("stale".into());
    let _ = run_inner(&ctx, click_events(pos), |ui| {
        suppressed = ws.command_picker(ui);
    });
    assert!(suppressed.is_none());

    // Editor with no descriptor returns false.
    let mut empty = CommandWorkspace::default();
    let mut clicked = true;
    let _ = run_inner(&ctx, vec![], |ui| {
        clicked = empty.editor(ui);
    });
    assert!(!clicked);

    // Editor renders Forbidden, RequiredRead, and RequiredWrite context controls.
    let mut write_desc = commands::descriptor("bins.add").unwrap();
    write_desc.project_context = ProjectContextRule::RequiredWrite;
    ws.descriptor = Some(write_desc);
    ws.schema_text = "{\"type\":\"object\"}".into();
    let shapes = run_inner(&ctx, vec![], |ui| {
        let _ = ws.editor(ui);
    });
    assert!(find(&shapes, "Project ID", false).is_some());
    assert!(find(&shapes, "Expected project revision", false).is_some());
    if let Some(hdr) = find(&shapes, "Parameter schema", false) {
        let _ = run_inner(&ctx, click_events(hdr), |ui| {
            let _ = ws.editor(ui);
        });
    }
    let shapes = run_inner(&ctx, vec![], |ui| {
        let _ = ws.editor(ui);
    });
    let review_pos = find(&shapes, "Review request", true).unwrap();
    let mut review_clicked = false;
    let _ = run_inner(&ctx, click_events(review_pos), |ui| {
        review_clicked = ws.editor(ui);
    });
    assert!(review_clicked);

    let mut read_desc = commands::descriptor("media.probe").unwrap();
    read_desc.project_context = ProjectContextRule::RequiredRead;
    ws.descriptor = Some(read_desc);
    let shapes = run_inner(&ctx, vec![], |ui| {
        let _ = ws.editor(ui);
    });
    assert!(find(&shapes, "Project ID", false).is_some());
    assert!(find(&shapes, "Expected project revision", false).is_none());
}

#[test]
fn wiz_app_command_workspace_ui_and_lifecycle_branches() {
    let (ctx, port, mut app) = boot(false);

    // open_commands blocked when waiting.
    app.waiting = true;
    app.open_commands(&ctx);
    assert!(!app.command_workspace.open);
    app.waiting = false;

    // close_commands refreshes assets when not in projects mode.
    app.open_commands(&ctx);
    port.complete(
        "commands.list",
        json!({"commands": [commands::descriptor("media.probe").unwrap().catalog_entry()]}),
    );
    app.receive(&ctx);
    assert!(app.can_close_commands());
    app.close_commands(&ctx);
    assert!(!app.command_workspace.open);
    assert!(port.drain_sent() >= 1);
    app.pending = None;
    app.waiting = false;

    // review_command errors: no descriptor and descriptor version mismatch.
    assert!(expect_err(app.review_command()).contains("Select a command"));
    app.open_commands(&ctx);
    let mut bad_desc = commands::descriptor("media.probe").unwrap();
    bad_desc.version = bad_desc.version.saturating_add(9);
    port.complete(
        "commands.list",
        json!({"commands": [bad_desc.catalog_entry()]}),
    );
    app.receive(&ctx);
    app.command_workspace.selected = Some("media.probe".into());
    app.command_workspace.descriptor = Some(bad_desc);
    app.command_workspace.params = "{}".into();
    assert!(expect_err(app.review_command()).contains("different request versions"));

    // submit_command ignores disallowed command when native_owner_access=false.
    let scope_req = Request::query("access.replay_scope.create", json!({}));
    app.command_workspace.review = Some(Review {
        request: scope_req,
        text: "{}".into(),
        durable: false,
    });
    app.submit_command(&ctx);
    assert!(app.command_workspace.review.is_none());
    assert!(port.sent.lock().unwrap().is_empty());

    // UI: error banner, picker selection, invalid JSON review error, result panel + save button.
    app.command_workspace.selected = None;
    app.command_workspace.descriptor = None;
    app.error = Some("visible error".into());
    let shapes = run_ws(&ctx, vec![], &mut app);
    assert!(find(&shapes, "visible error", false).is_some());
    assert!(click_ws(&ctx, &mut app, "media.probe", false));
    port.complete(
        "commands.schema",
        json!(commands::descriptor("media.probe").unwrap()),
    );
    app.receive(&ctx);

    app.command_workspace.params = "{bad json".into();
    assert!(click_ws(&ctx, &mut app, "Review request", true));
    assert!(app.error.is_some());

    // Review valid request -> UI shows Send reviewed request + Back to parameters.
    app.command_workspace.params = json!({"path": "/fixture/clip.mkv"}).to_string();
    app.command_workspace.descriptor = Some(commands::descriptor("media.probe").unwrap());
    assert!(app.review_command().is_ok());
    assert!(click_ws(&ctx, &mut app, "Back to parameters", true));
    assert!(app.command_workspace.review.is_none());

    // Review again and submit via UI button.
    assert!(app.review_command().is_ok());
    assert!(click_ws(&ctx, &mut app, "Send reviewed request", true));
    let req = port.complete("media.probe", json!({"format": "mp4"}));
    app.receive(&ctx);
    assert!(app.command_workspace.result.contains("mp4"));

    // Result actions: copy + save verified file.
    let chap_req = Request::query("chapters.export", json!({}));
    app.command_workspace
        .accept_result(&chap_req, ffmetadata_result(";FFMETADATA1\n"), None);
    *port.save_result.lock().unwrap() = Some(Ok("/saved/chapters.ffmetadata".into()));
    assert!(click_ws(&ctx, &mut app, "Copy result JSON", true));
    assert!(click_ws(&ctx, &mut app, "Save verified file", false));
    assert_eq!(*port.save_calls.lock().unwrap(), 1);
    app.command_workspace.receive_save();
    let shapes = run_ws(&ctx, vec![], &mut app);
    assert!(
        find(
            &shapes,
            "Saved verified file to /saved/chapters.ffmetadata",
            false
        )
        .is_some()
    );

    // Credential review label in UI.
    app.command_workspace.native_owner_access = true;
    app.command_workspace.review = Some(Review {
        request: Request::query("access.credentials.issue", json!({})),
        text: "{}".into(),
        durable: false,
    });
    let shapes = run_ws(&ctx, vec![], &mut app);
    assert!(find(&shapes, "Choose private credential file", false).is_some());
    app.command_workspace.review = None;

    // Pending retry button in UI + spinner state when waiting.
    app.pending = Some(super::super::Pending {
        request: req,
        action: Action::CommandOutput,
    });
    assert!(click_ws(&ctx, &mut app, "Retry captured request", true));
    let _ = port.drain_sent();
    app.waiting = true;
    let _ = run_ws(&ctx, vec![], &mut app);
    app.waiting = false;
}
