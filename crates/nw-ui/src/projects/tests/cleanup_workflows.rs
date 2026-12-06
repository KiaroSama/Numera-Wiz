//! Cleanup review guards and folder intake workflows.
use super::*;

const MUTATION_RECEIPT: &str = "70000000-0000-4000-8000-000000000060";

fn reviewed_cleanup() -> (WizApp, Arc<MockJsonClient>, egui::Context) {
    let (mut app, port, ctx) = boot();
    let source = json!({"id":"asset","display_name":"Fixture","bytes":"0","stream_count":0});
    app.plan = Some(Arc::new(serde_json::from_value(json!({"schema_version":1,"required_rights":null,"rights_redacted":false,
        "id":"reviewed","hash":"00","source":source,"source_sha256":"00","ffmpeg":{"file_name":"ffmpeg","bytes":"0","sha256":"00"},"ffprobe":{"file_name":"ffprobe","bytes":"0","sha256":"00"},
        "source_path":null,"output_name":"out","output_path":null,"resolution":{"action":"copy_unchanged","streams":[],"outcomes":[],"reasons":[],"warnings":[],"preservation":Preservation::default()},"argv_template":null,
        "created_at":"0","expires_at":"999","verification_scope":"Controller only","policy_revision":0,"effective_actions":["submit"]})).unwrap()));
    let asset = fixture_asset();
    app.selected = Some(asset.id.clone());
    app.asset_detail = Some(Arc::new(asset.clone()));
    app.output_needed = true;
    app.batch_select(&AssetSummary::from(&asset), true);
    app.receive_batch(Action::BatchPlan(1), json!({"schema_version":1,"id":"batch","hash":"00","created_at":"0","expires_at":"999","failure_policy":"reject_all","unresolved_policy":"reject","unresolved":[],"items":[]})).unwrap();
    app.scope = Some(scope());
    (app, port, ctx)
}

fn exercise_cleanup_actions(app: &mut WizApp, ctx: &egui::Context) {
    app.run_reviewed(ctx);
    app.run_reviewed_batch(ctx);
    app.query("streams.clean", json!({}), Action::Plan(0), ctx);
    app.mutate(
        "assets.register",
        json!({"path":"/must-not-register"}),
        Action::Register,
        ctx,
    );
    app.schedule_output(ctx);
    app.schedule_batch(ctx);
    app.choose_media(ctx);
}

pub(super) fn cleanup_guards() {
    same_pass_text_focus_blocks_shortcut();
    let (mut app, port, ctx) = reviewed_cleanup();
    assert!(app.intake_allowed(&ctx));
    app.batch.open = true;
    assert!(!app.intake_allowed(&ctx));
    app.choose_media(&ctx);
    assert!(app.request_idle() && port.empty());
    app.batch.open = false;
    assert!(app.intake_allowed(&ctx));
    app.projects.active = true;
    app.run_reviewed(&ctx);
    app.run_reviewed_batch(&ctx);
    app.query("streams.clean", json!({}), Action::Plan(0), &ctx);
    app.mutate(
        "assets.register",
        json!({"path":"/must-not-register"}),
        Action::Register,
        &ctx,
    );
    app.schedule_output(&ctx);
    app.schedule_batch(&ctx);
    app.choose_media(&ctx);
    assert!(
        port.empty(),
        "Hidden Cleanup actions cannot steal the project slot"
    );
    app.projects.active = false;
    let mut text = String::new();
    text_frame(&ctx, &mut text, Vec::new(), true);
    text_frame(&ctx, &mut text, Vec::new(), false);
    assert!(ctx.egui_wants_keyboard_input());
    assert!(
        ctx.text_edit_focused(),
        "The fixture must focus a rendered TextEdit, not an arbitrary ID"
    );
    app.run_reviewed(&ctx);
    app.run_reviewed_batch(&ctx);
    app.query("streams.clean", json!({}), Action::Plan(0), &ctx);
    app.schedule_output(&ctx);
    app.schedule_batch(&ctx);
    app.choose_media(&ctx);
    assert!(
        port.empty(),
        "Text/IME focus suppresses actual review and submit paths"
    );
    text_frame(
        &ctx,
        &mut text,
        vec![egui::Event::Ime(egui::ImeEvent::Preedit {
            text: "かな".into(),
            active_range_chars: Some(0..2),
        })],
        false,
    );
    assert_eq!(
        text, "かな",
        "The genuine TextEdit must process its IME preedit"
    );
    assert!(ctx.text_edit_focused());
    exercise_cleanup_actions(&mut app, &ctx);
    assert!(
        port.empty(),
        "Active text composition must not submit or schedule Cleanup work"
    );
    text_frame(
        &ctx,
        &mut text,
        vec![egui::Event::Ime(egui::ImeEvent::Commit("仮名".into()))],
        false,
    );
    assert_eq!(text, "仮名", "Commit must replace the actual composition");
    assert!(ctx.text_edit_focused());
    exercise_cleanup_actions(&mut app, &ctx);
    assert!(
        port.empty(),
        "Committed text still owns focus until it is transferred"
    );

    let (mut app, port, ctx) = reviewed_cleanup();
    app.choose_media(&ctx);
    let reply = port.intake.lock().unwrap().take().unwrap();
    text_frame(&ctx, &mut text, Vec::new(), true);
    text_frame(&ctx, &mut text, Vec::new(), false);
    assert!(ctx.text_edit_focused());

    let upload = json!({"upload_id": "10000000-0000-4000-8000-000000000004"});
    reply(Ok(Response::success("intake", upload.clone())));
    app.receive(&ctx);
    let (registration, reply) = port.pop();
    let mut accepted = Response::success(&registration.request_id, fixture_asset());
    accepted.receipt_id = Some(MUTATION_RECEIPT.into());
    reply(Ok(accepted));
    assert_eq!(registration.command.id, "assets.register");
    assert_eq!(registration.params, upload);
    assert_eq!(
        registration.idempotency_key.as_deref(),
        Some(registration.request_id.as_str())
    );
    assert_eq!(registration.replay_scope, app.scope);
    app.receive(&ctx);
    assert!(app.request_idle());

    *app.inbox.lock().unwrap() = Some(crate::Received {
        request_id: None,
        action: Action::Intake,
        response: Ok(Response::success("intake", upload)),
    });
    app.receive(&ctx);
    app.mutate(
        "assets.register",
        json!({"path":"/must-not-register"}),
        Action::Register,
        &ctx,
    );
    assert!(
        port.empty(),
        "An inactive intake or fresh registration under text focus cannot dispatch"
    );
}

pub(super) fn standalone_disposition_review() {
    use nw_domain::{
        dispositions::Patch,
        mux::{Stream, StreamKind},
    };

    let (mut app, port, ctx) = boot();
    let mut asset = fixture_asset();
    asset.probe.streams.push(Stream {
        index: 2,
        kind: StreamKind::Audio,
        codec: "aac".into(),
        tags: Default::default(),
        dispositions: ["original".into()].into(),
    });
    asset.probe.streams.push(Stream {
        index: 3,
        kind: StreamKind::Subtitle,
        codec: "subrip".into(),
        tags: Default::default(),
        dispositions: ["forced".into()].into(),
    });
    app.selected = Some(asset.id.clone());
    app.asset_detail = Some(Arc::new(asset.clone()));
    app.output = "/fixture/reviewed-disposition.mkv".into();

    app.review_disposition(&ctx);
    assert!(port.empty());

    let mut patch = Patch {
        stream: 2,
        add: Vec::new(),
        remove: Vec::new(),
        clear_all: false,
        exclusive_default: false,
    };
    app.intent.disposition_patches = vec![patch.clone()];
    app.review_disposition(&ctx);
    assert!(port.empty());

    patch.add = vec!["dub".into()];
    patch.remove = vec!["original".into()];
    patch.exclusive_default = true;
    app.intent.disposition_patches = vec![patch.clone(), patch.clone()];
    app.review_disposition(&ctx);
    assert!(port.empty());

    app.intent.disposition_patches.pop();
    app.intent.disposition_patches[0]
        .remove
        .push("default".into());
    app.review_disposition(&ctx);
    assert!(port.empty());

    app.intent.disposition_patches = vec![patch.clone()];
    app.intent.disposition_patches[0].stream = 7;
    app.review_disposition(&ctx);
    assert!(
        port.empty(),
        "A timed video cannot be the disposition target"
    );

    app.intent.disposition_patches = vec![patch.clone()];
    app.selected = Some("another-asset".into());
    app.review_disposition(&ctx);
    assert!(
        port.empty(),
        "The retained detail must match current selection"
    );

    app.selected = Some(asset.id.clone());
    let output = std::mem::take(&mut app.output);
    app.review_disposition(&ctx);
    assert!(port.empty());
    app.output.clone_from(&output);

    let (mut reviewed, _, _) = reviewed_cleanup();
    let plan = serde_json::to_value(reviewed.plan.take().unwrap().as_ref()).unwrap();
    app.review_disposition(&ctx);
    let (request, reply) = port.pop();
    assert_eq!(request.command.id, "disposition.patch");
    assert_eq!(
        request.params,
        json!({"asset_id":asset.id,"output":output,"patch":{
            "stream":2,"add":["dub"],"remove":["original"],"clear_all":false,"exclusive_default":true
        }})
    );
    assert!(request.project.is_none());
    assert!(request.replay_scope.is_none() && request.idempotency_key.is_none());
    assert_eq!(
        app.pending.as_ref().unwrap().action,
        Action::Plan(app.generation)
    );
    app.review_disposition(&ctx);
    assert!(port.empty(), "An in-flight review must not duplicate");

    app.changed();
    reply(Ok(Response::success(&request.request_id, plan.clone())));
    app.receive(&ctx);
    assert!(app.plan.is_none() && app.request_idle());

    app.review_disposition(&ctx);
    let next = port.complete(plan);
    assert_eq!(next.params, request.params);
    app.receive(&ctx);
    assert!(app.plan.is_some() && port.empty());

    let subtitle_patch = Patch {
        stream: 3,
        add: Vec::new(),
        remove: Vec::new(),
        clear_all: true,
        exclusive_default: false,
    };
    app.intent.disposition_patches = vec![subtitle_patch.clone()];
    app.review_disposition(&ctx);
    let (subtitle_request, reply) = port.pop();
    assert_eq!(subtitle_request.command.id, "disposition.patch");
    assert_eq!(subtitle_request.params["patch"], json!(subtitle_patch));
    reply(Ok(Response::error(
        &subtitle_request.request_id,
        nw_domain::DomainError::new("PERMISSION_DENIED", "Fixture retained the owner decision"),
    )));
    app.receive(&ctx);
    assert!(app.plan.is_none() && app.request_idle());

    app.intent.disposition_patches = vec![patch, subtitle_patch];
    app.review_cleanup(&ctx);
    let (combined, _) = port.pop();
    assert_eq!(combined.command.id, "streams.clean");
    assert_eq!(
        combined.params["intent"]["disposition_patches"],
        json!(app.intent.disposition_patches)
    );
}

fn review_button_frame(
    app: &mut WizApp,
    ctx: &egui::Context,
    events: Vec<egui::Event>,
    focus: bool,
) -> (egui::Rect, bool) {
    let mut rect = egui::Rect::NOTHING;
    let mut clicked = false;
    widget_frame(ctx, events, |ui| {
        let button = ui.button("Run reviewed fixture");
        rect = button.rect;
        if focus {
            button.request_focus();
        }
        if button.clicked() {
            clicked = true;
            app.run_reviewed(ui.ctx());
        }
    });
    (rect, clicked)
}

fn activate_review_button(app: &mut WizApp, ctx: &egui::Context, rect: egui::Rect, pointer: bool) {
    let clicked = if pointer {
        let pos = rect.center();
        let events = |pressed| {
            vec![
                egui::Event::PointerMoved(pos),
                egui::Event::PointerButton {
                    pos,
                    button: egui::PointerButton::Primary,
                    pressed,
                    modifiers: egui::Modifiers::NONE,
                },
            ]
        };
        let (_, down) = review_button_frame(app, ctx, events(true), false);
        assert!(!down, "A press alone must not activate the normal button");
        review_button_frame(app, ctx, events(false), false).1
    } else {
        review_button_frame(app, ctx, key_events(egui::Key::Space), false).1
    };
    assert!(
        clicked,
        "Real egui button input must activate before checking dispatch"
    );
}

pub(super) fn focused_button_actions() {
    for pointer in [false, true] {
        let (mut app, port, ctx) = reviewed_cleanup();
        review_button_frame(&mut app, &ctx, Vec::new(), true);
        let (rect, _) = review_button_frame(&mut app, &ctx, Vec::new(), false);
        assert!(
            ctx.egui_wants_keyboard_input(),
            "A focused normal button wants keyboard input too"
        );
        assert!(!ctx.text_edit_focused());
        assert!(app.request_idle());
        app.projects.active = true;
        activate_review_button(&mut app, &ctx, rect, pointer);
        exercise_cleanup_actions(&mut app, &ctx);
        assert!(
            port.empty() && app.request_idle(),
            "Button focus cannot bypass Projects mode"
        );
        app.projects.active = false;
        activate_review_button(&mut app, &ctx, rect, pointer);
        let (request, reply) = port.pop();
        assert_eq!(request.command.id, "jobs.submit");
        assert_eq!(
            request.params,
            json!({"plan_id":"reviewed","plan_hash":"00"})
        );
        assert!(request.project.is_none());
        assert_eq!(request.replay_scope.as_deref(), Some(scope().as_str()));
        assert_eq!(
            request.idempotency_key.as_deref(),
            Some(request.request_id.as_str())
        );
        assert!(
            port.empty(),
            "One input activation must send exactly one canonical request"
        );
        let captured = serde_json::to_vec(&request).unwrap();
        reply(Err(
            "Unknown acceptance after focused button activation".into()
        ));
        app.receive(&ctx);
        assert!(!app.waiting && app.pending.is_some());
        activate_review_button(&mut app, &ctx, rect, pointer);
        exercise_cleanup_actions(&mut app, &ctx);
        assert!(
            port.empty(),
            "A focused button cannot replace unresolved Pending"
        );
        assert_eq!(
            serde_json::to_vec(&app.pending.as_ref().unwrap().request).unwrap(),
            captured
        );
        app.retry_pending(&ctx);
        let (retry, _) = port.pop();
        assert_eq!(serde_json::to_vec(&retry).unwrap(), captured);
        assert!(port.empty());
    }
}

fn cleanup_shortcut_events() -> Vec<egui::Event> {
    [true, false]
        .into_iter()
        .map(|pressed| egui::Event::Key {
            key: egui::Key::Enter,
            physical_key: None,
            pressed,
            repeat: false,
            modifiers: egui::Modifiers::COMMAND,
        })
        .collect()
}

fn cleanup_run_shortcut(app: &mut WizApp, ctx: &egui::Context) {
    widget_frame(ctx, cleanup_shortcut_events(), |ui| {
        app.consume_cleanup_shortcuts(ui.ctx(), false);
    });
}

fn same_pass_text_focus_blocks_shortcut() {
    let (mut app, port, ctx) = reviewed_cleanup();
    let original_plan = app.plan.clone().unwrap();
    let mut input = String::new();
    widget_frame(&ctx, cleanup_shortcut_events(), |ui| {
        let text_was_focused = ui.ctx().text_edit_focused();
        assert!(!text_was_focused);
        ui.text_edit_singleline(&mut input).request_focus();
        assert!(ui.ctx().text_edit_focused());
        app.consume_cleanup_shortcuts(ui.ctx(), text_was_focused);
    });
    assert_eq!(
        app.status,
        "Finish editing the text field before using Cleanup shortcuts."
    );
    assert!(port.empty() && app.request_idle());
    assert!(Arc::ptr_eq(app.plan.as_ref().unwrap(), &original_plan));
}

pub(super) fn malformed_submit_retries_the_exact_plan() {
    let (mut app, port, ctx) = reviewed_cleanup();
    let reviewed = app.plan.clone().unwrap();
    app.batch.open = true;
    cleanup_run_shortcut(&mut app, &ctx);
    let accepted = json!({"job_id":ACCEPTED_JOB,"state":"queued"});
    let mut intent = None;
    for (result, receipt, error) in [
        (json!({}), Some(JOB_RECEIPT), false),
        (
            json!({"job_id":42,"state":"queued"}),
            Some(JOB_RECEIPT),
            false,
        ),
        (
            json!({"job_id":" ","state":"queued"}),
            Some(JOB_RECEIPT),
            false,
        ),
        (
            json!({"job_id":ACCEPTED_JOB,"state":"running"}),
            Some(JOB_RECEIPT),
            false,
        ),
        (accepted.clone(), None, false),
        (accepted.clone(), Some(" "), false),
        (accepted.clone(), Some(JOB_RECEIPT), true),
    ] {
        let request = job_acknowledgement(&port, result, receipt, error);
        assert_eq!(request.command.id, "jobs.submit");
        assert_eq!(
            request.params,
            json!({"plan_id":"reviewed","plan_hash":"00"})
        );
        let captured = serde_json::to_vec(&request).unwrap();
        assert_eq!(
            intent.get_or_insert_with(|| captured.clone()).as_slice(),
            captured.as_slice()
        );
        app.receive(&ctx);
        assert!(
            app.error
                .as_deref()
                .unwrap()
                .starts_with("Invalid owner response")
        );
        assert!(app.status.contains("Job acceptance is unconfirmed"));
        assert!(Arc::ptr_eq(app.plan.as_ref().unwrap(), &reviewed));
        assert!(!app.waiting && port.empty());
        let pending = app.pending.as_ref().unwrap();
        assert!(pending.request.idempotency_key.is_some());
        assert_eq!(serde_json::to_vec(&pending.request).unwrap(), captured);
        cleanup_run_shortcut(&mut app, &ctx);
        assert!(
            port.empty(),
            "A shortcut cannot replace the unresolved request"
        );
        app.retry_pending(&ctx);
    }
    let request = job_acknowledgement(&port, accepted, Some(JOB_RECEIPT), false);
    assert_eq!(serde_json::to_vec(&request).unwrap(), intent.unwrap());
    app.receive(&ctx);
    assert!(app.plan.is_none() && app.error.is_none());
    assert_eq!(app.status, format!("Job accepted: {ACCEPTED_JOB}"));
    assert_eq!(
        port.complete(inventory("jobs.summary.v1", json!([])))
            .command
            .id,
        "jobs.list"
    );
    app.receive(&ctx);
    cleanup_run_shortcut(&mut app, &ctx);
    assert!(
        app.batch.open && port.empty(),
        "The remaining batch must use its own control"
    );
    app.run_reviewed_batch(&ctx);
    assert_eq!(port.pop().0.command.id, "batches.submit");
    assert!(port.empty());
}

fn folder_frame(app: &mut WizApp, ctx: &egui::Context, events: Vec<egui::Event>) {
    widget_frame(ctx, events, |ui| app.folder_window(ui.ctx()));
}

pub(super) fn focused_folder_scan() {
    let (mut app, port, ctx) = boot();
    app.scope = Some(scope());
    app.folder.open = true;
    folder_frame(&mut app, &ctx, Vec::new());
    let path_id = egui::Id::unique("folder-intake-path");
    assert!(
        egui::TextEdit::load_state(&ctx, path_id).is_some(),
        "Focus must target the real rendered folder path"
    );
    ctx.memory_mut(|memory| memory.request_focus(path_id));
    let path = "/controller-fixture/authorized-folder";
    folder_frame(&mut app, &ctx, vec![egui::Event::Text(path.into())]);
    assert!(ctx.text_edit_focused());
    for _ in 0..4 {
        folder_frame(&mut app, &ctx, key_events(egui::Key::Tab));
        folder_frame(&mut app, &ctx, Vec::new());
    }
    assert!(ctx.egui_wants_keyboard_input());
    assert!(
        !ctx.text_edit_focused(),
        "Four real Tab events must leave the path/exclusions TextEdits"
    );
    assert!(app.request_idle() && port.empty());
    folder_frame(&mut app, &ctx, key_events(egui::Key::Space));
    let (request, reply) = port.pop();
    assert_eq!(
        request.command.id, "assets.register_folder",
        "The actual focused Scan control must dispatch"
    );
    assert_eq!(request.params["path"], path);
    assert!(request.project.is_none());
    assert_eq!(request.replay_scope.as_deref(), Some(scope().as_str()));
    assert_eq!(
        request.idempotency_key.as_deref(),
        Some(request.request_id.as_str())
    );
    assert!(port.empty());
    folder_frame(&mut app, &ctx, Vec::new());
    assert!(
        port.empty(),
        "A repeated frame must not duplicate an in-flight Scan"
    );
    reply(Ok(Response::error(
        &request.request_id,
        nw_domain::DomainError::new(
            "PERMISSION_DENIED",
            "Fixture response; no filesystem scan runs",
        ),
    )));
    app.receive(&ctx);
    assert!(app.request_idle());
    folder_frame(&mut app, &ctx, Vec::new());
    folder_frame(&mut app, &ctx, Vec::new());
    assert!(
        port.empty(),
        "Restored Scan focus without new input must not resubmit"
    );
}

pub(super) fn folder_batch_review_and_submit() {
    let (mut app, port, ctx) = boot();
    app.scope = Some(scope());
    app.folder.open = true;
    let folder_hash = "ab".repeat(32);
    let source = "/controller-fixture/intake";
    let output = "/controller-fixture/export";
    let snapshot = json!({
        "schema_version":1,"id":"folder","hash":folder_hash,"created_at":"0","root":source,
        "input":{"path":source,"recursive":false,"exclude_relative":[],"companion_policy":"inventory"},
        "limits":nw_domain::ingest::FolderIntakeLimits::default(),"complete":true,
        "visited_entries":2,"visited_directories":1,"scan_error":null,
        "entries":[
            {"index":0,"relative_path":"example.mkv","kind":"media","outcome":"registered",
                "identity":null,"source_object":null,"asset_id":"asset","error":null},
            {"index":1,"relative_path":"notes.txt","kind":"companion","outcome":"companion_inventoried",
                "identity":null,"source_object":null,"asset_id":null,"error":null}
        ]
    });
    app.query(
        "assets.folder_inspect",
        json!({"id":"folder"}),
        Action::FolderInspect,
        &ctx,
    );
    port.complete(snapshot.clone());
    app.receive(&ctx);
    let snapshot = serde_json::from_value(snapshot).unwrap();
    app.review_folder_batch(
        &snapshot,
        output,
        nw_domain::batches::FolderOutputLayout::PreserveTree,
        false,
        &ctx,
    );
    let (review, reply) = port.pop();
    assert_eq!(review.command.id, "streams.clean.folder_batch_plan");
    assert_eq!(review.params["snapshot_id"], "folder");
    assert_eq!(review.params["snapshot_hash"], folder_hash);
    assert_eq!(review.params["output_root"], output);
    assert_eq!(review.params["output_layout"], "preserve_tree");
    assert_eq!(review.params["copy_companions"], false);
    assert!(review.replay_scope.is_none() && review.idempotency_key.is_none());
    assert!(port.empty(), "Folder review must not submit a batch");
    let plan_hash = "cd".repeat(32);
    reply(Ok(Response::success(
        &review.request_id,
        json!({
            "snapshot_id":"folder","snapshot_hash":folder_hash,
            "excluded":[{"index":1,"outcome":"companion_inventoried"}],
            "plan":{"schema_version":1,"id":"folder-plan","hash":plan_hash,"created_at":"0",
                "expires_at":"999","failure_policy":"reject_all","unresolved_policy":"reject",
                "unresolved":[],"items":[{
                    "index":0,"asset_id":"asset","source_sha256":"ab","source_bytes":"1",
                    "output_name":"media-01-example.mkv","output_path":format!("{output}/media-01-example.mkv"),
                    "plan":{"id":"child","hash":"cd"},"action":"copy_unchanged","error":null
                }]}
        }),
    )));
    app.receive(&ctx);
    assert!(app.batch.open && app.batch.is_folder_review() && !app.folder.open);
    app.batch_select(&AssetSummary::from(&fixture_asset()), true);
    assert!(app.batch.candidates.is_empty());
    assert!(port.empty(), "Opening the folder review must not submit");
    app.run_reviewed_batch(&ctx);
    let (submit, reply) = port.pop();
    assert_eq!(submit.command.id, "batches.submit");
    assert_eq!(
        submit.params,
        json!({"plan_id":"folder-plan","plan_hash":plan_hash})
    );
    assert_eq!(submit.replay_scope.as_deref(), Some(scope().as_str()));
    assert_eq!(
        submit.idempotency_key.as_deref(),
        Some(submit.request_id.as_str())
    );
    reply(Err("Unknown folder batch acknowledgement".into()));
    app.receive(&ctx);
    app.run_reviewed_batch(&ctx);
    assert!(port.empty());
    let wire = serde_json::to_vec(&submit).unwrap();
    for (result, receipt, contradictory) in [
        (json!({"accepted_jobs":1}), Some(MUTATION_RECEIPT), false),
        (json!({"batch_id":""}), Some(MUTATION_RECEIPT), false),
        (json!({"batch_id":"folder-batch"}), None, false),
        (
            json!({"batch_id":"folder-batch"}),
            Some("fixture-receipt"),
            false,
        ),
        (
            json!({"batch_id":"folder-batch"}),
            Some("A0000000-0000-4000-8000-000000000060"),
            false,
        ),
        (
            json!({"batch_id":"folder-batch"}),
            Some(MUTATION_RECEIPT),
            true,
        ),
    ] {
        app.retry_pending(&ctx);
        let (request, reply) = port.pop();
        assert_eq!(serde_json::to_vec(&request).unwrap(), wire);
        let mut incomplete = Response::success(&request.request_id, result);
        incomplete.receipt_id = receipt.map(str::to_owned);
        if contradictory {
            incomplete.error = Some(nw_domain::DomainError::new("OWNER_BUSY", "Owner is busy"));
        }
        reply(Ok(incomplete));
        app.receive(&ctx);
        assert!(!app.request_idle() && app.batch.is_folder_review());
        assert!(app.status.contains("Batch acceptance is unconfirmed"));
        app.run_reviewed_batch(&ctx);
        assert!(port.empty(), "Only the captured submission can be retried");
    }
    app.retry_pending(&ctx);
    let (retried, reply) = port.pop();
    assert_eq!(serde_json::to_vec(&retried).unwrap(), wire);
    let mut accepted = Response::success(&retried.request_id, json!({"batch_id":"folder-batch"}));
    accepted.receipt_id = Some(MUTATION_RECEIPT.into());
    reply(Ok(accepted));
    app.receive(&ctx);
    assert!(app.request_idle() && port.empty());
    assert!(app.status.contains("Batch accepted: folder-batch"));
    app.run_reviewed_batch(&ctx);
    assert!(
        port.empty(),
        "Accepted folder plan must not be submitted again"
    );
}
