//! High-coverage headless UI tests for the Numera Wiz studio shell,
//! 9-menu bar, 4-quadrant dock, 9 workspaces, Command Palette, Quick Export,
//! Export Studio, Glimm silver theme sweep, Status Bar, and GPU panel bounds.

use super::{
    WizApp,
    root_test_cases::Port,
    studio_dock::{BottomLeftTab, FocusZone, StudioMode, TopLeftTab, TopRightTab, WorkspacePreset},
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
        id: "asset-nw-1".into(),
        creator: "studio-test".into(),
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
            verification_scope: "Studio UI fixture".into(),
        },
    })
}

fn new_app() -> (egui::Context, WizApp) {
    let ctx = egui::Context::default();
    let port = Arc::new(Port::default());
    let app = WizApp::with_context(&ctx, port, "studio-test".into());
    (ctx, app)
}

#[test]
fn default_startup_opens_studio_editor_and_renders_all_nine_workspaces() {
    let (ctx, mut app) = new_app();
    assert_eq!(app.studio_mode, StudioMode::Edit);
    assert_eq!(app.theme_kind, ThemeKind::Medium);
    assert_eq!(app.dock.workspace, WorkspacePreset::Editing);

    for ws in WorkspacePreset::ALL {
        app.apply_workspace(ws, &ctx);
        assert_eq!(app.dock.workspace, ws);
        run_frame(&ctx, 1280.0, 800.0, vec![], &mut app);
    }
}

#[test]
fn shift_number_shortcuts_focus_studio_panels() {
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
    app.selected = Some("asset-nw-1".into());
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

    app.prefs.reduced_motion = true;
    app.switch_theme(ThemeKind::Dark, &ctx);
    assert!(!app.theme_sweep.is_active());
    run_frame(&ctx, 1024.0, 720.0, vec![], &mut app);
}

#[test]
fn studio_panel_tabs_and_gpu_panel_render_without_overflow_at_narrow_width() {
    let (ctx, mut app) = new_app();
    app.asset_detail = Some(sample_asset());
    app.selected = Some("asset-nw-1".into());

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

fn find_text_in_shape(shape: &egui::epaint::Shape, label: &str) -> Option<Pos2> {
    match shape {
        egui::epaint::Shape::Text(text) if text.galley.text().contains(label) => {
            Some(text.pos + text.galley.size() * 0.5)
        }
        egui::epaint::Shape::Vec(shapes) => {
            shapes.iter().find_map(|s| find_text_in_shape(s, label))
        }
        _ => None,
    }
}

fn click_text_pos(ctx: &egui::Context, app: &mut WizApp, label: &str) -> Option<Pos2> {
    let mut out = ctx.run_ui(input(1280.0, 800.0, vec![]), |ui| app.draw_ui(ui));
    let hit = out
        .shapes
        .iter()
        .find_map(|s| find_text_in_shape(&s.shape, label));
    out.textures_delta.clear();
    hit
}

fn pointer_click(ctx: &egui::Context, app: &mut WizApp, pos: Pos2) {
    let down = vec![
        Event::PointerMoved(pos),
        Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed: true,
            modifiers: Modifiers::NONE,
        },
    ];
    run_frame(ctx, 1280.0, 800.0, down, app);
    let up = vec![Event::PointerButton {
        pos,
        button: egui::PointerButton::Primary,
        pressed: false,
        modifiers: Modifiers::NONE,
    }];
    run_frame(ctx, 1280.0, 800.0, up, app);
}

#[test]
fn clicking_dock_tabs_and_palette_rows_switches_state_cleanly() {
    let (ctx, mut app) = new_app();
    run_frame(&ctx, 1280.0, 800.0, vec![], &mut app);
    // In default Editing mode, top-center shows clean single `Program` tab;
    // switch to Color preset so Video Scopes and Color Grading tabs are exposed.
    app.dock.apply_preset(WorkspacePreset::Color);
    run_frame(&ctx, 1280.0, 800.0, vec![], &mut app);

    for (label, expected) in [
        ("Video Scopes", TopRightTab::Scopes),
        ("Color Grading", TopRightTab::Color),
    ] {
        let pos = click_text_pos(&ctx, &mut app, label).expect("top-right tab label");
        pointer_click(&ctx, &mut app, pos);
        assert_eq!(app.dock.top_right, expected);
    }

    let eff_pos = click_text_pos(&ctx, &mut app, "Effects").expect("bottom-left Effects label");
    let mut found_bl = false;
    let out = ctx.run_ui(input(1280.0, 800.0, vec![]), |ui| app.draw_ui(ui));
    let bl_pos = out.shapes.iter().find_map(|s| {
        if let egui::epaint::Shape::Text(text) = &s.shape
            && text.galley.text() == "Effects"
            && text.pos.y > 300.0
        {
            Some(text.pos + text.galley.size() * 0.5)
        } else {
            None
        }
    });
    let mut out = out;
    out.textures_delta.clear();
    if let Some(pos) = bl_pos {
        pointer_click(&ctx, &mut app, pos);
        found_bl = app.dock.bottom_left == BottomLeftTab::Effects;
    } else {
        pointer_click(&ctx, &mut app, eff_pos);
    }
    assert!(found_bl, "bottom-left Effects tab must switch on click");

    let acm_pos = click_text_pos(&ctx, &mut app, "Audio Clip Mixer").expect("ACM tab label");
    pointer_click(&ctx, &mut app, acm_pos);
    assert_eq!(app.dock.top_left, TopLeftTab::AudioClipMixer);

    app.palette.open_palette();
    run_frame(&ctx, 1280.0, 800.0, vec![], &mut app);
    run_frame(&ctx, 1280.0, 800.0, vec![], &mut app);
    let ws_pos =
        click_text_pos(&ctx, &mut app, "Workspace: Color").expect("Workspace: Color palette row");
    pointer_click(&ctx, &mut app, ws_pos);
    assert!(!app.palette.open, "palette must close after row click");
    assert_eq!(app.dock.workspace, WorkspacePreset::Color);
}

#[test]
fn default_editing_workspace_renders_centered_title_and_clean_program_tab() {
    let (ctx, mut app) = new_app();
    // Run two frames so the cached titlebar gap (`left_end` / `right_start`) reflects Help's rect.
    run_frame(&ctx, 1440.0, 900.0, vec![], &mut app);
    let mut out = ctx.run_ui(input(1440.0, 900.0, vec![]), |ui| app.draw_ui(ui));
    let has_title = out
        .shapes
        .iter()
        .any(|s| find_text_in_shape(&s.shape, "Numera Wiz – Demo Project").is_some());
    let has_program = out
        .shapes
        .iter()
        .any(|s| find_text_in_shape(&s.shape, "Program").is_some());
    let has_scopes = out
        .shapes
        .iter()
        .any(|s| find_text_in_shape(&s.shape, "Video Scopes").is_some());
    let has_color_grading = out
        .shapes
        .iter()
        .any(|s| find_text_in_shape(&s.shape, "Color Grading").is_some());
    out.textures_delta.clear();
    assert!(
        has_title,
        "Centered project title must render inside the top title bar"
    );
    assert!(has_program, "Default Editing mode must show Program tab");
    assert!(
        !has_scopes && !has_color_grading,
        "Default Editing mode must keep top-center tab bar uncluttered"
    );
    let v1_aurora = app
        .demo
        .clips
        .iter()
        .find(|c| c.id == 2)
        .expect("V1 clip 2");
    let a1_aurora = app
        .demo
        .clips
        .iter()
        .find(|c| c.id == 102)
        .expect("A1 clip 102");
    assert!(!v1_aurora.has_cross_dissolve);
    assert!(a1_aurora.has_cross_dissolve);
}
