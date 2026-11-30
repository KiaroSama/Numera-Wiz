//! Canonical request assertions for both timeline export modes and clip selection.
use super::*;

pub(super) fn cases() {
    selected_clips_drive_shared_edits();
    timeline_export_modes_match_canonical_requests();
}

fn selected_clips_drive_shared_edits() {
    let ids = [selected_clip_id(0), selected_clip_id(1)];
    for (edit, command, fields) in [
        (
            ClipEdit::Move(Rational::new(1, 25).unwrap()),
            "clips.move",
            json!({"delta":{"num":"1","den":"25"},"collision":"reject"}),
        ),
        (
            ClipEdit::Trim {
                head: Rational::ZERO,
                tail: Rational::new(1, 25).unwrap(),
            },
            "clips.trim",
            json!({"head":{"num":"0","den":"1"},"tail":{"num":"1","den":"25"}}),
        ),
        (ClipEdit::Lift, "clips.remove", json!({"mode":"lift"})),
        (
            ClipEdit::SetLocked(true),
            "clips.set_locked",
            json!({"locked":true}),
        ),
        (
            ClipEdit::SetLocked(false),
            "clips.set_locked",
            json!({"locked":false}),
        ),
    ] {
        let (mut app, port, ctx) = group_selection_ready(2);
        app.project_toggle_clip_seed(&ids[1]);
        app.project_toggle_clip_seed(&ids[0]);
        let group = Arc::make_mut(app.projects.group.as_mut().unwrap());
        // An unrelated visible track does not determine the captured seeds' eligibility.
        group.view.track = Some(GROUP_OTHER_TRACK.into());
        group.view.clip = None;
        group.clip = None;
        group.track.as_mut().unwrap().locked = true;
        app.project_edit_clips(edit, &ctx);
        let (request, _) = port.pop();
        let mut expected = fields;
        expected["clip_ids"] = json!(ids);
        expected["link_policy"] = json!("expand");
        assert_eq!(request.command.id, command);
        assert_eq!(request.params, expected);
        let project = request.project.unwrap();
        assert_eq!(project.id, PROJECT);
        assert_eq!(project.expected_revision.as_deref(), Some("1"));
        assert_eq!(request.idempotency_key, Some(request.request_id));
        assert!(app.projects.stale && port.empty());
    }

    let (mut app, port, ctx) = group_selection_ready(2);
    app.project_toggle_clip_seed(&ids[1]);
    app.projects.clip_selection.as_mut().unwrap().revision = "0".into();
    app.project_edit_clips(ClipEdit::Lift, &ctx);
    assert!(
        port.empty(),
        "Stale seeds cannot fall back to an inspected clip"
    );
    app.projects.clip_selection = None;
    app.project_edit_clips(ClipEdit::Lift, &ctx);
    assert_eq!(
        port.pop().0.params,
        json!({"clip_ids":[ids[0]],"mode":"lift","link_policy":"expand"})
    );

    let (mut app, port, ctx) = group_selection_ready(2);
    app.project_toggle_clip_seed(&ids[1]);
    app.project_edit_clips(ClipEdit::Lift, &ctx);
    port.accept(json!({"project_id":PROJECT,"revision":"2","created":{},"changed_ids":[ids[1],SELECT_TRACK]}));
    app.receive(&ctx);
    assert!(matches!(
        &app.projects.navigation,
        Some(Navigation::Open(view)) if view.clip.as_deref() == Some(ids[0].as_str())
    ));
    assert!(app.projects.clip_selection.is_none());
}

fn timeline_export_modes_match_canonical_requests() {
    for (mode, command, contract_fields) in [
        (
            TimelineExportMode::Mixed,
            "timeline.render_mixed",
            json!({"contract_kind":"media_v2"}),
        ),
        (TimelineExportMode::Finite, "timeline.render", json!({})),
    ] {
        let (mut app, port, ctx) = group_selection_ready(2);
        assert_eq!(app.projects.export_mode, TimelineExportMode::Mixed);
        app.projects.export_mode = mode;
        let group = Arc::make_mut(app.projects.group.as_mut().unwrap());
        group.view.range = TimeRange {
            start: Rational::new(2, 5).unwrap(),
            end: Rational::new(6, 5).unwrap(),
        };
        app.review_timeline_export(&ctx);
        let (request, _) = port.pop();
        let mut expected = contract_fields;
        expected["sequence_id"] = json!(SELECT_SEQUENCE);
        expected["revision"] = json!("1");
        expected["range"] = json!({"start":{"num":"2","den":"5"},"end":{"num":"6","den":"5"}});
        expected["output"] = json!({"container":"matroska","video_codec":"ffv1","audio_codec":"pcm_s16le","destination":{"kind":"download"}});
        if mode == TimelineExportMode::Finite {
            expected["output"]["audio"] = json!("silence");
        }
        assert_eq!(request.command.id, command);
        assert_eq!(request.params, expected);
        let project = request.project.unwrap();
        assert_eq!(project.id, PROJECT);
        assert!(project.expected_revision.is_none());
        assert!(request.idempotency_key.is_none() && port.empty());
    }

    let (mut app, port, ctx) = group_selection_ready(2);
    app.mark_project_command_stale(BIN);
    assert!(app.project_ready());
    app.mark_project_command_stale(PROJECT);
    app.review_timeline_export(&ctx);
    assert!(app.projects.stale && port.empty());
}
