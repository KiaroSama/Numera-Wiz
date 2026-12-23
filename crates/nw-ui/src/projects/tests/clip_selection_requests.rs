//! Clip group selection, edit requests, and clipboard replay.
use super::timeline_controls::{
    follow_viewport_validates_owner_state_before_painting,
    live_viewport_pages_the_captured_projection, targeted_edit_point_keys,
};
use super::*;

pub(super) fn clip_group_selection_and_requests() {
    live_viewport_pages_the_captured_projection();
    follow_viewport_validates_owner_state_before_painting();
    targeted_edit_point_keys();
    copy_and_paste_use_the_exact_captured_request();
    add_edit_uses_captured_selection_and_focused_track();
    let (mut app, port, ctx) = group_selection_ready(129);
    let group = app.projects.group.as_ref().unwrap().clone();
    app.projects.timeline_key_scope = true;
    widget_frame(&ctx, key_events(egui::Key::ArrowDown), |ui| {
        app.timeline_keys(ui, &group);
    });
    assert_eq!(
        app.projects.forms.preview_at.value().unwrap(),
        Rational::ZERO
    );
    assert_eq!(
        app.status,
        "Apply a smaller visible range to navigate edit points."
    );
    assert!(port.empty(), "A partial viewport cannot drive navigation");

    app.project_toggle_clip_seed(BIN);
    assert!(app.projects.clip_selection.is_none());
    app.project_toggle_clip_seed(&selected_clip_id(0));
    assert!(app.project_link_params(false).is_none());
    app.project_toggle_clip_seed(&selected_clip_id(1));
    let expected =
        json!({"clip_ids":[selected_clip_id(0),selected_clip_id(1)],"link_policy":"expand"});
    assert_eq!(app.project_link_params(false), Some(expected.clone()));
    assert_eq!(app.project_link_params(true), Some(expected.clone()));
    let captured = app.projects.clip_selection.clone();
    app.projects.clip_selection.as_mut().unwrap().sequence = BIN.into();
    assert!(app.project_link_params(false).is_none());
    assert!(app.project_link_params(true).is_none());
    app.project_link_selection(false, &ctx);
    assert!(port.empty(), "Mismatched selection context cannot submit");
    app.projects.clip_selection = captured;
    assert_eq!(
        app.projects.group.as_ref().unwrap().view.clip.as_deref(),
        Some(selected_clip_id(0).as_str())
    );
    app.project_toggle_clip_seed(&selected_clip_id(1));
    assert!(app.project_link_params(false).is_none());
    for index in 1..PAGE {
        app.project_toggle_clip_seed(&selected_clip_id(index));
    }
    assert_eq!(
        app.projects.clip_selection.as_ref().unwrap().seeds.len(),
        PAGE
    );
    app.project_next_page(Phase::NextViewport, &ctx);
    assert!(
        app.project_link_params(false).is_none(),
        "In-flight reads cannot submit topology"
    );
    port.complete(selected_page(SELECT_TICKET, "1", PAGE, 1, None));
    app.receive(&ctx);
    app.project_toggle_clip_seed(&selected_clip_id(PAGE));
    assert_eq!(
        app.projects.clip_selection.as_ref().unwrap().seeds.len(),
        PAGE
    );
    assert!(
        !app.projects
            .clip_selection
            .as_ref()
            .unwrap()
            .seeds
            .contains(&selected_clip_id(PAGE))
    );
    assert!(app.error.as_ref().unwrap().contains("128"));
    assert!(app.projects.group.as_ref().unwrap().clip.is_none());
    assert_eq!(
        app.project_link_params(false).unwrap()["clip_ids"]
            .as_array()
            .unwrap()
            .len(),
        PAGE
    );
    let mut view = app.projects.group.as_ref().unwrap().view.clone();
    view.track = Some(
        app.projects
            .group
            .as_ref()
            .unwrap()
            .tracks
            .items
            .iter()
            .find(|track| Some(track.id.as_str()) != view.track.as_deref())
            .expect("A different track captured in the same sequence")
            .id
            .to_string(),
    );
    assert_eq!(view.track.as_deref(), Some(GROUP_OTHER_TRACK));
    assert_ne!(view.track.as_deref(), Some(SELECT_TRACK));
    app.project_reselect(view, &ctx);
    assert_eq!(
        app.projects.clip_selection.as_ref().unwrap().seeds.len(),
        PAGE,
        "Same revision track navigation retains only captured seeds"
    );
    assert!(app.project_link_params(false).is_none());

    let (mut app, port, ctx) = group_selection_ready(2);
    app.project_toggle_clip_seed(&selected_clip_id(0));
    app.project_toggle_clip_seed(&selected_clip_id(1));
    app.project_link_selection(false, &ctx);
    assert!(app.projects.stale);
    app.project_link_selection(false, &ctx);
    app.project_toggle_clip_seed(&selected_clip_id(0));
    assert_eq!(app.projects.clip_selection.as_ref().unwrap().seeds.len(), 2);
    let (request, reply) = port.pop();
    assert!(port.empty());
    assert_eq!(request.command.id, "clips.link");
    assert_eq!(request.params, expected);
    assert_eq!(request.project.as_ref().unwrap().id, PROJECT);
    assert_eq!(
        request
            .project
            .as_ref()
            .unwrap()
            .expected_revision
            .as_deref(),
        Some("1")
    );
    assert_eq!(request.replay_scope.as_deref(), Some(scope().as_str()));
    assert_eq!(
        request.idempotency_key.as_deref(),
        Some(request.request_id.as_str())
    );
    reply(Ok(Response::error(
        &request.request_id,
        nw_domain::DomainError::new("STALE_REVISION", "Canonical competitor"),
    )));
    app.receive(&ctx);
    assert!(app.projects.stale && app.projects.terminal_failure);
    assert!(
        app.projects
            .group
            .as_ref()
            .unwrap()
            .clip
            .as_ref()
            .unwrap()
            .link_group_id
            .is_none()
    );
    app.project_link_selection(true, &ctx);
    assert!(port.empty());
    app.project_refresh(&ctx);
    assert!(
        app.projects.clip_selection.is_none(),
        "Explicit Refresh discards stale selection"
    );

    let (mut app, port, ctx) = group_selection_ready(2);
    app.project_toggle_clip_seed(&selected_clip_id(0));
    app.project_toggle_clip_seed(&selected_clip_id(1));
    app.project_link_selection(false, &ctx);
    port.accept(json!({"project_id":PROJECT,"revision":"2","created":{"link_group_id":BIN,"clip_ids":[selected_clip_id(1),selected_clip_id(0)]}}));
    app.receive(&ctx);
    assert!(
        app.projects.clip_selection.is_none(),
        "Accepted revision clears seeds before reload"
    );
    assert!(
        app.projects
            .group
            .as_ref()
            .unwrap()
            .clip
            .as_ref()
            .unwrap()
            .link_group_id
            .is_none(),
        "Receipt never edits displayed topology optimistically"
    );
    selected_prefix(
        &mut app,
        &port,
        &ctx,
        RELOAD_TICKET,
        "2",
        &[SELECT_SEQUENCE],
        false,
    );
    assert_eq!(
        app.projects
            .staging
            .as_ref()
            .unwrap()
            .group
            .as_ref()
            .unwrap()
            .view
            .clip
            .as_deref(),
        Some(selected_clip_id(0).as_str()),
        "Expanded member order must not replace the inspected clip"
    );
    selected_tracks(&mut app, &port, &ctx, RELOAD_TICKET, "2", 2);
    port.complete(selected_page(RELOAD_TICKET, "2", 0, 2, None));
    app.receive(&ctx);
    let mut linked = selected_clip(RELOAD_TICKET, "2", 0);
    linked["entity"]["link_group_id"] = json!(BIN);
    linked["entity"]["occurrence_id"] = json!(selected_clip_id(99));
    port.complete(linked);
    app.receive(&ctx);
    port.complete(projection(
        RELOAD_TICKET,
        "2",
        "entity",
        json!({"entity":{"id":SELECT_SOURCE,"kind":"source_binding","source_kind":"solid_color"}}),
    ));
    app.receive(&ctx);
    assert!(app.project_ready());
    let group = app.projects.group.as_ref().unwrap();
    let clip = group.clip.as_ref().unwrap();
    let inspected = group.view.clip.as_deref().unwrap();
    assert_ne!(inspected, clip.occurrence_id.as_str());
    assert_ne!(inspected, clip.source_id.as_str());
    assert_ne!(
        Some(inspected),
        clip.link_group_id.as_ref().map(|id| id.as_str())
    );
    // Invalid controller captures must never guess another payload identity or
    // send a request. Production capture publication already checks correlation.
    for invalid in [
        "missing id",
        "invalid id",
        "missing payload",
        "sequence",
        "track",
    ] {
        let captured = app.projects.group.as_ref().unwrap().clone();
        let group = Arc::make_mut(app.projects.group.as_mut().unwrap());
        match invalid {
            "missing id" => group.view.clip = None,
            "invalid id" => group.view.clip = Some("invalid-entity-id".into()),
            "missing payload" => group.clip = None,
            "sequence" => {
                group.clip.as_mut().unwrap().sequence_id =
                    nw_domain::projects::EntityId::parse(BIN).unwrap();
            }
            "track" => {
                group.clip.as_mut().unwrap().track_id =
                    nw_domain::projects::EntityId::parse(BIN).unwrap();
            }
            _ => unreachable!(),
        }
        assert!(app.project_link_params(true).is_none(), "Refuse {invalid}");
        app.project_link_selection(true, &ctx);
        assert!(port.empty(), "No dispatch for {invalid}");
        app.projects.group = Some(captured);
    }
    app.project_link_selection(true, &ctx);
    let unlink = selected_failure(&mut app, &port, &ctx, "PERMISSION_DENIED");
    assert_eq!(unlink.command.id, "clips.unlink");
    assert_eq!(
        unlink.params,
        json!({"clip_ids":[selected_clip_id(0)],"link_policy":"expand"})
    );
    assert_eq!(
        unlink
            .project
            .as_ref()
            .unwrap()
            .expected_revision
            .as_deref(),
        Some("2")
    );
    assert!(
        app.projects.stale
            && app
                .projects
                .group
                .as_ref()
                .unwrap()
                .clip
                .as_ref()
                .unwrap()
                .link_group_id
                .is_some()
    );
    assert!(port.empty());

    for context in ["project", "sequence", "revision", "leave"] {
        let (mut app, _, ctx) = group_selection_ready(2);
        app.project_toggle_clip_seed(&selected_clip_id(0));
        let mut view = app.projects.group.as_ref().unwrap().view.clone();
        match context {
            "project" => view.project = BIN.into(),
            "sequence" => view.sequence = Some(BIN.into()),
            "revision" => view.revision = Some("2".into()),
            _ => {}
        }
        if context == "leave" {
            app.leave_projects(&ctx);
        } else {
            app.project_navigate(Navigation::Open(Box::new(view)), &ctx);
        }
        assert!(
            app.projects.clip_selection.is_none(),
            "Selection must clear on {context}"
        );
    }
}

fn copy_and_paste_use_the_exact_captured_request() {
    use nw_domain::projects::clipboard;
    let (mut app, port, ctx) = group_selection_ready(2);
    let primary = selected_clip_id(0);
    let digest = "ab".repeat(32);
    let group = app.projects.group.clone().unwrap();
    app.projects.timeline_key_scope = true;
    let keys = |key| {
        [true, false]
            .into_iter()
            .map(|pressed| egui::Event::Key {
                key,
                physical_key: None,
                pressed,
                repeat: false,
                modifiers: egui::Modifiers::COMMAND,
            })
            .collect()
    };
    widget_frame(&ctx, keys(egui::Key::C), |ui| app.timeline_keys(ui, &group));
    let request = port.complete(json!({
        "schema_version":1,"project_id":PROJECT,"sequence_id":SELECT_SEQUENCE,"source_revision":"1",
        "clip_ids":[primary],"linked_clip_ids":[primary],"clipboard_digest":digest,
        "timeline_span":{"start":Rational::ZERO,"end":Rational::new(1,25).unwrap()}
    }));
    assert_eq!(request.command.id, clipboard::COPY);
    assert!(
        request
            .project
            .as_ref()
            .unwrap()
            .expected_revision
            .is_none()
    );
    assert_eq!(
        request.params,
        json!({"sequence_id":SELECT_SEQUENCE,"clip_ids":[primary],"revision":"1","link_policy":"expand"})
    );
    app.receive(&ctx);
    assert!(app.projects.clipboard.is_some());
    app.projects.forms.preview_at = forms::ExactForm::new("4", "1");
    widget_frame(&ctx, keys(egui::Key::V), |ui| app.timeline_keys(ui, &group));
    let (request, reply) = port.pop();
    assert_eq!(request.command.id, clipboard::DUPLICATE);
    assert_eq!(
        request.params,
        json!({"sequence_id":SELECT_SEQUENCE,"clip_ids":[primary],"sequence_start":{"num":"4","den":"1"},"clipboard_digest":digest,"collision":"reject","link_policy":"expand"})
    );
    assert_eq!(
        request
            .project
            .as_ref()
            .unwrap()
            .expected_revision
            .as_deref(),
        Some("1")
    );
    reply(Err("Fixture lost the accepted response".into()));
    app.receive(&ctx);
    app.project_duplicate_clips(true, &ctx);
    assert!(
        port.empty(),
        "Uncertain paste must not create a second edit identity"
    );
    app.retry_pending(&ctx);
    let (retry, _) = port.pop();
    assert_eq!(
        serde_json::to_value(retry).unwrap(),
        serde_json::to_value(request).unwrap()
    );
}

fn add_edit_uses_captured_selection_and_focused_track() {
    use nw_domain::projects::add_edit;
    let (mut app, port, ctx) = group_selection_ready(2);
    let group = app.projects.group.as_ref().unwrap().clone();
    app.projects.timeline_key_scope = true;
    let track = group.view.track.as_deref().expect("Captured focused track");
    let first = selected_clip_id(0);
    let second = selected_clip_id(1);
    app.projects.forms.preview_at = forms::ExactForm::new("1", "50");
    app.project_toggle_clip_seed(&first);
    app.project_toggle_clip_seed(&second);
    let params = json!({
        "sequence_id":SELECT_SEQUENCE,"at_sequence":{"num":"1","den":"50"},
        "selected_clip_ids":[first,second],"target_track_id":track
    });
    assert_eq!(json!(app.project_add_edit_input().unwrap()), params);

    let keys = || {
        [true, false]
            .into_iter()
            .map(|pressed| egui::Event::Key {
                key: egui::Key::K,
                physical_key: None,
                pressed,
                repeat: false,
                modifiers: egui::Modifiers::COMMAND,
            })
            .collect()
    };
    app.projects.clip_selection.as_mut().unwrap().sequence = BIN.into();
    widget_frame(&ctx, keys(), |ui| app.timeline_keys(ui, &group));
    assert!(port.empty(), "An old selection cannot submit an edit");
    app.projects.clip_selection.as_mut().unwrap().sequence = SELECT_SEQUENCE.into();
    widget_frame(&ctx, keys(), |ui| app.timeline_keys(ui, &group));
    let (request, _) = port.pop();
    assert_eq!(request.command.id, add_edit::COMMAND);
    assert_eq!(request.params, params);
    assert_eq!(
        request.project.unwrap().expected_revision.as_deref(),
        Some("1")
    );

    let (mut app, port, ctx) = group_selection_ready(2);
    let group = Arc::make_mut(app.projects.group.as_mut().unwrap());
    group.view.clip = None;
    group.clip = None;
    app.projects.forms.preview_at = forms::ExactForm::new("1", "50");
    app.project_add_edit(&ctx);
    let (request, _) = port.pop();
    assert_eq!(request.command.id, add_edit::COMMAND);
    assert_eq!(request.params["selected_clip_ids"], json!([]));
    assert_eq!(request.params["target_track_id"], track);
}
