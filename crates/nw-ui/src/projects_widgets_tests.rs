//! Headless egui tests for clip editing, effects draft panel, program preview, source patching, and markers.

use super::{
    WizApp,
    root_test_cases::Port,
    theme::{self, ThemeKind},
};
use base64::{Engine as _, engine::general_purpose::STANDARD};
use eframe::egui;
use nw_domain::{
    preview::{FrameOrigin, HEIGHT, RGBA_BYTES, TimelineFrame, WIDTH},
    projects::{
        EntityId, MarkerColor, MarkerKind, ProjectId, Revision, TrackKind,
        effects::{
            AffinePlacement, ArithmeticOperation, ArithmeticOverflow, BoxBlurStrength,
            ChannelMixSettings, ClipEffect, CropMargins, CurvesSettings, InvertChannels,
            LevelsSettings, MinimaxSettings, MonochromeMethod, MonochromeSignal, PictureEffect,
            QuarterTurn, SignalDomain, SrgbTintSettings,
        },
        views::MarkerSummary,
    },
    time::Rational,
};
use serde_json::{Value, json};
use std::sync::Arc;

const PROJECT: &str = "20000000-0000-4000-8000-000000000001";
const BIN: &str = "20000000-0000-4000-8000-000000000002";
const TICKET: &str = "20000000-0000-4000-8000-000000000003";
const TICKET_2: &str = "20000000-0000-4000-8000-000000000004";
const SEQ: &str = "80000000-0000-4000-8000-000000000001";
const VIDEO_TRACK: &str = "80000000-0000-4000-8000-000000000002";
const AUDIO_TRACK: &str = "80000000-0000-4000-8000-000000000005";
const SOURCE: &str = "80000000-0000-4000-8000-000000000003";
const CLIP_1: &str = "80000000-0000-4000-8000-000000000100";
const CLIP_2: &str = "80000000-0000-4000-8000-000000000101";
const AUDIO_CLIP: &str = "80000000-0000-4000-8000-000000000102";
const MARKER_1: &str = "80000000-0000-4000-8000-000000000200";
const MARKER_2: &str = "80000000-0000-4000-8000-000000000201";

fn raw_input(events: Vec<egui::Event>) -> egui::RawInput {
    egui::RawInput {
        screen_rect: Some(egui::Rect::from_min_size(
            egui::Pos2::ZERO,
            egui::vec2(1600.0, 3200.0),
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

fn catalog() -> Value {
    json!({
        "schema_version": 1, "project_revision": null, "snapshot_id": "catalog",
        "snapshot_expires_at": "30", "projection": "projects.summary.v1",
        "items": [{
            "id": PROJECT, "name": "Widgets Project", "revision": "2",
            "schema_major": 1, "envelope_version": 1, "compatibility": "supported"
        }],
        "next_cursor": null, "event_cursor": null, "total_count": 1, "count_accuracy": "exact"
    })
}

fn summary(ticket: &str) -> Value {
    json!({
        "schema_version": 1, "project_revision": "2", "snapshot_id": ticket,
        "snapshot_expires_at": "30", "projection": "summary", "event_cursor": null,
        "project_id": PROJECT, "root_bin_id": BIN, "name": "Widgets Project",
        "entity_count": 8, "sequence_count": 1, "schema_major": 1, "envelope_version": 1,
        "compatibility": "supported", "writer_status": "available", "read_only": false,
        "history": {"can_undo": true, "can_redo": true},
        "authorization": project_authorization()
    })
}

fn project_authorization() -> Value {
    use nw_domain::projects::authorization::{
        ActionAvailability, AvailabilityState, CurrentRight, PROJECT_TARGET_COMMANDS,
        ProjectAuthorization, RequestGate, requirements,
    };
    let right = || CurrentRight {
        state: AvailabilityState::RequiresRequestValidation,
        reasons: Vec::new(),
    };
    let actions = PROJECT_TARGET_COMMANDS
        .iter()
        .map(|&cmd| {
            let mut gates: Vec<_> = requirements(cmd)
                .expect("req")
                .request_gates
                .into_iter()
                .filter(|g| *g != RequestGate::ProjectRights)
                .collect();
            gates.sort();
            ActionAvailability {
                command_id: cmd.into(),
                state: AvailabilityState::RequiresRequestValidation,
                reasons: Vec::new(),
                unchecked_gates: gates,
            }
        })
        .collect();
    serde_json::to_value(ProjectAuthorization {
        schema_version: 1,
        policy_revision: "1".into(),
        observed_project_revision: "2".into(),
        current_read: right(),
        current_edit: right(),
        actions,
    })
    .expect("auth json")
}

fn sequence_settings() -> Value {
    json!({
        "width": 1920, "height": 1080, "frame_rate": {"num": "25", "den": "1"},
        "sample_rate": 48000, "audio_layout": "stereo"
    })
}

fn tracks_json() -> Value {
    json!([
        {"id": VIDEO_TRACK, "kind": "video", "name": "V1 Picture", "order": 0, "clip_count": 2, "enabled": true, "locked": false},
        {"id": AUDIO_TRACK, "kind": "audio", "name": "A1 Dialogue", "order": 1, "clip_count": 1, "enabled": true, "locked": false, "gain_centidb": -150}
    ])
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
        {"id": CLIP_1, "track_id": VIDEO_TRACK, "source_id": SOURCE, "sequence_start": {"num": "0", "den": "1"}, "duration": {"num": "2", "den": "1"}, "label_id": "mango"},
        {"id": CLIP_2, "track_id": VIDEO_TRACK, "source_id": SOURCE, "sequence_start": {"num": "2", "den": "1"}, "duration": {"num": "2", "den": "1"}}
    ])
}

fn audio_viewport() -> Value {
    json!([
        {"id": AUDIO_CLIP, "track_id": AUDIO_TRACK, "source_id": SOURCE, "sequence_start": {"num": "0", "den": "1"}, "duration": {"num": "3", "den": "1"}}
    ])
}

fn boot_app() -> (egui::Context, Arc<Port>, WizApp) {
    let ctx = egui::Context::default();
    let port = Arc::new(Port::default());
    let mut app = WizApp::with_context(&ctx, port.clone(), "projects-widgets-test".into());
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

fn render_ws(
    ctx: &egui::Context,
    app: &mut WizApp,
    events: Vec<egui::Event>,
) -> Vec<egui::epaint::ClippedShape> {
    let output = ctx.run_ui(raw_input(events), |ui| {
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

fn click_exact(ctx: &egui::Context, app: &mut WizApp, label: &str) -> bool {
    let shapes = render_ws(ctx, app, Vec::new());
    let mut hits = Vec::new();
    collect_text_hits(&shapes, label, &mut hits);
    let Some((_, rect)) = hits.iter().find(|(t, _)| t == label) else {
        return false;
    };
    click_pos(ctx, app, rect.center());
    true
}

fn click_contains(ctx: &egui::Context, app: &mut WizApp, needle: &str) -> bool {
    let shapes = render_ws(ctx, app, Vec::new());
    let mut hits = Vec::new();
    collect_text_hits(&shapes, needle, &mut hits);
    let Some((_, rect)) = hits.first() else {
        return false;
    };
    click_pos(ctx, app, rect.center());
    true
}

fn effect(index: u32, effect: PictureEffect) -> ClipEffect {
    let id = EntityId::parse(format!("90000000-0000-4000-8000-{index:012}")).expect("uuid");
    ClipEffect { id, effect }
}

#[allow(clippy::too_many_arguments)]
fn complete_capture(
    ctx: &egui::Context,
    port: &Port,
    app: &mut WizApp,
    ticket: &str,
    track_id: &str,
    track_kind: TrackKind,
    viewport_items: Value,
    effects: &[ClipEffect],
) {
    let (kind_str, grid_num) = if track_kind == TrackKind::Audio {
        ("audio", "48000")
    } else {
        ("video", "25")
    };
    let count = viewport_items.as_array().expect("items").len();
    port.complete(catalog());
    app.receive(ctx);
    port.complete(summary(ticket));
    app.receive(ctx);
    port.complete(projection(
        ticket,
        "2",
        "bin_page",
        json!({"items": [{"id": SEQ, "kind": "sequence", "name": "Grade Edit"}], "next_cursor": null, "total_count": 1, "count_accuracy": "exact"}),
    ));
    app.receive(ctx);
    port.complete(projection(
        ticket,
        "2",
        "entity",
        json!({"entity": {"id": SEQ, "kind": "sequence", "settings": sequence_settings(), "track_count": 2, "locked": false}}),
    ));
    app.receive(ctx);
    port.complete(projection(
        ticket,
        "2",
        "track_page",
        json!({"items": tracks_json(), "next_cursor": null, "total_count": 2, "count_accuracy": "exact"}),
    ));
    app.receive(ctx);
    port.complete(projection(
        ticket,
        "2",
        "entity",
        json!({"entity": {"id": track_id, "kind": kind_str, "sequence_id": SEQ, "order": 0, "grid": {"num": grid_num, "den": "1"}, "clip_count": 2, "locked": false}}),
    ));
    app.receive(ctx);
    port.complete(projection(
        ticket,
        "2",
        "viewport",
        json!({"items": viewport_items, "next_cursor": null, "total_count": count, "count_accuracy": "exact"}),
    ));
    app.receive(ctx);
    if count > 0 {
        let (clip_id, neighbors) = if track_kind == TrackKind::Audio {
            (AUDIO_CLIP, json!({"left": null, "right": null}))
        } else {
            (CLIP_1, json!({"left": null, "right": CLIP_2}))
        };
        let mut entity = json!({"id": clip_id, "kind": "clip", "name": "Hero Shot", "sequence_id": SEQ, "track_id": track_id, "source_id": SOURCE, "occurrence_id": clip_id, "source_range": {"start": {"num": "0", "den": "1"}, "end": {"num": "2", "den": "1"}}, "sequence_start": {"num": "0", "den": "1"}, "duration": {"num": "2", "den": "1"}, "rate": {"num": "1", "den": "1"}, "link_group_id": null, "locked": false, "enabled": true, "label_id": "mango"});
        if track_kind == TrackKind::Audio {
            entity["gain_centidb"] = json!(-300);
        }
        if !effects.is_empty() {
            entity["picture_effects"] = serde_json::to_value(effects).expect("effects json");
        }
        port.complete(projection(
            ticket,
            "2",
            "entity",
            json!({"entity": entity, "adjacent_clips": neighbors}),
        ));
        app.receive(ctx);
        port.complete(projection(ticket, "2", "entity", json!({"entity": {"id": SOURCE, "kind": "source_binding", "source_kind": "solid_color", "rgba": [0.2, 0.4, 0.8, 1.0], "duration": {"num": "5", "den": "1"}, "label_id": "blue"}})));
        app.receive(ctx);
    }
}

fn open_with_clip(
    ctx: &egui::Context,
    port: &Port,
    app: &mut WizApp,
    track_kind: TrackKind,
    effects: Vec<ClipEffect>,
) {
    app.projects.active = true;
    assert!(click_exact(ctx, app, "Refresh projects"));
    port.complete(catalog());
    app.receive(ctx);
    assert!(click_exact(ctx, app, "Open Widgets Project"));
    let init_fx = if track_kind == TrackKind::Video {
        &effects[..]
    } else {
        &[]
    };
    complete_capture(
        ctx,
        port,
        app,
        TICKET,
        VIDEO_TRACK,
        TrackKind::Video,
        video_viewport(),
        init_fx,
    );
    assert!(
        app.has_project_group(),
        "Initial capture must publish; status={}",
        app.status
    );
    drain_shortcuts(ctx, port, app);
    if track_kind == TrackKind::Audio {
        assert!(click_contains(ctx, app, "A1 Dialogue"));
        complete_capture(
            ctx,
            port,
            app,
            TICKET_2,
            AUDIO_TRACK,
            TrackKind::Audio,
            audio_viewport(),
            &effects,
        );
        assert!(app.has_project_group(), "Audio switch must publish");
    }
}

#[test]
fn video_clip_inspector_renders_edit_controls_and_transitions() {
    let (ctx, port, mut app) = boot_app();
    open_with_clip(&ctx, &port, &mut app, TrackKind::Video, Vec::new());

    for section in [
        "Trim linked clips",
        "Roll cut to next clip",
        "Slide clip between neighbors",
        "Slip linked clips",
        "Picture effects",
        "Picture transitions",
        "Clip contribution",
        "Rename inspected clip",
        "Through edits",
        "Relink registered source",
    ] {
        click_contains(&ctx, &mut app, section);
    }
    let shapes = render_ws(&ctx, &mut app, Vec::new());
    assert!(has_text(&shapes, "Source range: [0/1, 2/1) s"));

    for kind in ThemeKind::ALL {
        app.theme_kind = kind;
        theme::apply_theme(&ctx, kind);
        let _ = render_ws(&ctx, &mut app, Vec::new());
    }
}

#[test]
fn audio_clip_inspector_renders_gain_and_participation() {
    let (ctx, port, mut app) = boot_app();
    open_with_clip(&ctx, &port, &mut app, TrackKind::Audio, Vec::new());

    assert!(click_contains(&ctx, &mut app, "Clip gain"));
    assert!(click_contains(&ctx, &mut app, "Clip contribution"));
    let shapes = render_ws(&ctx, &mut app, Vec::new());
    assert!(has_text(&shapes, "Inspected clip gain -3.00 dB"));

    assert!(click_exact(&ctx, &mut app, "Apply clip gain"));
    let scope_req =
        port.complete(json!({"replay_scope": "AAAA.AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA"}));
    assert_eq!(scope_req.command.id, "access.replay_scope.create");
    app.receive(&ctx);
    let req = port.complete(json!({
        "project_id": PROJECT, "revision": "3", "changed_ids": [AUDIO_CLIP]
    }));
    assert_eq!(req.command.id, nw_domain::projects::clip_gain::COMMAND);
    app.receive(&ctx);
}

#[test]
fn effects_draft_panel_renders_every_effect_group() {
    let batches: [Vec<ClipEffect>; 4] = [
        vec![
            effect(
                1,
                PictureEffect::Invert {
                    channels: InvertChannels::Rgb,
                    mix_basis_points: 10_000,
                    bypass: false,
                    enable_keys: Vec::new(),
                },
            ),
            effect(
                2,
                PictureEffect::BrightnessContrast {
                    signal_domain: SignalDomain::Rgb8,
                    brightness_steps: 5,
                    contrast_basis_points: 11_000,
                    bypass: false,
                    enable_keys: Vec::new(),
                },
            ),
            effect(
                3,
                PictureEffect::Monochrome {
                    method: MonochromeMethod::LuminanceMatrix,
                    signal_domain: MonochromeSignal::Srgb8,
                    bypass: false,
                    enable_keys: Vec::new(),
                },
            ),
            effect(
                4,
                PictureEffect::LumaRange {
                    signal_domain: MonochromeSignal::Srgb8,
                    settings: Default::default(),
                    bypass: true,
                    enable_keys: Vec::new(),
                },
            ),
        ],
        vec![
            effect(
                5,
                PictureEffect::Posterize {
                    signal_domain: SignalDomain::Rgb8,
                    levels: 6,
                    bypass: false,
                    enable_keys: Vec::new(),
                },
            ),
            effect(
                6,
                PictureEffect::Gamma {
                    signal_domain: SignalDomain::Rgb8,
                    exponent_tenths: 12,
                    bypass: false,
                    enable_keys: Vec::new(),
                },
            ),
            effect(
                7,
                PictureEffect::Levels {
                    signal_domain: SignalDomain::Rgb8,
                    settings: LevelsSettings::default(),
                    bypass: false,
                    enable_keys: Vec::new(),
                },
            ),
            effect(
                8,
                PictureEffect::Curves {
                    signal_domain: SignalDomain::Rgb8,
                    settings: CurvesSettings::default(),
                    bypass: false,
                    enable_keys: Vec::new(),
                },
            ),
        ],
        vec![
            effect(
                9,
                PictureEffect::TwoColorTint {
                    settings: SrgbTintSettings::default(),
                    bypass: false,
                    enable_keys: Vec::new(),
                },
            ),
            effect(
                10,
                PictureEffect::ChannelMix {
                    signal_domain: SignalDomain::Rgb8,
                    settings: ChannelMixSettings::default(),
                    bypass: false,
                    enable_keys: Vec::new(),
                },
            ),
            effect(
                11,
                PictureEffect::Arithmetic {
                    signal_domain: SignalDomain::Rgb8,
                    operation: ArithmeticOperation::Add,
                    operands_rgb: [10, 20, 30],
                    overflow: ArithmeticOverflow::Clip,
                    bypass: false,
                    enable_keys: Vec::new(),
                },
            ),
            effect(
                12,
                PictureEffect::Minimax {
                    signal_domain: SignalDomain::Rgb8,
                    settings: MinimaxSettings::default(),
                    bypass: false,
                    enable_keys: Vec::new(),
                },
            ),
        ],
        vec![
            effect(
                13,
                PictureEffect::BoxBlur {
                    signal_domain: SignalDomain::Rgb8,
                    strength: BoxBlurStrength::Medium,
                    bypass: false,
                    enable_keys: Vec::new(),
                },
            ),
            effect(
                14,
                PictureEffect::FlipHorizontal {
                    bypass: false,
                    enable_keys: Vec::new(),
                },
            ),
            effect(
                15,
                PictureEffect::Transform {
                    bypass: false,
                    placement: AffinePlacement {
                        rotation: QuarterTurn::Clockwise90,
                        horizontal_basis_points: 100,
                        vertical_basis_points: -100,
                    },
                    enable_keys: Vec::new(),
                },
            ),
            effect(
                16,
                PictureEffect::CropMask {
                    bypass: false,
                    margins: CropMargins {
                        left_basis_points: 500,
                        top_basis_points: 200,
                        right_basis_points: 500,
                        bottom_basis_points: 200,
                    },
                    enable_keys: Vec::new(),
                },
            ),
        ],
    ];

    for batch in batches {
        let (ctx, port, mut app) = boot_app();
        open_with_clip(&ctx, &port, &mut app, TrackKind::Video, batch);
        assert!(click_exact(&ctx, &mut app, "Picture effects"));
        for idx in 1..=4 {
            assert!(click_contains(&ctx, &mut app, &format!("{idx}. ")));
            let shapes = render_ws(&ctx, &mut app, Vec::new());
            assert!(has_text(&shapes, "Bypass"));
            let _ = click_exact(&ctx, &mut app, "Add hold key");
        }
    }
}

#[test]
fn timeline_preview_decodes_frame_and_renders_interchange_panels() {
    let (ctx, port, mut app) = boot_app();
    open_with_clip(&ctx, &port, &mut app, TrackKind::Video, Vec::new());

    assert!(click_exact(&ctx, &mut app, "Timeline frame"));
    assert!(click_exact(&ctx, &mut app, "Decode timeline frame"));

    let frame = TimelineFrame {
        project_id: ProjectId::parse(PROJECT).expect("project id"),
        sequence_id: EntityId::parse(SEQ).expect("seq id"),
        revision: Revision::parse("2").expect("rev"),
        at: Rational::ZERO,
        origin: FrameOrigin::Gap {},
        width: WIDTH,
        height: HEIGHT,
        rgba_base64: STANDARD.encode(vec![128u8; RGBA_BYTES]),
    };
    let req = port.complete(serde_json::to_value(&frame).expect("frame json"));
    assert_eq!(req.command.id, "timeline.preview_frame");
    app.receive(&ctx);
    let _ = render_ws(&ctx, &mut app, Vec::new());

    assert!(click_exact(&ctx, &mut app, "Next frame"));
    let _ = port.complete(json!({"invalid": true}));
    app.receive(&ctx);
    assert!(app.error.is_some());
    app.error = None;

    for heading in [
        "Import picture cut list",
        "OpenTimelineIO",
        "Final Cut Pro 7 XML",
        "Final Cut Pro XML",
        "AAF",
        "OMF 2",
    ] {
        click_exact(&ctx, &mut app, heading);
    }
    let _ = render_ws(&ctx, &mut app, Vec::new());
}

#[test]
fn timeline_markers_loads_edits_and_validates_page() {
    let (ctx, port, mut app) = boot_app();
    open_with_clip(&ctx, &port, &mut app, TrackKind::Video, Vec::new());

    assert!(click_exact(&ctx, &mut app, "Timeline markers"));
    assert!(click_exact(&ctx, &mut app, "Load markers"));

    let m1 = MarkerSummary {
        id: EntityId::parse(MARKER_1).expect("m1"),
        name: "Intro Cut".into(),
        at: Rational::ZERO,
        length: Rational::new(1, 25).expect("len"),
        color: MarkerColor::Green,
        kind: MarkerKind::Standard,
        comment: Some("Opening beat".into()),
    };
    let m2 = MarkerSummary {
        id: EntityId::parse(MARKER_2).expect("m2"),
        name: "Chapter Cue".into(),
        at: Rational::new(1, 1).expect("at"),
        length: Rational::ZERO,
        color: MarkerColor::Red,
        kind: MarkerKind::Cue,
        comment: None,
    };
    let req = port.complete(projection(
        TICKET_2,
        "2",
        "marker_page",
        json!({"items": [m1, m2], "next_cursor": null, "total_count": 2, "count_accuracy": "exact", "authorization": project_authorization()}),
    ));
    assert_eq!(req.params["projection"], "marker_page");
    app.receive(&ctx);

    let shapes = render_ws(&ctx, &mut app, Vec::new());
    assert!(has_text(&shapes, "Chapter Cue"));
    assert!(click_exact(&ctx, &mut app, "Edit"));
    let shapes = render_ws(&ctx, &mut app, Vec::new());
    assert!(has_text(&shapes, "Save marker"));
    assert!(click_exact(&ctx, &mut app, "Cancel edit"));
}

#[test]
fn source_patch_modal_inspects_registered_media_and_patches_stream() {
    let (ctx, port, mut app) = boot_app();
    open_with_clip(&ctx, &port, &mut app, TrackKind::Video, Vec::new());

    assert!(click_exact(&ctx, &mut app, "Place source…"));
    assert!(click_exact(&ctx, &mut app, "Registered media"));
    assert!(click_exact(&ctx, &mut app, "Refresh registered sources"));

    let asset_id = "asset-patch-01";
    port.complete(json!({
        "schema_version": 1, "project_revision": null, "snapshot_id": "assets-2",
        "snapshot_expires_at": "30", "projection": "assets.summary.v1",
        "items": [{"id": asset_id, "display_name": "interview.mkv", "bytes": "2048", "stream_count": 2}],
        "next_cursor": null, "event_cursor": null, "total_count": 1, "count_accuracy": "exact"
    }));
    app.receive(&ctx);

    assert!(click_exact(&ctx, &mut app, "Inspect source interview.mkv"));
    let req = port.complete(json!({
        "id": asset_id, "creator": "widgets-test", "display_name": "interview.mkv",
        "identity": {"path": "/fixture/interview.mkv", "bytes": "2048", "sha256": "cd".repeat(32)},
        "probe": {
            "streams": [
                {"index": 0, "kind": "video", "codec": "h264", "tags": {}, "dispositions": []},
                {"index": 1, "kind": "audio", "codec": "aac", "tags": {}, "dispositions": []}
            ],
            "stream_details": {}, "format": "matroska,webm",
            "container_duration": {"num": "10", "den": "1"},
            "global_tags": {}, "chapters": [], "verification_scope": "Headless source patch test"
        }
    }));
    assert_eq!(req.command.id, "assets.inspect");
    app.receive(&ctx);

    let _ = click_exact(&ctx, &mut app, "Source patches");
    let _ = click_exact(&ctx, &mut app, "Patch selected stream");
    let shapes = render_ws(&ctx, &mut app, Vec::new());
    assert!(has_text(&shapes, "Source: interview.mkv"));
    let _ = click_exact(&ctx, &mut app, "Remove patch");
}
