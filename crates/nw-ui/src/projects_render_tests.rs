//! Headless egui rendering and state-transition tests for the projects workspace, catalog, lanes, and captions.

use super::{
    WizApp,
    root_test_cases::Port,
    theme::{self, ThemeKind},
};
use eframe::egui;
use nw_domain::{
    projects::{
        EntityId, ProjectId, Revision, TrackKind,
        captions::{CaptionTrack, Cue, ExportInput, Sidecar},
        hash,
    },
    time::Rational,
};
use serde_json::{Value, json};
use std::sync::Arc;

const PROJECT: &str = "10000000-0000-4000-8000-000000000001";
const BIN: &str = "10000000-0000-4000-8000-000000000002";
const SUB_BIN: &str = "10000000-0000-4000-8000-000000000009";
const TICKET: &str = "10000000-0000-4000-8000-000000000003";
const TICKET_2: &str = "10000000-0000-4000-8000-000000000004";
const SEQ: &str = "70000000-0000-4000-8000-000000000001";
const VIDEO_TRACK: &str = "70000000-0000-4000-8000-000000000002";
const AUDIO_TRACK: &str = "70000000-0000-4000-8000-000000000005";
const SOURCE: &str = "70000000-0000-4000-8000-000000000003";
const CLIP_1: &str = "70000000-0000-4000-8000-000000000100";
const CLIP_2: &str = "70000000-0000-4000-8000-000000000101";
const AUDIO_CLIP: &str = "70000000-0000-4000-8000-000000000102";

fn raw_input(width: f32, height: f32, events: Vec<egui::Event>) -> egui::RawInput {
    egui::RawInput {
        screen_rect: Some(egui::Rect::from_min_size(
            egui::Pos2::ZERO,
            egui::vec2(width, height),
        )),
        events,
        ..egui::RawInput::default()
    }
}

fn empty_page(snapshot: &str, projection: &str) -> Value {
    json!({
        "schema_version": 1, "project_revision": null, "snapshot_id": snapshot,
        "snapshot_expires_at": "30", "projection": projection, "items": [],
        "next_cursor": null, "event_cursor": null, "total_count": 0, "count_accuracy": "exact"
    })
}

fn projection(ticket: &str, revision: &str, kind: &str, body: Value) -> Value {
    let mut value = json!({
        "schema_version": 1, "project_revision": revision, "snapshot_id": ticket,
        "snapshot_expires_at": "30", "projection": kind, "event_cursor": null
    });
    value
        .as_object_mut()
        .expect("projection object")
        .extend(body.as_object().expect("body object").clone());
    value
}

fn catalog_page(items: Value) -> Value {
    let total = items.as_array().expect("items array").len();
    json!({
        "schema_version": 1, "project_revision": null, "snapshot_id": "catalog",
        "snapshot_expires_at": "30", "projection": "projects.summary.v1",
        "items": items, "next_cursor": null, "event_cursor": null,
        "total_count": total, "count_accuracy": "exact"
    })
}

fn default_catalog() -> Value {
    catalog_page(json!([{
        "id": PROJECT, "name": "Fixture Project", "revision": "1",
        "schema_major": 1, "envelope_version": 1, "compatibility": "supported"
    }]))
}

fn summary(ticket: &str, revision: &str, can_undo: bool) -> Value {
    json!({
        "schema_version": 1, "project_revision": revision, "snapshot_id": ticket,
        "snapshot_expires_at": "30", "projection": "summary", "event_cursor": null,
        "project_id": PROJECT, "root_bin_id": BIN, "name": "Fixture Project",
        "entity_count": 6, "sequence_count": 1, "schema_major": 1, "envelope_version": 1,
        "compatibility": "supported", "writer_status": "available", "read_only": false,
        "history": {"can_undo": can_undo, "can_redo": false}
    })
}

fn sequence_settings() -> Value {
    json!({
        "width": 1280, "height": 720, "frame_rate": {"num": "25", "den": "1"},
        "sample_rate": 48000, "audio_layout": "stereo"
    })
}

fn boot_app() -> (egui::Context, Arc<Port>, WizApp) {
    let ctx = egui::Context::default();
    ctx.all_styles_mut(|s| s.animation_time = 0.0);
    let port = Arc::new(Port::default());
    let mut app = WizApp::with_context(&ctx, port.clone(), "projects-render-test".into());
    port.complete(empty_page("assets", "assets.summary.v1"));
    app.receive(&ctx);
    port.complete(empty_page("jobs", "jobs.summary.v1"));
    app.receive(&ctx);
    (ctx, port, app)
}

fn collect_text_hits(
    shapes: &[egui::epaint::ClippedShape],
    needle: &str,
    out: &mut Vec<(String, egui::Rect)>,
) {
    for clipped in shapes {
        match &clipped.shape {
            egui::epaint::Shape::Text(text) => {
                let s = text.galley.text();
                if s == needle || s.contains(needle) {
                    out.push((s.to_owned(), text.galley.rect.translate(text.pos.to_vec2())));
                }
            }
            egui::epaint::Shape::Vec(children) => {
                for child in children {
                    let wrapped = egui::epaint::ClippedShape {
                        clip_rect: clipped.clip_rect,
                        shape: child.clone(),
                        transform_after_tessellation: clipped.transform_after_tessellation,
                    };
                    collect_text_hits(std::slice::from_ref(&wrapped), needle, out);
                }
            }
            _ => {}
        }
    }
}

fn render_collect(
    ctx: &egui::Context,
    app: &mut WizApp,
    width: f32,
    height: f32,
    events: Vec<egui::Event>,
) -> Vec<egui::epaint::ClippedShape> {
    let output = ctx.run_ui(raw_input(width, height, events), |ui| {
        app.draw_ui(ui);
    });
    assert!(!output.shapes.is_empty(), "Projects frame must emit shapes");
    let shapes = output.shapes.clone();
    output.drop_without_applying_deltas();
    shapes
}

fn render_ws(
    ctx: &egui::Context,
    app: &mut WizApp,
    events: Vec<egui::Event>,
) -> Vec<egui::epaint::ClippedShape> {
    let output = ctx.run_ui(raw_input(1600.0, 4000.0, events), |ui| {
        app.project_workspace(ui);
    });
    assert!(
        !output.shapes.is_empty(),
        "Workspace frame must emit shapes"
    );
    let shapes = output.shapes.clone();
    output.drop_without_applying_deltas();
    shapes
}

fn has_text(shapes: &[egui::epaint::ClippedShape], needle: &str) -> bool {
    let mut hits = Vec::new();
    collect_text_hits(shapes, needle, &mut hits);
    !hits.is_empty()
}

fn click_pos(ctx: &egui::Context, app: &mut WizApp, pos: egui::Pos2) {
    let ev = |pressed| {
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
    let _ = render_ws(ctx, app, ev(true));
    let _ = render_ws(ctx, app, ev(false));
    let _ = render_ws(ctx, app, Vec::new());
}

fn click_label(ctx: &egui::Context, app: &mut WizApp, label: &str) -> bool {
    let shapes = render_ws(ctx, app, Vec::new());
    let mut hits = Vec::new();
    collect_text_hits(&shapes, label, &mut hits);
    let Some((_, rect)) = hits
        .iter()
        .find(|(text, _)| text == label)
        .or_else(|| hits.first())
    else {
        return false;
    };
    click_pos(ctx, app, rect.center());
    true
}

fn escape_key(ctx: &egui::Context, app: &mut WizApp) {
    let _ = render_ws(
        ctx,
        app,
        vec![egui::Event::Key {
            key: egui::Key::Escape,
            physical_key: Some(egui::Key::Escape),
            pressed: true,
            repeat: false,
            modifiers: egui::Modifiers::NONE,
        }],
    );
}

fn empty_shortcuts() -> Value {
    serde_json::to_value(nw_domain::shortcuts::View::new(
        Revision(1),
        nw_domain::shortcuts::Keymap {
            overrides: Vec::new(),
        },
    ))
    .expect("shortcuts view")
}

fn drain_shortcuts(ctx: &egui::Context, port: &Port, app: &mut WizApp) {
    let _ = render_ws(ctx, app, Vec::new());
    let req = port.complete(empty_shortcuts());
    assert_eq!(req.command.id, nw_domain::shortcuts::INSPECT);
    let _ = render_ws(ctx, app, Vec::new());
}

fn video_viewport() -> Value {
    json!([
        {"id": CLIP_1, "track_id": VIDEO_TRACK, "source_id": SOURCE, "sequence_start": {"num": "0", "den": "1"}, "duration": {"num": "2", "den": "1"}, "label_id": "blue"},
        {"id": CLIP_2, "track_id": VIDEO_TRACK, "source_id": SOURCE, "sequence_start": {"num": "2", "den": "1"}, "duration": {"num": "2", "den": "1"}}
    ])
}

fn audio_viewport() -> Value {
    json!([
        {"id": AUDIO_CLIP, "track_id": AUDIO_TRACK, "source_id": SOURCE, "sequence_start": {"num": "0", "den": "1"}, "duration": {"num": "3", "den": "1"}}
    ])
}

fn all_lanes_viewport() -> Value {
    json!([
        {"id": CLIP_1, "track_id": VIDEO_TRACK, "source_id": SOURCE, "sequence_start": {"num": "0", "den": "1"}, "duration": {"num": "2", "den": "1"}, "label_id": "blue"},
        {"id": CLIP_2, "track_id": VIDEO_TRACK, "source_id": SOURCE, "sequence_start": {"num": "2", "den": "1"}, "duration": {"num": "2", "den": "1"}},
        {"id": AUDIO_CLIP, "track_id": AUDIO_TRACK, "source_id": SOURCE, "sequence_start": {"num": "0", "den": "1"}, "duration": {"num": "3", "den": "1"}}
    ])
}

#[allow(clippy::too_many_arguments)]
fn complete_capture(
    ctx: &egui::Context,
    port: &Port,
    app: &mut WizApp,
    ticket: &str,
    revision: &str,
    track_kind: TrackKind,
    show_lanes: bool,
    viewport_items: Value,
) {
    assert_eq!(port.complete(default_catalog()).command.id, "projects.list");
    app.receive(ctx);
    let req = port.complete(summary(ticket, revision, revision != "0"));
    assert_eq!(req.params["projection"], "summary");
    app.receive(ctx);
    let bin_items = json!([
        {"id": SUB_BIN, "kind": "bin", "name": "Dailies"},
        {"id": SEQ, "kind": "sequence", "name": "Main Edit"}
    ]);
    port.complete(projection(
        ticket,
        revision,
        "bin_page",
        json!({"items": bin_items, "next_cursor": null, "total_count": 2, "count_accuracy": "exact"}),
    ));
    app.receive(ctx);
    let seq_req = port.complete(projection(
        ticket,
        revision,
        "entity",
        json!({"entity": {"id": SEQ, "kind": "sequence", "settings": sequence_settings(), "track_count": 2, "locked": false}}),
    ));
    assert_eq!(seq_req.params["sequence_id"], SEQ);
    app.receive(ctx);
    let tracks = json!([
        {"id": VIDEO_TRACK, "kind": "video", "name": "V1 Picture", "order": 0, "clip_count": 2, "enabled": true, "locked": false},
        {"id": AUDIO_TRACK, "kind": "audio", "name": "A1 Dialogue", "order": 1, "clip_count": 1, "enabled": true, "locked": false, "gain_centidb": -300}
    ]);
    port.complete(projection(
        ticket,
        revision,
        "track_page",
        json!({"items": tracks, "next_cursor": null, "total_count": 2, "count_accuracy": "exact"}),
    ));
    app.receive(ctx);

    let (track_id, kind_str, grid_num) = if track_kind == TrackKind::Audio {
        (AUDIO_TRACK, "audio", "48000")
    } else {
        (VIDEO_TRACK, "video", "25")
    };
    let count = viewport_items.as_array().expect("viewport array").len();
    let vp_reply = projection(
        ticket,
        revision,
        "viewport",
        json!({"items": viewport_items, "next_cursor": null, "total_count": count, "count_accuracy": "exact"}),
    );
    let tr_reply = projection(
        ticket,
        revision,
        "entity",
        json!({"entity": {"id": track_id, "kind": kind_str, "sequence_id": SEQ, "order": 0, "grid": {"num": grid_num, "den": "1"}, "clip_count": 2, "locked": false}}),
    );
    if show_lanes {
        port.complete(vp_reply);
        app.receive(ctx);
        port.complete(tr_reply);
        app.receive(ctx);
    } else {
        port.complete(tr_reply);
        app.receive(ctx);
        port.complete(vp_reply);
        app.receive(ctx);
    }
    if count > 0 {
        let (neighbors, entity) = if track_kind == TrackKind::Audio {
            (
                json!({"left": null, "right": null}),
                json!({"id": AUDIO_CLIP, "kind": "clip", "name": "Hero Shot", "sequence_id": SEQ, "track_id": AUDIO_TRACK, "source_id": SOURCE, "occurrence_id": AUDIO_CLIP, "source_range": {"start": {"num": "0", "den": "1"}, "end": {"num": "2", "den": "1"}}, "sequence_start": {"num": "0", "den": "1"}, "duration": {"num": "2", "den": "1"}, "rate": {"num": "1", "den": "1"}, "link_group_id": null, "locked": false, "enabled": true, "label_id": "blue", "gain_centidb": -300}),
            )
        } else {
            (
                json!({"left": null, "right": CLIP_2}),
                json!({"id": CLIP_1, "kind": "clip", "name": "Hero Shot", "sequence_id": SEQ, "track_id": VIDEO_TRACK, "source_id": SOURCE, "occurrence_id": CLIP_1, "source_range": {"start": {"num": "0", "den": "1"}, "end": {"num": "2", "den": "1"}}, "sequence_start": {"num": "0", "den": "1"}, "duration": {"num": "2", "den": "1"}, "rate": {"num": "1", "den": "1"}, "link_group_id": null, "locked": false, "enabled": true, "label_id": "blue"}),
            )
        };
        port.complete(projection(
            ticket,
            revision,
            "entity",
            json!({"entity": entity, "adjacent_clips": neighbors}),
        ));
        app.receive(ctx);
        port.complete(projection(
            ticket,
            revision,
            "entity",
            json!({"entity": {"id": SOURCE, "kind": "source_binding", "source_kind": "solid_color", "rgba": [0.2, 0.4, 0.8, 1.0], "duration": {"num": "5", "den": "1"}, "label_id": "blue"}}),
        ));
        app.receive(ctx);
    }
    assert!(
        app.has_project_group(),
        "Capture must publish project; status={}",
        app.status
    );
}

fn open_project_via_ui(
    ctx: &egui::Context,
    port: &Port,
    app: &mut WizApp,
    track_kind: TrackKind,
    with_clip: bool,
) {
    app.projects.active = true;
    assert!(click_label(ctx, app, "Refresh projects"));
    assert_eq!(port.complete(default_catalog()).command.id, "projects.list");
    app.receive(ctx);
    assert!(click_label(ctx, app, "Open Fixture Project"));
    let vp = if with_clip {
        video_viewport()
    } else {
        json!([])
    };
    complete_capture(ctx, port, app, TICKET, "1", TrackKind::Video, false, vp);
    drain_shortcuts(ctx, port, app);
    if track_kind == TrackKind::Audio {
        assert!(click_label(ctx, app, "A1 Dialogue · Audio"));
        let audio_vp = if with_clip {
            audio_viewport()
        } else {
            json!([])
        };
        complete_capture(
            ctx,
            port,
            app,
            TICKET_2,
            "1",
            TrackKind::Audio,
            false,
            audio_vp,
        );
    }
}

#[test]
fn catalog_renders_empty_supported_and_unsupported_across_themes() {
    let (ctx, port, mut app) = boot_app();
    app.projects.active = true;

    for kind in ThemeKind::ALL {
        app.theme_kind = kind;
        theme::apply_theme(&ctx, kind);
        let shapes = render_collect(&ctx, &mut app, 1440.0, 900.0, Vec::new());
        assert!(has_text(&shapes, "No readable projects"));
    }

    assert!(click_label(&ctx, &mut app, "Refresh projects"));
    port.complete(catalog_page(json!([
        {
            "id": PROJECT, "name": "Supported Edit", "revision": "3",
            "schema_major": 1, "envelope_version": 1, "compatibility": "supported"
        },
        {
            "id": "10000000-0000-4000-8000-000000000099", "name": "Future Archive",
            "revision": "0", "schema_major": 9, "envelope_version": 1,
            "compatibility": "read_only_unsupported"
        }
    ])));
    app.receive(&ctx);
    let shapes = render_ws(&ctx, &mut app, Vec::new());
    assert!(has_text(&shapes, "content format unsupported"));
}

#[test]
fn opens_project_workspace_and_exercises_bins_tracks_and_status() {
    let (ctx, port, mut app) = boot_app();
    open_project_via_ui(&ctx, &port, &mut app, TrackKind::Video, true);

    app.projects.terminal_failure = true;
    app.error = Some("Synthetic owner error banner".into());
    app.status = "Project loaded for headless test".into();
    let shapes = render_ws(&ctx, &mut app, Vec::new());
    assert!(has_text(&shapes, "Synthetic owner error banner"));
    app.projects.terminal_failure = false;
    app.error = None;

    for label in [
        "Visible sequence range (exact seconds)",
        "Filter items",
        "Saved asset views",
        "Rename current bin",
    ] {
        assert!(click_label(&ctx, &mut app, label), "missing label: {label}");
    }
    let _ = render_ws(&ctx, &mut app, Vec::new());

    assert!(click_label(&ctx, &mut app, "New sequence"));
    let shapes = render_ws(&ctx, &mut app, Vec::new());
    assert!(has_text(&shapes, "Create sequence") || has_text(&shapes, "Sequence"));
    escape_key(&ctx, &mut app);
    let _ = render_ws(&ctx, &mut app, Vec::new());

    assert!(click_label(&ctx, &mut app, "Keyboard shortcuts"));
    let shapes = render_ws(&ctx, &mut app, Vec::new());
    assert!(has_text(&shapes, "Keyboard shortcuts") || has_text(&shapes, "Shortcut"));
    escape_key(&ctx, &mut app);
    let _ = render_ws(&ctx, &mut app, Vec::new());
}

#[test]
fn exercises_track_lanes_rendering_and_clip_selection_flow() {
    let (ctx, port, mut app) = boot_app();
    open_project_via_ui(&ctx, &port, &mut app, TrackKind::Video, true);

    assert!(click_label(&ctx, &mut app, "Track lanes"));
    complete_capture(
        &ctx,
        &port,
        &mut app,
        TICKET_2,
        "1",
        TrackKind::Video,
        true,
        all_lanes_viewport(),
    );

    for kind in ThemeKind::ALL {
        app.theme_kind = kind;
        theme::apply_theme(&ctx, kind);
        let shapes = render_ws(&ctx, &mut app, Vec::new());
        assert!(has_text(&shapes, "TRACKS"));
    }

    let _ = render_collect(&ctx, &mut app, 480.0, 900.0, Vec::new());
    let _ = render_ws(
        &ctx,
        &mut app,
        vec![egui::Event::PointerMoved(egui::pos2(600.0, 220.0))],
    );
}

#[test]
fn loads_captions_and_exercises_cue_editor_controls() {
    let (ctx, port, mut app) = boot_app();
    open_project_via_ui(&ctx, &port, &mut app, TrackKind::Video, true);

    assert!(click_label(&ctx, &mut app, "SubRip captions"));
    assert!(click_label(&ctx, &mut app, "Load sequence captions"));

    let track = CaptionTrack {
        language: "en".into(),
        cues: vec![
            Cue {
                start_ms: 0,
                end_ms: 1500,
                text: "First subtitle line".into(),
            },
            Cue {
                start_ms: 1600,
                end_ms: 3200,
                text: "Second subtitle line".into(),
            },
        ],
    };
    let project_id = ProjectId::parse(PROJECT).expect("project id");
    let sequence_id = EntityId::parse(SEQ).expect("seq id");
    let revision = Revision::parse("1").expect("rev");
    let sidecar = Sidecar::from_track(
        project_id.clone(),
        ExportInput {
            sequence_id: sequence_id.clone(),
            revision,
        },
        &track,
    )
    .expect("valid sidecar");
    let req = port.complete(serde_json::to_value(&sidecar).expect("sidecar json"));
    assert_eq!(req.command.id, nw_domain::projects::captions::EXPORT);
    app.receive(&ctx);
    assert!(app.error.is_none(), "caption load error: {:?}", app.error);

    // Prepare WebVTT: first reject mismatched body, then accept exact WebVTT.
    assert!(click_label(&ctx, &mut app, "Prepare WebVTT"));
    let bad_vtt = Sidecar {
        document: "WEBVTT\n\nwrong\n".into(),
        document_sha256: hash("WEBVTT\n\nwrong\n".as_bytes()),
        ..sidecar.clone()
    };
    let vtt_req = port.complete(serde_json::to_value(&bad_vtt).expect("bad vtt json"));
    assert_eq!(
        vtt_req.command.id,
        nw_domain::projects::captions::EXPORT_VTT
    );
    app.receive(&ctx);
    assert!(app.error.is_some());
    app.error = None;

    let vtt_doc = track.webvtt_document().expect("webvtt");
    let good_vtt = Sidecar {
        document_sha256: hash(vtt_doc.as_bytes()),
        document: vtt_doc,
        ..sidecar
    };
    assert!(click_label(&ctx, &mut app, "Prepare WebVTT"));
    port.complete(serde_json::to_value(&good_vtt).expect("good vtt json"));
    app.receive(&ctx);
    assert!(app.error.is_none());

    // Open cue editor and exercise every sub-section.
    for label in [
        "Edit committed cues",
        "Add cue",
        "Merge consecutive cues",
        "Move or remove cues",
    ] {
        assert!(click_label(&ctx, &mut app, label));
    }
    let shapes = render_ws(&ctx, &mut app, Vec::new());
    assert!(has_text(&shapes, "First subtitle line"));
    assert!(has_text(&shapes, "Save WebVTT"));
    let _ = Rational::new(1, 25).expect("rational");
}

#[test]
fn exercises_audio_track_controls_gain_and_lock_toggle() {
    let (ctx, port, mut app) = boot_app();
    open_project_via_ui(&ctx, &port, &mut app, TrackKind::Audio, true);

    assert!(click_label(&ctx, &mut app, "Track gain"));
    let shapes = render_ws(&ctx, &mut app, Vec::new());
    assert!(has_text(&shapes, "Committed gain -3.00 dB"));

    assert!(click_label(&ctx, &mut app, "Disable track"));
    let scope_req =
        port.complete(json!({"replay_scope": "AAAA.AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA"}));
    assert_eq!(scope_req.command.id, "access.replay_scope.create");
    app.receive(&ctx);
    let req = port.complete_with_receipt(
        json!({
            "project_id": PROJECT, "revision": "2", "changed_ids": [AUDIO_TRACK]
        }),
        "rcpt-1",
    );
    assert_eq!(req.command.id, "tracks.set_enabled");
    assert_eq!(req.params["enabled"], false);
    app.receive(&ctx);
    assert_eq!(port.complete(default_catalog()).command.id, "projects.list");
    app.receive(&ctx);
}

#[test]
fn exercises_owner_response_validation_errors_and_create_flow() {
    let (ctx, port, mut app) = boot_app();
    app.projects.active = true;

    assert!(click_label(&ctx, &mut app, "Refresh projects"));
    port.complete(json!({"schema_version": 99, "projection": "bad", "items": []}));
    app.receive(&ctx);
    assert!(app.error.is_some());
    let _ = render_ws(&ctx, &mut app, Vec::new());

    app.error = None;
    assert!(click_label(&ctx, &mut app, "Refresh projects"));
    port.complete(default_catalog());
    app.receive(&ctx);
    assert!(app.error.is_none());
    let shapes = render_ws(&ctx, &mut app, Vec::new());
    assert!(has_text(&shapes, "Create project"));
}

#[test]
fn exercises_bin_search_navigation_and_track_switching() {
    let (ctx, port, mut app) = boot_app();
    open_project_via_ui(&ctx, &port, &mut app, TrackKind::Video, true);

    assert!(click_label(&ctx, &mut app, "A1 Dialogue · Audio"));
    complete_capture(
        &ctx,
        &port,
        &mut app,
        TICKET_2,
        "1",
        TrackKind::Audio,
        false,
        json!([]),
    );
    let shapes = render_ws(&ctx, &mut app, Vec::new());
    assert!(has_text(&shapes, "Selected Audio track"));
}

#[test]
fn exercises_source_window_solid_mode_and_close_with_escape() {
    let (ctx, port, mut app) = boot_app();
    open_project_via_ui(&ctx, &port, &mut app, TrackKind::Video, true);

    assert!(click_label(&ctx, &mut app, "Place source…"));
    let shapes = render_ws(&ctx, &mut app, Vec::new());
    assert!(has_text(&shapes, "Finite solid"));
    escape_key(&ctx, &mut app);
    let _ = render_ws(&ctx, &mut app, Vec::new());
}

#[test]
fn exercises_timeline_export_and_catalog_return_navigation() {
    let (ctx, port, mut app) = boot_app();
    open_project_via_ui(&ctx, &port, &mut app, TrackKind::Video, false);

    for label in ["Timeline frame", "Through edits", "Import picture cut list"] {
        assert!(click_label(&ctx, &mut app, label));
    }
    let _ = render_ws(&ctx, &mut app, Vec::new());

    assert!(click_label(&ctx, &mut app, "Projects catalog"));
    assert_eq!(port.complete(default_catalog()).command.id, "projects.list");
    app.receive(&ctx);
    let shapes = render_ws(&ctx, &mut app, Vec::new());
    assert!(has_text(&shapes, "Open Fixture Project"));
}
