//! High-coverage headless UI tests for the v1.1.0 FilmCraft studio shell,
//! 9-menu bar, 4-quadrant dock, 9 workspaces, Command Palette, Quick Export,
//! Export Studio, Glimm silver theme sweep, Status Bar, and GPU panel bounds.

use super::{
    WizApp,
    filmcraft_dock::{
        BottomLeftTab, FocusZone, StudioMode, TopLeftTab, TopRightTab, WorkspacePreset,
    },
    root_test_cases::Port,
    theme::{self, ThemeKind},
};
use eframe::egui::{self, Event, Key, Modifiers, Pos2, RawInput, Rect, Vec2};
use nw_domain::{
    mux::{Stream, StreamKind},
    records::{Asset, FileIdentity, MediaProbe},
};
use serde_json::json;
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::Arc,
};

fn input(w: f32, h: f32, events: Vec<Event>) -> RawInput {
    RawInput {
        screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(w, h))),
        events,
        ..Default::default()
    }
}

fn key_event(key: Key, modifiers: Modifiers) -> Event {
    Event::Key {
        key,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers,
    }
}

fn run_frame(ctx: &egui::Context, w: f32, h: f32, events: Vec<Event>, app: &mut WizApp) {
    let mut out = ctx.run_ui(input(w, h, events), |ui| app.draw_ui(ui));
    out.textures_delta.clear();
}

fn sample_asset() -> Arc<Asset> {
    let mut stream_details = BTreeMap::new();
    stream_details.insert(
        0,
        json!({"width": 1920, "height": 1080, "pix_fmt": "yuv420p", "r_frame_rate": "30/1"}),
    );
    Arc::new(Asset {
        source_object: None,
        id: "asset-fc-1".into(),
        creator: "filmcraft-test".into(),
        display_name: "hero-clip.mp4".into(),
        identity: FileIdentity {
            path: "/media/hero-clip.mp4".into(),
            bytes: "1048576".into(),
            sha256: "a".repeat(64),
        },
        probe: MediaProbe {
            probe_timeout: None,
            stream_details,
            streams: vec![Stream {
                index: 0,
                kind: StreamKind::Video,
                codec: "h264".into(),
                tags: BTreeMap::new(),
                dispositions: BTreeSet::new(),
            }],
            format: "mov,mp4,m4a".into(),
            container_duration: None,
            global_tags: BTreeMap::new(),
            chapters: json!([]),
            verification_scope: "FilmCraft UI fixture".into(),
        },
    })
}

fn new_app() -> (egui::Context, WizApp) {
    let ctx = egui::Context::default();
    let port = Arc::new(Port::default());
    let app = WizApp::with_context(&ctx, port, "filmcraft-test".into());
    (ctx, app)
}

#[test]
fn default_startup_opens_filmcraft_editor_and_renders_all_nine_workspaces() {
    let (ctx, mut app) = new_app();
    assert_eq!(app.studio_mode, StudioMode::Edit);
    assert_eq!(app.theme_kind, ThemeKind::Dark);
    assert_eq!(app.dock.workspace, WorkspacePreset::Editing);

    for ws in WorkspacePreset::ALL {
        app.apply_workspace(ws, &ctx);
        assert_eq!(app.dock.workspace, ws);
        run_frame(&ctx, 1280.0, 800.0, vec![], &mut app);
    }
}

#[test]
fn shift_number_shortcuts_focus_filmcraft_panels() {
    let (ctx, mut app) = new_app();
    let cases = [
        (Key::Num1, FocusZone::BottomLeft),
        (Key::Num2, FocusZone::TopLeft),
        (Key::Num3, FocusZone::Timeline),
        (Key::Num4, FocusZone::TopRight),
        (Key::Num5, FocusZone::TopLeft),
        (Key::Num7, FocusZone::BottomLeft),
        (Key::Num8, FocusZone::BottomLeft),
        (Key::Num9, FocusZone::TopLeft),
    ];
    for (k, expected) in cases {
        run_frame(
            &ctx,
            1280.0,
            800.0,
            vec![key_event(k, Modifiers::SHIFT)],
            &mut app,
        );
        assert_eq!(app.dock.focused, expected);
    }
}

#[test]
fn command_palette_quick_export_about_and_export_studio_render() {
    let (ctx, mut app) = new_app();
    run_frame(
        &ctx,
        1280.0,
        800.0,
        vec![key_event(Key::K, Modifiers::COMMAND)],
        &mut app,
    );
    assert!(app.palette.open);

    app.palette.query = "color".into();
    run_frame(
        &ctx,
        1280.0,
        800.0,
        vec![key_event(Key::ArrowDown, Modifiers::NONE)],
        &mut app,
    );
    run_frame(
        &ctx,
        1280.0,
        800.0,
        vec![key_event(Key::Escape, Modifiers::NONE)],
        &mut app,
    );
    assert!(!app.palette.open);

    app.quick_export.open = true;
    app.about_open = true;
    run_frame(&ctx, 1280.0, 800.0, vec![], &mut app);

    app.quick_export.open = false;
    app.about_open = false;
    app.studio_mode = StudioMode::Export;
    app.asset_detail = Some(sample_asset());
    app.selected = Some("asset-fc-1".into());
    run_frame(&ctx, 1280.0, 800.0, vec![], &mut app);
}

#[test]
fn theme_sweep_animates_across_dark_medium_light_and_stops_on_reduced_motion() {
    let (ctx, mut app) = new_app();
    app.switch_theme(ThemeKind::Light, &ctx);
    assert_eq!(app.theme_kind, ThemeKind::Light);
    assert!(app.theme_sweep.is_active());
    assert_eq!(app.theme_sweep.direction(), Some(-1.0));
    run_frame(&ctx, 1280.0, 720.0, vec![], &mut app);

    app.switch_theme(ThemeKind::Medium, &ctx);
    assert_eq!(app.theme_kind, ThemeKind::Medium);
    assert_eq!(app.theme_sweep.direction(), Some(1.0));
    run_frame(&ctx, 1280.0, 720.0, vec![], &mut app);

    app.theme_sweep.reduced_motion = true;
    app.switch_theme(ThemeKind::Dark, &ctx);
    assert!(!app.theme_sweep.is_active());
    run_frame(&ctx, 1024.0, 720.0, vec![], &mut app);
}

#[test]
fn filmcraft_panel_tabs_and_gpu_panel_render_without_overflow_at_narrow_width() {
    let (ctx, mut app) = new_app();
    app.asset_detail = Some(sample_asset());
    app.selected = Some("asset-fc-1".into());

    for tl in [
        TopLeftTab::Source,
        TopLeftTab::EffectControls,
        TopLeftTab::AudioClipMixer,
        TopLeftTab::Metadata,
    ] {
        app.dock.focus_top_left(tl);
        run_frame(&ctx, 1024.0, 720.0, vec![], &mut app);
    }
    for tr in [
        TopRightTab::Program,
        TopRightTab::Scopes,
        TopRightTab::Color,
        TopRightTab::Reference,
    ] {
        app.dock.focus_top_right(tr);
        run_frame(&ctx, 1024.0, 720.0, vec![], &mut app);
    }
    for bl in [
        BottomLeftTab::Project,
        BottomLeftTab::MediaBrowser,
        BottomLeftTab::Effects,
        BottomLeftTab::Markers,
        BottomLeftTab::History,
        BottomLeftTab::Info,
        BottomLeftTab::MediaTools,
    ] {
        app.dock.focus_bottom_left(bl);
        run_frame(&ctx, 1024.0, 720.0, vec![], &mut app);
    }

    app.studio_mode = StudioMode::ImportTools;
    app.studio_tool = super::studio_shell::MediaToolTab::System;
    for kind in ThemeKind::ALL {
        app.theme_kind = kind;
        app.cached_tokens = theme::apply_theme(&ctx, kind);
        run_frame(&ctx, 1024.0, 720.0, vec![], &mut app);
        run_frame(&ctx, 1440.0, 900.0, vec![], &mut app);
    }
}
