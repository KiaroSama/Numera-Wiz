//! Verify the shared gap keyboard path before egui filters repeats.
use super::*;

pub(super) fn use_the_current_sequence() {
    use egui::{Key, Modifiers};
    use nw_domain::projects::gap_navigation::{COMMAND, Direction};
    let (mut app, port, ctx) = group_selection_ready(2);
    let group = app.projects.group.as_ref().unwrap().clone();
    let origin = Rational::new(1, 1).unwrap();
    app.set_project_playhead(origin);
    let key = |key, physical_key, pressed, modifiers| egui::Event::Key {
        key,
        physical_key,
        pressed,
        repeat: false,
        modifiers,
    };
    let physical = Some(Key::Semicolon);
    let down = |logical, modifiers| key(logical, physical, true, modifiers);
    let up = |logical, modifiers| key(logical, physical, false, modifiers);
    let raw_events = |app: &mut WizApp, events| {
        let mut input = egui::RawInput {
            events,
            ..Default::default()
        };
        eframe::App::raw_input_hook(app, &ctx, &mut input);
        input.events
    };
    let frame = |app: &mut WizApp, events| {
        let events = raw_events(app, events);
        widget_frame(&ctx, events, |ui| app.timeline_keys(ui, &group));
    };
    let verify = |app: &mut WizApp, direction| {
        let (request, reply) = port.pop();
        assert_eq!(request.command.id, COMMAND);
        assert_eq!(
            request.params,
            json!({
                "sequence_id":group.view.sequence,"revision":group.key.revision,
                "at":origin,"direction":direction,
            })
        );
        let project = request.project.as_ref().unwrap();
        assert_eq!(project.id, group.key.project);
        assert!(project.expected_revision.is_none());
        assert!(request.replay_scope.is_none() && request.idempotency_key.is_none());
        reply(Ok(Response::success(
            &request.request_id,
            json!({
                "project_id":group.key.project,"selection":request.params,"gap":null,
            }),
        )));
        app.receive(&ctx);
        assert!(port.empty());
    };

    let shifted = || down(Key::Colon, Modifiers::SHIFT);
    let unshifted_up = || up(Key::Semicolon, Modifiers::NONE);
    frame(&mut app, vec![shifted(), unshifted_up()]);
    assert!(
        port.empty(),
        "Only the active timeline receives gap shortcuts"
    );
    app.projects.timeline_key_scope = true;
    frame(&mut app, vec![shifted()]);
    verify(&mut app, Direction::Next);
    frame(&mut app, vec![shifted()]);
    assert!(port.empty(), "Holding the key cannot seek twice");
    frame(&mut app, vec![unshifted_up()]);
    assert!(port.empty(), "A release cannot seek");
    frame(&mut app, vec![shifted(), up(Key::Colon, Modifiers::SHIFT)]);
    verify(&mut app, Direction::Next);

    for (logical, modifiers, direction) in [
        (Key::Semicolon, Modifiers::SHIFT, Direction::Next),
        (
            Key::Colon,
            Modifiers {
                ctrl: true,
                command: true,
                ..Modifiers::SHIFT
            },
            Direction::Previous,
        ),
        (
            Key::Colon,
            Modifiers {
                mac_cmd: true,
                command: true,
                ..Modifiers::SHIFT
            },
            Direction::Previous,
        ),
    ] {
        frame(
            &mut app,
            vec![down(logical, modifiers), up(logical, modifiers)],
        );
        verify(&mut app, direction);
    }
    for (logical, physical, modifiers) in [
        (Key::Semicolon, physical, Modifiers::ALT),
        (Key::Semicolon, physical, Modifiers::NONE),
        (Key::Colon, None, Modifiers::SHIFT),
        (Key::Colon, Some(Key::Period), Modifiers::SHIFT),
    ] {
        frame(
            &mut app,
            vec![
                key(logical, physical, true, modifiers),
                key(logical, physical, false, modifiers),
            ],
        );
        assert!(port.empty());
    }
    app.projects.shortcuts.open = true;
    frame(&mut app, vec![shifted(), unshifted_up()]);
    assert!(port.empty(), "The shortcut editor owns input while open");
    app.projects.shortcuts.open = false;
    let composing = egui::Event::Ime(egui::ImeEvent::Preedit {
        text: "かな".into(),
        active_range_chars: Some(0..2),
    });
    frame(&mut app, vec![composing, shifted(), unshifted_up()]);
    assert!(port.empty(), "IME composition takes precedence");
    frame(
        &mut app,
        vec![egui::Event::Ime(egui::ImeEvent::Preedit {
            text: String::new(),
            active_range_chars: None,
        })],
    );

    let mut text = String::new();
    text_frame(&ctx, &mut text, Vec::new(), true);
    assert!(ctx.text_edit_focused());
    frame(&mut app, vec![shifted(), unshifted_up()]);
    assert!(port.empty(), "A focused edit field keeps its keys");
    text_frame(&ctx, &mut text, Vec::new(), true);
    let events = raw_events(
        &mut app,
        vec![shifted(), egui::Event::Text(":".into()), unshifted_up()],
    );
    text_frame(&ctx, &mut text, events, false);
    assert_eq!(text, ":");
}
