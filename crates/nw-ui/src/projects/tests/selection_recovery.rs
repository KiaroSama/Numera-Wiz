//! Captured sequence, track, and clip selection across refreshed projections.
use super::*;

const OTHER_SEQUENCE: &str = "70000000-0000-4000-8000-000000000004";

const RESTORED_TICKET: &str = "80000000-0000-4000-8000-000000000003";

fn selected_sequence_created() -> (WizApp, Arc<MockJsonClient>, egui::Context) {
    let (mut app, port, ctx) = ready();
    app.scope = Some(scope());
    app.projects.forms.video_tracks = "Video".into();
    app.projects.forms.audio_tracks.clear();
    app.mutate_project(
        "sequences.create",
        app.projects.forms.sequence().unwrap(),
        &ctx,
    );
    let request = port.accept(
        json!({"project_id":PROJECT,"revision":"1","created":{"sequence_id":SELECT_SEQUENCE}}),
    );
    assert_eq!(
        request.project.unwrap().expected_revision.as_deref(),
        Some("0")
    );
    app.receive(&ctx);
    selected_prefix(
        &mut app,
        &port,
        &ctx,
        SELECT_TICKET,
        "1",
        &[SELECT_SEQUENCE],
        false,
    );
    selected_tracks(&mut app, &port, &ctx, SELECT_TICKET, "1", 0);
    port.complete(selected_page(SELECT_TICKET, "1", 0, 0, None));
    app.receive(&ctx);
    assert!(app.project_ready() && port.empty());
    (app, port, ctx)
}

pub(super) fn later_page_selection_keeps_exact_target() {
    let (mut app, port, ctx) = ready();
    app.scope = Some(scope());
    app.project_refresh(&ctx);
    selected_prefix(
        &mut app,
        &port,
        &ctx,
        SELECT_TICKET,
        "1",
        &[SELECT_SEQUENCE],
        false,
    );
    selected_tracks(&mut app, &port, &ctx, SELECT_TICKET, "1", 130);
    port.complete(selected_page(
        SELECT_TICKET,
        "1",
        0,
        128,
        Some("second-nonempty-page"),
    ));
    app.receive(&ctx);
    selected_detail(&mut app, &port, &ctx, SELECT_TICKET, "1", 0);
    assert_eq!(app.projects.handles[0].bindings.len(), 8);
    app.project_next_page(Phase::NextViewport, &ctx);
    let next = port.complete(selected_page(SELECT_TICKET, "1", 128, 2, None));
    assert_eq!(next.params["cursor"], "second-nonempty-page");
    app.receive(&ctx);
    let group = app.projects.group.as_ref().unwrap();
    assert_eq!(group.viewport.items.len(), 2);
    assert!(group.clip.is_none());
    // The same controller seam used by the clicked viewport row captures its ID.
    let selected = group.viewport.items[0].id.to_string();
    let mut view = group.view.clone();
    view.clip = Some(selected.clone());
    app.project_reselect(view, &ctx);
    assert_eq!(
        app.pending.as_ref().unwrap().request.params["replace_snapshot"],
        SELECT_TICKET
    );
    let reload = selected_prefix(
        &mut app,
        &port,
        &ctx,
        RELOAD_TICKET,
        "1",
        &[SELECT_SEQUENCE],
        false,
    );
    assert_eq!(reload.params["revision"], "1");
    selected_tracks(&mut app, &port, &ctx, RELOAD_TICKET, "1", 130);
    let viewport = port.complete(selected_page(
        RELOAD_TICKET,
        "1",
        0,
        128,
        Some("reloaded-second-page"),
    ));
    assert!(viewport.params.get("cursor").is_none());
    app.receive(&ctx);
    assert_eq!(
        app.projects.group.as_ref().unwrap().key.snapshot,
        SELECT_TICKET,
        "Do not publish partial replacement geometry"
    );
    let left = selected_clip_id(127);
    let right = selected_clip_id(129);
    let mut detail = selected_clip(RELOAD_TICKET, "1", 128);
    detail["adjacent_clips"] = json!({"left":left,"right":right});
    let request = port.complete(detail);
    assert_eq!(request.params["entity_id"], selected);
    assert_eq!(request.params["include_adjacent"], true);
    app.receive(&ctx);
    port.complete(projection(RELOAD_TICKET, "1", "entity", json!({
        "entity":{"id":SELECT_SOURCE,"kind":"source_binding","source_kind":"solid_color","rgba":[0.2,0.4,0.8,1],"duration":{"num":"4","den":"1"}}
    })));
    app.receive(&ctx);
    let group = app.projects.group.as_ref().unwrap().clone();
    assert_eq!(group.view.clip.as_deref(), Some(selected.as_str()));
    assert_eq!(
        group.clip.as_ref().unwrap().source_id.as_str(),
        SELECT_SOURCE
    );
    assert_eq!(
        group.clip.as_ref().unwrap().sequence_start,
        Rational::new(128, 25).unwrap()
    );
    assert!(
        !group
            .viewport
            .items
            .iter()
            .any(|clip| clip.id.as_str() == selected.as_str())
    );
    assert_eq!(group.viewport.items.len(), 128);
    assert!(
        !group
            .viewport
            .items
            .iter()
            .any(|clip| clip.id.as_str() == right.as_str())
    );
    assert_eq!(
        group.adjacent_edit_targets(),
        (Some(left.as_str()), Some(right.as_str()))
    );
    assert_eq!(app.projects.handles[0].bindings.len(), 8);
    assert!(group.bytes <= GROUP_BYTES);
    app.mutate_project("clips.move", json!({"clip_ids":[group.view.clip],"delta":{"num":"2","den":"1"},"collision":"reject","link_policy":"expand"}), &ctx);
    let (edit, reply) = port.pop();
    assert_eq!(edit.params["clip_ids"], json!([selected]));
    assert_eq!(
        edit.project.as_ref().unwrap().expected_revision.as_deref(),
        Some("1")
    );
    assert_eq!(
        edit.idempotency_key.as_deref(),
        Some(edit.request_id.as_str())
    );
    let captured = serde_json::to_value(&edit).unwrap();
    reply(Err("Unknown selection edit acceptance".into()));
    app.receive(&ctx);
    assert_eq!(
        serde_json::to_value(&app.pending.as_ref().unwrap().request).unwrap(),
        captured
    );
    assert!(port.empty());
}

pub(super) fn sequence_history_and_external_removal_recover() {
    let (mut app, port, ctx) = selected_sequence_created();
    app.mutate_project("history.undo", json!({}), &ctx);
    let undo = port.accept(json!({"project_id":PROJECT,"revision":"2","created":{}}));
    assert_eq!(
        undo.project.unwrap().expected_revision.as_deref(),
        Some("1")
    );
    app.receive(&ctx);
    let initial_summary = selected_prefix(&mut app, &port, &ctx, RELOAD_TICKET, "2", &[], true);
    let first_seen = app.projects.handles[0].first_seen;
    let bindings = app.projects.handles[0].bindings.len();
    assert_eq!(
        selected_failure(&mut app, &port, &ctx, "OBJECT_NOT_FOUND").params["sequence_id"],
        SELECT_SEQUENCE
    );
    assert_eq!(app.projects.group.as_ref().unwrap().key.revision, "1");
    let revalidation = port.complete(selected_summary(RELOAD_TICKET, "2", &[], true));
    assert_eq!(revalidation.command.id, initial_summary.command.id);
    assert_eq!(
        revalidation.params, initial_summary.params,
        "Revalidation reuses the exact summary binding"
    );
    app.receive(&ctx);
    let group = app.projects.group.as_ref().unwrap();
    assert!(app.project_ready() && port.empty());
    assert_eq!(group.key.revision, "2");
    assert_eq!(group.summary["history"]["can_redo"], true);
    assert!(
        group.view.sequence.is_none() && group.view.track.is_none() && group.view.clip.is_none()
    );
    assert!(group.sequence.is_none() && group.track.is_none() && group.clip.is_none());
    assert!(group.tracks.items.is_empty() && group.viewport.items.is_empty());
    assert!(app.projects.forms.place(group, None, None).is_err());
    assert!(app.status.contains("unavailable"));
    assert_eq!(app.projects.handles[0].bindings.len(), bindings);
    assert_eq!(app.projects.handles[0].first_seen, first_seen);
    app.mutate_project("history.redo", json!({}), &ctx);
    let redo = port.accept(json!({"project_id":PROJECT,"revision":"3","created":{}}));
    assert_eq!(
        redo.project.unwrap().expected_revision.as_deref(),
        Some("2")
    );
    app.receive(&ctx);
    assert_eq!(app.projects.group.as_ref().unwrap().key.revision, "2");
    selected_prefix(
        &mut app,
        &port,
        &ctx,
        RESTORED_TICKET,
        "3",
        &[SELECT_SEQUENCE],
        false,
    );
    selected_tracks(&mut app, &port, &ctx, RESTORED_TICKET, "3", 0);
    port.complete(selected_page(RESTORED_TICKET, "3", 0, 0, None));
    app.receive(&ctx);
    let group = app.projects.group.as_ref().unwrap();
    assert_eq!(group.view.sequence.as_deref(), Some(SELECT_SEQUENCE));
    assert_eq!(group.view.track.as_deref(), Some(SELECT_TRACK));
    assert!(app.project_ready() && port.empty());

    let (mut app, port, ctx) = selected_sequence_created();
    // An external Undo removed the selected sequence; another sequence remains.
    app.project_refresh(&ctx);
    selected_prefix(
        &mut app,
        &port,
        &ctx,
        RELOAD_TICKET,
        "2",
        &[OTHER_SEQUENCE],
        true,
    );
    assert_eq!(
        selected_failure(&mut app, &port, &ctx, "OBJECT_NOT_FOUND").params["sequence_id"],
        SELECT_SEQUENCE
    );
    port.complete(selected_summary(
        RELOAD_TICKET,
        "2",
        &[OTHER_SEQUENCE],
        true,
    ));
    app.receive(&ctx);
    let group = app.projects.group.as_ref().unwrap();
    assert!(app.project_ready() && port.empty());
    assert_eq!(group.summary["sequence_count"], 1);
    assert_eq!(group.bins.items[0].id.as_str(), OTHER_SEQUENCE);
    assert!(
        group.view.sequence.is_none(),
        "Do not replace a missing human selection with another sequence"
    );
    assert_eq!(group.summary["history"]["can_redo"], true);
    app.project_refresh(&ctx);
    selected_failure(&mut app, &port, &ctx, "PERMISSION_DENIED");
    assert!(app.projects.stale && port.empty());
    app.project_refresh(&ctx);
    selected_prefix(
        &mut app,
        &port,
        &ctx,
        RESTORED_TICKET,
        "3",
        &[OTHER_SEQUENCE, SELECT_SEQUENCE],
        false,
    );
    selected_tracks(&mut app, &port, &ctx, RESTORED_TICKET, "3", 0);
    port.complete(selected_page(RESTORED_TICKET, "3", 0, 0, None));
    app.receive(&ctx);
    assert_eq!(
        app.projects
            .group
            .as_ref()
            .unwrap()
            .view
            .sequence
            .as_deref(),
        Some(SELECT_SEQUENCE),
        "Explicit Refresh rechecks the bounded restoration hint, not the first other row"
    );
    assert!(app.project_ready() && port.empty());
}

fn missing_sequence_stage() -> (WizApp, Arc<MockJsonClient>, egui::Context) {
    let (mut app, port, ctx) = selected_sequence_created();
    app.project_refresh(&ctx);
    selected_prefix(
        &mut app,
        &port,
        &ctx,
        RELOAD_TICKET,
        "2",
        &[OTHER_SEQUENCE],
        true,
    );
    (app, port, ctx)
}

pub(super) fn selection_recovery_rejects_other_failures() {
    selected_track_and_clip_recovery();
    writer_turnover_preserves_lane_capture();
    for code in [
        "PERMISSION_DENIED",
        "SNAPSHOT_EXPIRED",
        "CANCELLED",
        "STALE_REVISION",
    ] {
        let (mut app, port, ctx) = missing_sequence_stage();
        selected_failure(&mut app, &port, &ctx, code);
        assert!(app.projects.stale && app.projects.staging.is_none());
        assert!(app.pending.is_none() && port.empty());
        assert_eq!(app.projects.group.as_ref().unwrap().key.revision, "1");
    }
    let (mut app, port, ctx) = missing_sequence_stage();
    let (request, reply) = port.pop();
    let captured = serde_json::to_value(&request).unwrap();
    reply(Err("Unknown query outcome".into()));
    app.receive(&ctx);
    assert_eq!(
        serde_json::to_value(&app.pending.as_ref().unwrap().request).unwrap(),
        captured
    );
    assert!(port.empty() && app.projects.staging.is_some());
    app.retry_pending(&ctx);
    let (retried, reply) = port.pop();
    assert_eq!(serde_json::to_value(&retried).unwrap(), captured);
    reply(Ok(Response::error(
        &retried.request_id,
        nw_domain::DomainError::object_not_found(),
    )));
    app.receive(&ctx);
    assert_eq!(
        app.pending.as_ref().unwrap().request.params["projection"],
        "summary"
    );
    // A failed revalidation is terminal; it must not start a second recovery.
    selected_failure(&mut app, &port, &ctx, "OBJECT_NOT_FOUND");
    assert!(port.empty() && app.pending.is_none() && app.projects.staging.is_none());

    let (mut app, port, ctx) = missing_sequence_stage();
    port.complete(projection(
        RELOAD_TICKET,
        "2",
        "entity",
        json!({"entity":{"id":SELECT_SEQUENCE,"kind":"clip"}}),
    ));
    app.receive(&ctx);
    assert!(port.empty() && app.pending.is_none() && app.projects.staging.is_none());
    for changed in [
        "generation",
        "phase",
        "request_project",
        "request_revision",
        "request_entity",
    ] {
        let (mut app, port, ctx) = missing_sequence_stage();
        match changed {
            "generation" => app.projects.generation += 1,
            "phase" => app.projects.staging.as_mut().unwrap().phase = Phase::Track,
            "request_project" => {
                app.pending
                    .as_mut()
                    .unwrap()
                    .request
                    .project
                    .as_mut()
                    .unwrap()
                    .id = OTHER_SEQUENCE.into()
            }
            "request_revision" => {
                app.pending.as_mut().unwrap().request.params["revision"] = json!("999")
            }
            "request_entity" => {
                app.pending.as_mut().unwrap().request.params["sequence_id"] = json!(OTHER_SEQUENCE)
            }
            _ => unreachable!(),
        }
        selected_failure(&mut app, &port, &ctx, "OBJECT_NOT_FOUND");
        assert!(
            port.empty() && app.pending.is_none() && app.projects.staging.is_none(),
            "{changed} must not authorize recovery"
        );
        assert_eq!(app.projects.group.as_ref().unwrap().key.revision, "1");
    }
    for changed in [
        "project",
        "revision",
        "ticket",
        "projection",
        "history",
        "expiry",
    ] {
        let (mut app, port, ctx) = missing_sequence_stage();
        selected_failure(&mut app, &port, &ctx, "OBJECT_NOT_FOUND");
        let mut response = selected_summary(RELOAD_TICKET, "2", &[OTHER_SEQUENCE], true);
        match changed {
            "project" => response["project_id"] = json!(OTHER_SEQUENCE),
            "revision" => response["project_revision"] = json!("999"),
            "ticket" => response["snapshot_id"] = json!(RESTORED_TICKET),
            "projection" => response["projection"] = json!("entity"),
            "history" => response["history"]["can_redo"] = json!(false),
            "expiry" => {
                let expired = Instant::now() - Duration::from_secs(31);
                app.projects
                    .staging
                    .as_mut()
                    .unwrap()
                    .group
                    .as_mut()
                    .unwrap()
                    .key
                    .first_seen = expired;
                app.projects.handles[0].first_seen = expired;
            }
            _ => unreachable!(),
        }
        port.complete(response);
        app.receive(&ctx);
        assert!(
            app.projects.stale && app.projects.staging.is_none(),
            "{changed} must fail closed"
        );
        assert_eq!(app.projects.group.as_ref().unwrap().key.revision, "1");
        assert!(app.pending.is_none() && port.empty());
    }
}

fn selected_track_and_clip_recovery() {
    let (mut app, port, ctx) = selected_sequence_created();
    app.project_refresh(&ctx);
    selected_prefix(
        &mut app,
        &port,
        &ctx,
        RELOAD_TICKET,
        "2",
        &[SELECT_SEQUENCE, OTHER_SEQUENCE],
        true,
    );
    let settings = app.projects.forms.sequence().unwrap()["settings"].clone();
    port.complete(projection(RELOAD_TICKET, "2", "entity", json!({"entity":{"id":SELECT_SEQUENCE,"kind":"sequence","settings":settings,"track_count":0,"locked":false}})));
    app.receive(&ctx);
    port.complete(projection(
        RELOAD_TICKET,
        "2",
        "track_page",
        json!({"items":[],"next_cursor":null,"total_count":0,"count_accuracy":"exact"}),
    ));
    app.receive(&ctx);
    let bindings = app.projects.handles[0].bindings.len();
    assert_eq!(
        selected_failure(&mut app, &port, &ctx, "OBJECT_NOT_FOUND").params["entity_id"],
        SELECT_TRACK
    );
    port.complete(selected_summary(
        RELOAD_TICKET,
        "2",
        &[SELECT_SEQUENCE, OTHER_SEQUENCE],
        true,
    ));
    app.receive(&ctx);
    let group = app.projects.group.as_ref().unwrap();
    assert!(app.project_ready() && port.empty());
    assert!(group.sequence.is_some() && group.view.sequence.as_deref() == Some(SELECT_SEQUENCE));
    assert!(group.view.track.is_none() && group.track.is_none() && group.view.clip.is_none());
    assert_eq!(group.viewport.accuracy, "lower_bound");
    assert!(app.projects.forms.place(group, None, None).is_err());
    assert_eq!(app.projects.handles[0].bindings.len(), bindings);
    let mut replacement = group.view.clone();
    replacement.sequence = Some(group.bins.items[1].id.to_string());
    replacement.track = None;
    replacement.clip = None;
    app.project_reselect(replacement, &ctx);
    selected_prefix(
        &mut app,
        &port,
        &ctx,
        RESTORED_TICKET,
        "2",
        &[SELECT_SEQUENCE, OTHER_SEQUENCE],
        true,
    );
    assert_eq!(
        selected_failure(&mut app, &port, &ctx, "PERMISSION_DENIED").params["sequence_id"],
        OTHER_SEQUENCE,
        "An explicit row choice supersedes the old restoration hint"
    );

    let (mut app, port, ctx) = selected_sequence_created();
    let mut view = app.projects.group.as_ref().unwrap().view.clone();
    let missing = selected_clip_id(128);
    let surviving = selected_clip_id(0);
    view.clip = Some(missing.clone());
    app.projects.clip_selection = Some(ClipSelection {
        project: PROJECT.into(),
        sequence: SELECT_SEQUENCE.into(),
        revision: "1".into(),
        seeds: BTreeSet::from([surviving.clone(), missing.clone()]),
    });
    app.project_reselect(view, &ctx);
    selected_prefix(
        &mut app,
        &port,
        &ctx,
        RELOAD_TICKET,
        "1",
        &[SELECT_SEQUENCE],
        false,
    );
    selected_tracks(&mut app, &port, &ctx, RELOAD_TICKET, "1", 1);
    port.complete(selected_page(RELOAD_TICKET, "1", 0, 1, None));
    app.receive(&ctx);
    let bindings = app.projects.handles[0].bindings.len();
    assert_eq!(
        selected_failure(&mut app, &port, &ctx, "OBJECT_NOT_FOUND").params["entity_id"],
        selected_clip_id(128)
    );
    port.complete(selected_summary(
        RELOAD_TICKET,
        "1",
        &[SELECT_SEQUENCE],
        false,
    ));
    app.receive(&ctx);
    let group = app.projects.group.as_ref().unwrap();
    assert!(app.project_ready() && port.empty());
    assert!(group.sequence.is_some() && group.track.is_some());
    assert!(group.view.clip.is_none() && group.clip.is_none() && group.source.is_none());
    assert_eq!(group.viewport.items[0].id.as_str(), surviving);
    assert_eq!(
        app.project_clip_ids_for_navigation(group),
        Some(vec![surviving])
    );
    assert_eq!(
        app.projects.restoration.as_ref().unwrap().1.clip.as_deref(),
        Some(missing.as_str())
    );
    assert_eq!(app.projects.handles[0].bindings.len(), bindings);
    app.project_refresh(&ctx);
    selected_prefix(
        &mut app,
        &port,
        &ctx,
        RESTORED_TICKET,
        "2",
        &[SELECT_SEQUENCE],
        false,
    );
    selected_tracks(&mut app, &port, &ctx, RESTORED_TICKET, "2", 2);
    port.complete(selected_page(
        RESTORED_TICKET,
        "2",
        0,
        1,
        Some("restored-target-on-another-page"),
    ));
    app.receive(&ctx);
    selected_detail(&mut app, &port, &ctx, RESTORED_TICKET, "2", 128);
    assert_eq!(
        app.projects.group.as_ref().unwrap().view.clip.as_deref(),
        Some(selected_clip_id(128).as_str())
    );

    let (mut app, port, ctx) = missing_sequence_stage();
    let (request, reply) = port.pop();
    let captured = serde_json::to_value(&request).unwrap();
    reply(Ok(Response::error(
        "unrelated-response",
        nw_domain::DomainError::object_not_found(),
    )));
    app.receive(&ctx);
    assert_eq!(
        serde_json::to_value(&app.pending.as_ref().unwrap().request).unwrap(),
        captured
    );
    assert!(port.empty() && app.projects.staging.is_some());

    let (mut app, port, ctx) = selected_sequence_created();
    app.project_refresh(&ctx);
    selected_prefix(
        &mut app,
        &port,
        &ctx,
        RELOAD_TICKET,
        "2",
        &[SELECT_SEQUENCE],
        false,
    );
    selected_tracks(&mut app, &port, &ctx, RELOAD_TICKET, "2", 1);
    port.complete(selected_page(RELOAD_TICKET, "2", 0, 1, None));
    app.receive(&ctx);
    port.complete(selected_clip(RELOAD_TICKET, "2", 0));
    app.receive(&ctx);
    assert_eq!(
        selected_failure(&mut app, &port, &ctx, "OBJECT_NOT_FOUND").params["entity_id"],
        SELECT_SOURCE
    );
    assert!(app.projects.stale && app.projects.staging.is_none());
    assert!(
        app.pending.is_none() && port.empty(),
        "A source failure is not proof that the selected clip is absent"
    );
}

fn writer_summary(status: &str, edit: bool) -> Value {
    use nw_domain::projects::authorization::{
        ActionAvailability, AvailabilityState, BlockReason, CurrentRight, PROJECT_TARGET_COMMANDS,
        ProjectAction, ProjectAuthorization, RequestGate, requirements,
    };

    let read_only = status.ends_with("read_only");
    let mut summary = selected_summary(RELOAD_TICKET, "2", &[SELECT_SEQUENCE], true);
    summary["writer_status"] = json!(status);
    summary["read_only"] = json!(read_only);
    summary["authorization"] = json!(ProjectAuthorization {
        schema_version: 1,
        policy_revision: "1".into(),
        observed_project_revision: "2".into(),
        current_read: CurrentRight::observed(true, BlockReason::ProjectReadNotGranted),
        current_edit: CurrentRight::observed(edit, BlockReason::ProjectEditNotGranted),
        actions: PROJECT_TARGET_COMMANDS
            .into_iter()
            .map(|command| {
                let requirement = requirements(command).unwrap();
                let mut reasons = Vec::new();
                if requirement.project_action == Some(ProjectAction::Edit) {
                    if !edit {
                        reasons.push(BlockReason::ProjectEditNotGranted);
                    }
                    if read_only {
                        reasons.push(BlockReason::WriterObservedUnavailable);
                    }
                }
                ActionAvailability {
                    command_id: command.into(),
                    state: AvailabilityState::for_reasons(&reasons),
                    reasons,
                    unchecked_gates: requirement
                        .request_gates
                        .into_iter()
                        .filter(|gate| *gate != RequestGate::ProjectRights)
                        .collect(),
                }
            })
            .collect(),
    });
    summary
}

fn missing_lane_track_stage(status: &str) -> (WizApp, Arc<MockJsonClient>, egui::Context) {
    let (mut app, port, ctx) = selected_sequence_created();
    let mut view = app.projects.group.as_ref().unwrap().view.clone();
    view.show_lanes = true;
    view.revision = None;
    app.project_navigate(Navigation::Open(Box::new(view)), &ctx);
    port.complete(catalog());
    app.receive(&ctx);
    let initial = port.complete(writer_summary(status, true));
    app.receive(&ctx);
    port.complete(projection(RELOAD_TICKET, "2", "bin_page", json!({"items":[{"id":SELECT_SEQUENCE,"kind":"sequence","name":"Fixture sequence"}],"next_cursor":null,"total_count":1,"count_accuracy":"exact"})));
    app.receive(&ctx);
    let settings = app.projects.forms.sequence().unwrap()["settings"].clone();
    port.complete(projection(RELOAD_TICKET, "2", "entity", json!({"entity":{"id":SELECT_SEQUENCE,"kind":"sequence","settings":settings,"track_count":1,"locked":false}})));
    app.receive(&ctx);
    port.complete(projection(RELOAD_TICKET, "2", "track_page", json!({"items":[{"id":GROUP_OTHER_TRACK,"kind":"video","name":"Surviving video","order":0,"clip_count":1}],"next_cursor":null,"total_count":1,"count_accuracy":"exact"})));
    app.receive(&ctx);
    let mut viewport = selected_page(RELOAD_TICKET, "2", 0, 1, None);
    viewport["items"][0]["track_id"] = json!(GROUP_OTHER_TRACK);
    let request = port.complete(viewport);
    assert_eq!(request.params["track_ids"], json!([GROUP_OTHER_TRACK]));
    app.receive(&ctx);
    let bindings = app.projects.handles[0].bindings.len();
    let missing = selected_failure(&mut app, &port, &ctx, "OBJECT_NOT_FOUND");
    assert_eq!(missing.params["entity_id"], SELECT_TRACK);
    let recovery = &app.pending.as_ref().unwrap().request;
    assert_eq!(recovery.command.id, initial.command.id);
    let mut expected = initial.params;
    expected["revision"] = json!("2");
    assert_eq!(recovery.params, expected);
    assert_eq!(app.projects.handles[0].bindings.len(), bindings);
    assert_eq!(app.projects.group.as_ref().unwrap().key.revision, "1");
    (app, port, ctx)
}

fn writer_turnover_preserves_lane_capture() {
    for (before, after) in [
        ("available", "other_owner_read_only"),
        ("writer_lease_unavailable_read_only", "this_owner"),
    ] {
        let (mut app, port, ctx) = missing_lane_track_stage(before);
        let bindings = app.projects.handles[0].bindings.len();
        let summary = writer_summary(after, true);
        let staged = app
            .projects
            .staging
            .as_ref()
            .unwrap()
            .group
            .as_ref()
            .unwrap();
        let bytes =
            staged.bytes - result_bytes(&staged.summary).unwrap() + result_bytes(&summary).unwrap();
        port.complete(summary.clone());
        app.receive(&ctx);
        let group = app.projects.group.as_ref().unwrap();
        assert!(app.project_ready() && port.empty());
        assert_eq!(group.summary, summary);
        assert_eq!(group.bytes, bytes);
        assert_eq!(
            app.status.contains("read-only"),
            after.ends_with("read_only")
        );
        assert_eq!(group.key.snapshot, RELOAD_TICKET);
        assert!(group.view.track.is_none() && group.track.is_none());
        assert!(group.view.clip.is_none());
        assert!(group.view.show_lanes);
        assert_eq!(group.viewport.accuracy, "exact");
        assert_eq!(group.viewport.total, 1);
        assert_eq!(group.viewport.items[0].track_id.as_str(), GROUP_OTHER_TRACK);
        assert_eq!(group.viewport.items[0].id.as_str(), selected_clip_id(0));
        assert_eq!(app.projects.handles[0].bindings.len(), bindings);
    }

    for changed in [
        "policy",
        "rights",
        "bad status",
        "read-only",
        "writer blocker",
    ] {
        let (mut app, port, ctx) = missing_lane_track_stage("available");
        let mut summary = writer_summary("other_owner_read_only", changed != "rights");
        match changed {
            "policy" => summary["authorization"]["policy_revision"] = json!("2"),
            "rights" => {}
            "bad status" => summary["writer_status"] = json!("unknown"),
            "read-only" => summary["read_only"] = json!(false),
            "writer blocker" => {
                summary["authorization"] =
                    writer_summary("available", true)["authorization"].clone()
            }
            _ => unreachable!(),
        }
        port.complete(summary);
        app.receive(&ctx);
        assert!(app.projects.stale && app.projects.staging.is_none());
        assert_eq!(app.projects.group.as_ref().unwrap().key.revision, "1");
        assert!(app.pending.is_none() && port.empty(), "{changed}");
    }
}

// These controller cases use captured projections and the same handlers as the
// visible controls. They do not claim OS/browser interaction qualification.
