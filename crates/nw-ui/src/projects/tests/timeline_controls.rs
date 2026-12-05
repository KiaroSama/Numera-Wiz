//! Timeline navigation, owner viewport, and keyboard shortcut controls.
use super::source_controls::verify_source_relink_controller;
use super::*;

mod gap_shortcuts;

pub(super) fn structured_shortcuts_use_the_cli_request() {
    let (mut app, port, ctx) = group_selection_ready(2);
    app.projects.shortcuts.open = true;
    let accepted = app.exercise_shortcut_editor(&ctx);
    let (request, reply) = port.pop();
    assert_eq!(request.command.id, nw_domain::shortcuts::UPDATE);
    assert_eq!(
        request.params,
        json!({"expected_revision":"7",
        "keymap":{"overrides":[{"action":"next_edit","chord":{"key":"m"}}]}})
    );
    assert!(request.project.is_none());
    assert_eq!(
        request.idempotency_key.as_deref(),
        Some(request.request_id.as_str())
    );
    assert_eq!(request.replay_scope.as_deref(), app.scope.as_deref());
    reply(Err("Shortcut acknowledgement was interrupted".into()));
    app.receive(&ctx);
    app.retry_pending(&ctx);
    let (retry, reply) = port.pop();
    assert_eq!(retry.request_id, request.request_id);
    assert_eq!(retry.params, request.params);
    assert_eq!(retry.idempotency_key, request.idempotency_key);
    let mut response = Response::success(&retry.request_id, accepted);
    response.receipt_id = Some("accepted-shortcut-settings".into());
    reply(Ok(response));
    app.receive(&ctx);
    app.projects.shortcuts.open = false;
    app.projects.timeline_key_scope = true;
    let group = app.projects.group.clone().unwrap();
    widget_frame(&ctx, key_events(egui::Key::M), |ui| {
        app.timeline_keys(ui, &group)
    });
    assert_eq!(
        app.projects.forms.preview_at.value().unwrap(),
        Rational::new(1, 25).unwrap()
    );
    assert!(port.empty());
}

fn marker_key_events(modifiers: egui::Modifiers) -> Vec<egui::Event> {
    [true, false]
        .into_iter()
        .map(|pressed| egui::Event::Key {
            key: egui::Key::M,
            physical_key: None,
            pressed,
            repeat: false,
            modifiers,
        })
        .collect()
}

fn marker_shortcuts_select_the_platform_chord() {
    use nw_domain::shortcuts::Action::{NextMarker, PreviousMarker};
    let shortcuts = crate::projects::shortcuts::ProjectShortcuts::default();
    let ctx = egui::Context::default();
    let ctrl_shift = egui::Modifiers {
        ctrl: true,
        command: true,
        shift: true,
        ..egui::Modifiers::NONE
    };
    let command_shift = egui::Modifiers {
        mac_cmd: true,
        command: true,
        shift: true,
        ..egui::Modifiers::NONE
    };
    for (browser, modifiers, next, previous) in [
        (false, egui::Modifiers::NONE, false, false),
        (false, egui::Modifiers::SHIFT, true, false),
        (false, egui::Modifiers::ALT, false, false),
        (false, ctrl_shift, false, true),
        (false, command_shift, false, true),
        (true, egui::Modifiers::SHIFT, true, false),
        (true, egui::Modifiers::ALT, false, true),
    ] {
        widget_frame(&ctx, marker_key_events(modifiers), |ui| {
            assert_eq!(
                shortcuts.pressed_for_target(ui.ctx(), NextMarker, browser),
                next
            );
            assert_eq!(
                shortcuts.pressed_for_target(ui.ctx(), PreviousMarker, browser),
                previous
            );
        });
    }
}

fn marker_navigation_uses_the_current_playhead() {
    use nw_domain::projects::marker_navigation::{COMMAND, Direction};
    let (mut app, port, ctx) = group_selection_ready(2);
    let group = Arc::make_mut(app.projects.group.as_mut().unwrap());
    group.clip = None;
    group.view.clip = None;
    let group = group.clone();
    let between_frames = Rational::new(1, 50).unwrap();
    let marker_time = Rational::new(1, 25).unwrap();
    let moved_elsewhere = Rational::new(2, 25).unwrap();
    let at = |app: &WizApp| app.projects.forms.preview_at.value().unwrap();
    let reply = |request: &Request, marker: Value| {
        json!({
            "project_id":group.key.project, "selection":request.params,
            "frame_rate":{"num":"25","den":"1"}, "marker":marker,
        })
    };
    let target = json!({"id":"10000000-0000-4000-8000-000000000057","at":marker_time});

    app.set_project_playhead(between_frames);
    let press = |app: &mut WizApp, modifiers| {
        widget_frame(&ctx, marker_key_events(modifiers), |ui| {
            app.timeline_keys(ui, &group)
        });
    };
    let next = egui::Modifiers::SHIFT;
    let previous = if cfg!(target_arch = "wasm32") {
        egui::Modifiers::ALT
    } else {
        egui::Modifiers {
            ctrl: true,
            command: true,
            shift: true,
            ..egui::Modifiers::NONE
        }
    };
    app.projects.timeline_key_scope = false;
    press(&mut app, next);
    assert!(port.empty());
    app.projects.timeline_key_scope = true;
    app.projects.source_form = true;
    press(&mut app, next);
    assert!(port.empty());
    app.projects.source_form = false;
    app.projects.sequence_form = true;
    press(&mut app, previous);
    assert!(port.empty());
    app.projects.sequence_form = false;
    app.projects.shortcuts.open = true;
    press(&mut app, next);
    assert!(port.empty());
    app.projects.shortcuts.open = false;

    app.request_project_marker_navigation(&group, Direction::Next, &ctx);
    let (request, completion) = port.pop();
    assert_eq!(request.command.id, COMMAND);
    assert_eq!(request.project.as_ref().unwrap().id, group.key.project);
    assert!(
        request
            .project
            .as_ref()
            .unwrap()
            .expected_revision
            .is_none()
    );
    assert!(request.idempotency_key.is_none());
    assert_eq!(
        request.params,
        json!({
            "sequence_id":group.view.sequence, "revision":group.key.revision,
            "at":between_frames, "direction":"next",
        })
    );

    app.set_project_playhead(moved_elsewhere);
    completion(Ok(Response::success(
        &request.request_id,
        reply(&request, target.clone()),
    )));
    app.receive(&ctx);
    assert_eq!(at(&app), moved_elsewhere);

    app.set_project_playhead(between_frames);
    press(&mut app, next);
    let (request, completion) = port.pop();
    assert_eq!(request.command.id, COMMAND);
    assert_eq!(request.params["at"], json!(between_frames));
    assert_eq!(request.params["direction"], "next");
    completion(Ok(Response::success(
        &request.request_id,
        reply(&request, target),
    )));
    app.receive(&ctx);
    assert_eq!(at(&app), marker_time);

    press(&mut app, previous);
    let (request, completion) = port.pop();
    assert_eq!(request.command.id, COMMAND);
    assert_eq!(request.params["at"], json!(marker_time));
    assert_eq!(request.params["direction"], "previous");
    completion(Ok(Response::success(
        &request.request_id,
        reply(&request, Value::Null),
    )));
    app.receive(&ctx);
    assert_eq!(at(&app), marker_time);
    assert_eq!(app.status, "No earlier marker on this sequence.");
    let mut text = "Keep marker keys in the field".to_owned();
    let editor_id = egui::Id::unique("marker-shortcut-text");
    let editor = |ui: &mut egui::Ui, text: &mut String| {
        ui.add(egui::TextEdit::singleline(text).id(editor_id))
    };
    widget_frame(&ctx, Vec::new(), |ui| {
        editor(ui, &mut text).request_focus();
    });
    for modifiers in [next, previous] {
        widget_frame(&ctx, marker_key_events(modifiers), |ui| {
            assert!(editor(ui, &mut text).has_focus());
            assert!(ctx.text_edit_focused());
            app.timeline_keys(ui, &group);
        });
        assert!(port.empty());
    }
    assert_eq!(at(&app), marker_time);
}

fn marker_page_keeps_the_displayed_capture() {
    let (mut app, port, ctx) = group_selection_ready(2);
    let group = app.projects.group.clone().unwrap();
    let load = |app: &mut WizApp, ticket, name| {
        app.query_with_project(
            "sequences.inspect",
            json!({"sequence_id":SELECT_SEQUENCE,"revision":group.key.revision,"projection":"marker_page","limit":32,"cursor":null}),
            Some(ProjectRef { id: PROJECT.into(), expected_revision: None }),
            app.project_action(Phase::Markers),
            &ctx,
        );
        port.complete(projection(
            ticket,
            "1",
            "marker_page",
            json!({
                "items":[{"id":"70000000-0000-4000-8000-000000000057","name":name,
                    "at":Rational::ZERO,"length":Rational::ZERO,"color":"blue"}],
                "next_cursor":null,"total_count":1,"count_accuracy":"exact"
            }),
        ));
        app.receive(&ctx);
    };
    load(&mut app, SELECT_TICKET, "Current marker");
    assert_eq!(
        app.projects.marker_page.as_ref().unwrap().items[0].name,
        "Current marker"
    );
    load(&mut app, RELOAD_TICKET, "Other snapshot");
    assert_eq!(
        app.projects.marker_page.as_ref().unwrap().items[0].name,
        "Current marker"
    );
    assert!(
        app.error
            .as_deref()
            .unwrap()
            .contains("ticket or projection changed")
    );
    assert!(
        app.projects
            .handles
            .iter()
            .any(|handle| handle.id == RELOAD_TICKET)
    );
    assert!(app.project_ready() && port.empty());
}

fn marker_side_lease_checks_policy_and_retires() {
    use nw_domain::projects::authorization::{PROJECT_TARGET_COMMANDS, RequestGate, requirements};

    const MARKERS: &str = "80000000-0000-4000-8000-000000000057";
    let (mut app, port, ctx) = group_selection_ready(2);
    assert_eq!(app.projects.handles[0].bindings.len(), BINDINGS);
    let authorization = |revision: &str| {
        let actions: Vec<_> = PROJECT_TARGET_COMMANDS
            .into_iter()
            .map(|command| {
                let gates: Vec<_> = requirements(command)
                    .unwrap()
                    .request_gates
                    .into_iter()
                    .filter(|gate| *gate != RequestGate::ProjectRights)
                    .collect();
                json!({"command_id":command,"state":"requires_request_validation","reasons":[],"unchecked_gates":gates})
            })
            .collect();
        let right = json!({"state":"requires_request_validation","reasons":[]});
        json!({"schema_version":1,"policy_revision":revision,"observed_project_revision":"1",
            "current_read":right,"current_edit":right,"actions":actions})
    };
    Arc::make_mut(app.projects.group.as_mut().unwrap()).summary["authorization"] =
        authorization("1");
    let group = app.projects.group.clone().unwrap();
    let complete = |app: &mut WizApp,
                    cursor: Option<&str>,
                    ticket: &str,
                    policy: &str,
                    name: &str,
                    next: Option<&str>| {
        app.query_project_markers(&group, cursor.map(str::to_owned), &ctx);
        let request = port.complete(projection(
            ticket,
            "1",
            "marker_page",
            json!({"items":[{"id":"70000000-0000-4000-8000-000000000057","name":name,
                "at":Rational::ZERO,"length":Rational::ZERO,"color":"blue"}],
                "next_cursor":next,"total_count":1,"count_accuracy":"exact",
                "authorization":authorization(policy)}),
        ));
        assert_eq!(request.params["marker_snapshot"], true);
        assert_eq!(request.params["revision"], "1");
        assert_eq!(request.params["cursor"], json!(cursor));
        app.receive(&ctx);
    };
    complete(&mut app, None, MARKERS, "1", "First", Some("next-marker"));
    complete(
        &mut app,
        Some("next-marker"),
        RELOAD_TICKET,
        "1",
        "Wrong ticket",
        None,
    );
    complete(
        &mut app,
        Some("next-marker"),
        MARKERS,
        "2",
        "Wrong policy",
        None,
    );
    assert_eq!(
        app.projects.marker_page.as_ref().unwrap().items[0].name,
        "First"
    );
    complete(&mut app, Some("next-marker"), MARKERS, "1", "Next", None);
    assert_eq!(
        app.projects.marker_page.as_ref().unwrap().items[0].name,
        "Next"
    );
    assert_eq!(
        app.projects.group.as_ref().unwrap().key.snapshot,
        SELECT_TICKET
    );
    assert_eq!(app.projects.handles[0].bindings.len(), BINDINGS);
    app.project_navigate(Navigation::Catalog, &ctx);
    for ticket in [SELECT_TICKET, MARKERS, RELOAD_TICKET] {
        let request = port.complete(catalog());
        assert_eq!(request.params["replace_snapshot"], ticket);
        app.receive(&ctx);
    }
    assert!(app.projects.handles.is_empty() && app.projects.marker_page.is_none());
    assert!(port.empty());
}

fn gap_navigation_seeks_only_on_a_current_capture() {
    use nw_domain::projects::gap_navigation::{COMMAND, Direction};
    let (mut app, port, ctx) = group_selection_ready(2);
    let group = app.projects.group.as_ref().unwrap().clone();
    let origin = Rational::new(1, 1).unwrap();
    let sample = Rational::new(48001, 48000).unwrap();
    let later = Rational::new(2, 1).unwrap();
    app.set_project_playhead(origin);
    app.request_project_gap_navigation(&group, Direction::Next, true, &ctx);
    let (request, reply) = port.pop();
    assert_eq!(request.command.id, COMMAND);
    assert_eq!(request.params["track_id"], json!(group.view.track));
    assert_eq!(request.params["at"], json!(origin));
    assert!(request.replay_scope.is_none());
    let result =
        |gap: Value| json!({"project_id":group.key.project,"selection":request.params,"gap":gap});
    let gap = json!({"start":sample,"end":later});
    app.set_project_playhead(later);
    reply(Ok(Response::success(
        &request.request_id,
        result(gap.clone()),
    )));
    app.receive(&ctx);
    assert_eq!(app.projects.forms.preview_at.value().unwrap(), later);

    app.set_project_playhead(origin);
    app.request_project_gap_navigation(&group, Direction::Next, false, &ctx);
    let (request, reply) = port.pop();
    assert!(request.params.get("track_id").is_none());
    reply(Ok(Response::success(
        &request.request_id,
        json!({
            "project_id":group.key.project,"selection":request.params,"gap":gap,
        }),
    )));
    app.receive(&ctx);
    assert_eq!(app.projects.forms.preview_at.value().unwrap(), sample);

    app.request_project_gap_navigation(&group, Direction::Next, false, &ctx);
    let (request, reply) = port.pop();
    reply(Ok(Response::error(
        &request.request_id,
        nw_domain::DomainError::new(
            "PERMISSION_DENIED",
            "Command is outside the explicit profile allowlist",
        ),
    )));
    app.receive(&ctx);
    assert_eq!(app.projects.forms.preview_at.value().unwrap(), sample);
    assert_eq!(
        app.error.as_deref(),
        Some("PERMISSION_DENIED: Command is outside the explicit profile allowlist")
    );
    assert!(!app.projects.stale);
}

#[cfg(not(target_arch = "wasm32"))]
fn native_visible_range_ignores_the_playhead_form() {
    let (mut app, port, _) = group_selection_ready(2);
    let group = app.projects.group.clone().unwrap();
    app.projects.forms.preview_at.den.clear();
    let (request, requested_time) = app
        .prepare_raw_native_picture(&group, SELECT_SEQUENCE, true)
        .unwrap();
    assert_eq!(request.range, group.view.range);
    assert_eq!((request.width, request.height), (320, 180));
    assert!(requested_time.is_none());
    assert!(
        app.prepare_raw_native_picture(&group, SELECT_SEQUENCE, false)
            .is_err()
    );

    let start = Rational::new(2, 25).unwrap();
    app.projects.forms.preview_at = forms::ExactForm::from_time(start);
    let (short, requested_time) = app
        .prepare_raw_native_picture(&group, SELECT_SEQUENCE, false)
        .unwrap();
    assert_eq!(short.range.start, start);
    assert_eq!(requested_time, Some(start));
    let (visible, requested_time) = app
        .prepare_raw_native_picture(&group, SELECT_SEQUENCE, true)
        .unwrap();
    assert_eq!(visible.range, request.range);
    assert!(requested_time.is_none() && port.empty());
}

pub(super) fn targeted_edit_point_keys() {
    #[cfg(not(target_arch = "wasm32"))]
    {
        native_visible_range_ignores_the_playhead_form();
        super::program_hd::previews();
    }
    verify_source_relink_controller();
    retained_shortcuts_follow_current_capture();
    marker_shortcuts_select_the_platform_chord();
    marker_navigation_uses_the_current_playhead();
    marker_page_keeps_the_displayed_capture();
    marker_side_lease_checks_policy_and_retires();
    gap_navigation_seeks_only_on_a_current_capture();
    gap_shortcuts::use_the_current_sequence();
    let (mut app, port, ctx) = group_selection_ready(2);
    let group = app.projects.group.as_ref().unwrap().clone();
    let press = |app: &mut WizApp, key, expected| {
        widget_frame(&ctx, key_events(key), |ui| app.timeline_keys(ui, &group));
        assert_eq!(app.projects.forms.preview_at.value().unwrap(), expected);
        assert!(
            port.empty(),
            "A playhead move does not submit a project edit"
        );
    };
    let down = egui::Key::ArrowDown;
    let up = egui::Key::ArrowUp;
    let cut = Rational::new(1, 25).unwrap();
    let end = Rational::new(2, 25).unwrap();
    press(&mut app, down, Rational::ZERO);
    app.projects.timeline_key_scope = true;
    app.projects.forms.preview_at = forms::ExactForm::new("1", "50");
    press(&mut app, down, cut);
    press(&mut app, down, end);
    press(&mut app, down, end);
    press(&mut app, up, cut);
    press(&mut app, up, Rational::ZERO);
    press(&mut app, up, Rational::ZERO);
    press(&mut app, egui::Key::ArrowRight, cut);
    press(&mut app, egui::Key::ArrowLeft, Rational::ZERO);

    let mut text = "Keep the edit-field focus".to_owned();
    text_frame(&ctx, &mut text, Vec::new(), true);
    assert!(ctx.text_edit_focused());
    press(&mut app, down, Rational::ZERO);

    let (mut app, port, ctx) = group_selection_ready(2);
    let group = app.projects.group.as_ref().unwrap().clone();
    app.projects.timeline_key_scope = true;
    let nudge = || {
        [true, false].into_iter().map(|pressed| egui::Event::Key {
            key: egui::Key::ArrowRight,
            physical_key: None,
            pressed,
            repeat: false,
            modifiers: egui::Modifiers {
                shift: true,
                ..egui::Modifiers::COMMAND
            },
        })
    };
    let composing = egui::Event::Ime(egui::ImeEvent::Preedit {
        text: "かな".into(),
        active_range_chars: Some(0..2),
    });
    widget_frame(
        &ctx,
        std::iter::once(composing).chain(nudge()).collect(),
        |ui| app.timeline_keys(ui, &group),
    );
    widget_frame(&ctx, nudge().collect(), |ui| app.timeline_keys(ui, &group));
    assert!(
        port.empty(),
        "IME composition protects even after input has kept its pending key"
    );
    widget_frame(
        &ctx,
        vec![egui::Event::Ime(egui::ImeEvent::Commit("仮名".into()))],
        |ui| app.timeline_keys(ui, &group),
    );
    widget_frame(&ctx, nudge().collect(), |ui| app.timeline_keys(ui, &group));
    let (request, _) = port.pop();
    assert_eq!(request.command.id, "clips.move");
    assert_eq!(
        request.params,
        json!({"clip_ids":[selected_clip_id(0)],"delta":{"num":"1","den":"5"},"collision":"reject","link_policy":"expand"})
    );
    assert_eq!(
        request.project.unwrap().expected_revision.as_deref(),
        Some("1")
    );
}

fn retained_shortcuts_follow_current_capture() {
    use nw_domain::shortcuts;
    let (mut empty, port, ctx) = boot();
    empty.load_retained_project_shortcuts(&ctx);
    assert!(
        port.empty(),
        "Opening the application must not start a shortcut read"
    );

    let (mut app, port, ctx) = group_selection_ready(2);
    app.projects.timeline_key_scope = true;
    let initial_sequence = app.sequence;
    app.load_retained_project_shortcuts(&ctx);
    let (request, reply) = port.pop();
    assert_eq!(request.command.id, shortcuts::INSPECT);
    assert!(request.project.is_none());
    assert_eq!(app.sequence, initial_sequence);
    assert!(app.pending.is_none() && !app.waiting);
    let group = app.projects.group.clone().unwrap();
    widget_frame(&ctx, key_events(egui::Key::ArrowDown), |ui| {
        app.timeline_keys(ui, &group)
    });
    assert_eq!(
        app.projects.forms.preview_at.value().unwrap(),
        Rational::ZERO
    );

    let overrides = shortcuts::Keymap {
        overrides: vec![shortcuts::Override {
            action: shortcuts::Action::NextEdit,
            chord: Some(shortcuts::Chord {
                key: shortcuts::Key::M,
                command: false,
                alt: false,
                shift: false,
            }),
        }],
    };
    let view = |revision| {
        serde_json::to_value(shortcuts::View::new(Revision(revision), overrides.clone())).unwrap()
    };
    reply(Ok(Response::success(&request.request_id, view(1))));
    app.load_retained_project_shortcuts(&ctx);
    widget_frame(&ctx, key_events(egui::Key::M), |ui| {
        app.timeline_keys(ui, &group)
    });
    assert_eq!(
        app.projects.forms.preview_at.value().unwrap(),
        Rational::new(1, 25).unwrap()
    );
    assert!(
        port.empty(),
        "An accepted keymap is loaded once and key navigation needs no write"
    );

    let (mut app, port, ctx) = group_selection_ready(2);
    app.projects.timeline_key_scope = true;
    app.load_retained_project_shortcuts(&ctx);
    let (old_request, old_reply) = port.pop();
    let current = Arc::make_mut(app.projects.group.as_mut().unwrap());
    current.key.generation += 1;
    old_reply(Ok(Response::success(&old_request.request_id, view(7))));
    app.load_retained_project_shortcuts(&ctx);
    let (current_request, current_reply) = port.pop();
    assert_ne!(old_request.request_id, current_request.request_id);
    current_reply(Ok(Response::error(
        &current_request.request_id,
        nw_domain::DomainError::new("PERMISSION_DENIED", "Fixture denies shortcuts"),
    )));
    app.load_retained_project_shortcuts(&ctx);
    app.load_retained_project_shortcuts(&ctx);
    let group = app.projects.group.clone().unwrap();
    widget_frame(&ctx, key_events(egui::Key::M), |ui| {
        app.timeline_keys(ui, &group)
    });
    assert_eq!(
        app.projects.forms.preview_at.value().unwrap(),
        Rational::ZERO
    );
    widget_frame(&ctx, key_events(egui::Key::ArrowDown), |ui| {
        app.timeline_keys(ui, &group)
    });
    assert_eq!(
        app.projects.forms.preview_at.value().unwrap(),
        Rational::new(1, 25).unwrap()
    );
    assert!(port.empty());

    let (mut app, port, ctx) = group_selection_ready(2);
    app.load_retained_project_shortcuts(&ctx);
    let (request, reply) = port.pop();
    app.projects
        .shortcuts
        .accept(view(2), Some("accepted-settings"), true)
        .unwrap();
    reply(Ok(Response::success(&request.request_id, view(1))));
    app.load_retained_project_shortcuts(&ctx);
    assert!(app.projects.shortcuts.accept(view(1), None, false).is_err());
    assert!(port.empty());
}

pub(super) fn live_viewport_pages_the_captured_projection() {
    use nw_domain::{
        projects::EntityId,
        viewport::{self, Ack, Attachment, State},
    };
    let (mut app, port, ctx) = group_selection_ready(2);
    let group = app.projects.group.clone().unwrap();
    let state: State = nw_domain::commands::parse(json!({
        "session_id":"10000000-0000-4000-8000-000000000099",
        "session_generation":"4","session_revision":"0","project_id":PROJECT,
        "project_revision":"1","sequence_id":SELECT_SEQUENCE,"range":group.view.range,
        "viewport_width":800,"time_scale":{"num":"1","den":"100"},
    }))
    .unwrap();
    app.open_live_viewport(&group, 800, &ctx);
    let opened = port.complete(json!(state));
    assert_eq!(opened.command.id, viewport::OPEN);
    assert_eq!(opened.project.unwrap().id, PROJECT);
    assert_eq!(opened.params["project_revision"], "1");
    app.update_live_viewport(&group, &ctx);
    let control = EntityId::parse("10000000-0000-4000-8000-000000000088").unwrap();
    let attached = port.complete(json!(Attachment {
        state: state.clone(),
        control_stream_id: control.clone(),
        next_control_sequence: Revision(1),
    }));
    assert_eq!(attached.command.id, viewport::ATTACH);
    assert_eq!(attached.params["session_id"], state.session_id.as_str());
    app.update_live_viewport(&group, &ctx);
    app.page_live_viewport(1, &ctx);
    let range = TimeRange {
        start: Rational::new(8, 1).unwrap(),
        end: Rational::new(16, 1).unwrap(),
    };
    let page = port.complete(json!(Ack {
        state: State {
            range,
            session_revision: Revision(1),
            ..state
        },
        control_stream_id: control.clone(),
        applied_control_sequence: Revision(1),
    }));
    assert_eq!(page.command.id, viewport::PAGE);
    assert!(
        page.project.is_none() && page.replay_scope.is_none() && page.idempotency_key.is_none()
    );
    assert_eq!(page.params["expected_session_revision"], "0");
    assert_eq!(page.params["control_stream_id"], control.as_str());
    assert_eq!(page.params["control_sequence"], "1");
    app.update_live_viewport(&group, &ctx);
    assert_eq!(app.projects.forms.range().unwrap(), range);
    assert!(
        matches!(&app.projects.navigation, Some(Navigation::Open(view)) if view.range == range)
    );
    assert_eq!(port.pop().0.command.id, "projects.list");
}

pub(super) fn follow_viewport_validates_owner_state_before_painting() {
    use nw_domain::{
        projects::EntityId,
        viewport::{self, Attachment, State},
    };
    let (mut app, port, ctx) = group_selection_ready(2);
    let group = app.projects.group.clone().unwrap();
    let state: State = nw_domain::commands::parse(json!({
        "session_id":"10000000-0000-4000-8000-000000000099",
        "session_generation":"4","session_revision":"2","project_id":PROJECT,
        "project_revision":"1","sequence_id":SELECT_SEQUENCE,
        "range":{"start":{"num":"8","den":"1"},"end":{"num":"16","den":"1"}},
        "viewport_width":800,"time_scale":{"num":"1","den":"100"},
    }))
    .unwrap();
    let session = state.session_id.as_str();
    let unrelated = EntityId::parse("10000000-0000-4000-8000-000000000088").unwrap();
    app.follow_live_viewport("invalid session ID", &ctx);
    assert!(port.empty());

    for rejected in [
        State {
            session_id: unrelated.clone(),
            ..state.clone()
        },
        State {
            project_revision: Revision(2),
            ..state.clone()
        },
        State {
            sequence_id: unrelated.clone(),
            ..state.clone()
        },
    ] {
        app.follow_live_viewport(session, &ctx);
        let inspect = port.complete(json!(rejected));
        assert_eq!(inspect.command.id, viewport::INSPECT);
        assert_eq!(inspect.params, json!({"session_id":session}));
        assert!(inspect.project.is_none());
        app.update_live_viewport(&group, &ctx);
        assert!(app.project_ready() && port.empty());
    }

    app.follow_live_viewport(session, &ctx);
    assert_eq!(port.complete(json!(state)).command.id, viewport::INSPECT);
    app.update_live_viewport(&group, &ctx);
    assert!(app.project_ready());
    assert_eq!(app.projects.forms.range().unwrap(), group.view.range);
    let attach = port.complete(json!(Attachment {
        state: state.clone(),
        control_stream_id: unrelated.clone(),
        next_control_sequence: Revision(1),
    }));
    assert_eq!(attach.command.id, viewport::ATTACH);
    assert_eq!(attach.params, json!({"session_id":session}));
    assert!(attach.project.is_none());
    app.update_live_viewport(&group, &ctx);
    assert_eq!(app.projects.forms.range().unwrap(), state.range);
    assert!(
        matches!(&app.projects.navigation, Some(Navigation::Open(view)) if view.range == state.range)
    );
    assert_eq!(port.pop().0.command.id, "projects.list");
    app.stop_live_viewport();
    let (detach, reply) = port.pop();
    assert_eq!(detach.command.id, viewport::DETACH);
    assert_eq!(
        detach.params,
        json!({"session_id":session,"session_generation":"4",
            "sequence_id":SELECT_SEQUENCE,"control_stream_id":unrelated})
    );
    assert!(detach.project.is_none() && detach.replay_scope.is_none());
    reply(Err("Could not reach the owner".into()));
    app.stop_live_viewport();
    assert!(port.empty(), "Stopping again must not reuse the controller");
}
