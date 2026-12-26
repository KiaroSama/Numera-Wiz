//! Headless coverage tests for Numera Wiz v1.2.0 UI modules, preferences, icons, dialogs, and timeline.
use super::{
    Action, Asset, AssetSummary, Pending, Received, WizApp,
    filmcraft_dock::{StudioMode, TimelineTool},
    icons::{self, TransportIcon},
    preferences::PrefSection,
    root_test_cases::Port,
    theme,
    timeline_canvas::zoom_around_cursor,
};
use eframe::egui::{self, Rect, pos2, vec2};
use nw_domain::{
    commands::{Request, Response},
    mux::{Stream, StreamKind},
    preferences::{AccentSwatch, StudioPalette, StudioPreferences, UiDensity},
    records::{FileIdentity, MediaProbe},
};
use serde_json::json;
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    },
};

fn raw_input(width: f32, height: f32) -> egui::RawInput {
    egui::RawInput {
        screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(width, height))),
        ..egui::RawInput::default()
    }
}

fn render_with_modifiers(ctx: &egui::Context, app: &mut WizApp, modifiers: egui::Modifiers) {
    let mut input = raw_input(1440.0, 900.0);
    if modifiers.alt {
        input.events.push(egui::Event::Key {
            key: egui::Key::Z,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers,
        });
    }
    let mut out = ctx.run_ui(input, |ui| {
        app.draw_ui(ui);
    });
    out.textures_delta.clear();
}

fn sample_app(ctx: &egui::Context) -> (WizApp, Arc<Port>) {
    let port = Arc::new(Port::default());
    let mut app = WizApp::with_context(ctx, port.clone(), "v12-test".into());
    app.assets = vec![AssetSummary {
        id: "clip-1".into(),
        display_name: "demo_clip.mkv".into(),
        bytes: "4096".into(),
        stream_count: 2,
    }];
    let asset = Arc::new(Asset {
        source_object: None,
        id: "clip-1".into(),
        creator: "v12-test".into(),
        display_name: "demo_clip.mkv".into(),
        identity: FileIdentity {
            path: "/v12/demo_clip.mkv".into(),
            sha256: "0".repeat(64),
            bytes: "4096".into(),
        },
        probe: MediaProbe {
            probe_timeout: None,
            stream_details: BTreeMap::new(),
            streams: vec![
                Stream {
                    index: 0,
                    kind: StreamKind::Video,
                    codec: "h264".into(),
                    tags: BTreeMap::new(),
                    dispositions: BTreeSet::new(),
                },
                Stream {
                    index: 1,
                    kind: StreamKind::Audio,
                    codec: "aac".into(),
                    tags: BTreeMap::from([("language".into(), "eng".into())]),
                    dispositions: BTreeSet::new(),
                },
            ],
            format: "matroska".into(),
            container_duration: None,
            global_tags: BTreeMap::new(),
            chapters: json!([]),
            verification_scope: "v1.2.0 headless fixture".into(),
        },
    });
    app.selected = Some(asset.id.clone());
    app.asset_detail = Some(asset);
    (app, port)
}

#[test]
fn all_six_palettes_accents_densities_and_titlebar_callback_fire() {
    let ctx = egui::Context::default();
    let (mut app, _port) = sample_app(&ctx);
    let calls = Arc::new(AtomicUsize::new(0));
    let calls_cb = calls.clone();
    app.request_startup_maximize();
    app.set_titlebar_callback(move |_dark, _cap, _txt| {
        calls_cb.fetch_add(1, Ordering::SeqCst);
    });
    assert_eq!(calls.load(Ordering::SeqCst), 0);

    for _ in 0..3 {
        render_with_modifiers(&ctx, &mut app, egui::Modifiers::NONE);
    }
    assert!(calls.load(Ordering::SeqCst) >= 1);
    assert!(!app.startup_maximize_pending);

    for palette in StudioPalette::ALL {
        app.prefs.palette = palette;
        app.apply_preferences(&ctx);
        let t = app.current_tokens();
        assert_eq!(t.palette, palette);
        assert!(t.status_h >= 28.0);
        render_with_modifiers(&ctx, &mut app, egui::Modifiers::NONE);
    }
    for accent in AccentSwatch::ALL {
        app.prefs.accent = accent;
        app.apply_preferences(&ctx);
    }
    for density in UiDensity::ALL {
        app.prefs.density = density;
        app.prefs.font_size = 15.0;
        app.apply_preferences(&ctx);
    }
    app.toggle_theme(&ctx);
    app.toggle_theme(&ctx);
    app.switch_theme(theme::ThemeKind::Light, &ctx);
    assert!(calls.load(Ordering::SeqCst) >= 14);
    assert!(app.prefs_save_pending);
}

#[test]
fn preferences_modal_renders_every_section_and_donate_dialog_renders() {
    let ctx = egui::Context::default();
    let (mut app, _port) = sample_app(&ctx);
    app.prefs_open = true;
    for sec in [
        PrefSection::Appearance,
        PrefSection::General,
        PrefSection::MediaImport,
        PrefSection::PerformanceGpu,
        PrefSection::Timeline,
        PrefSection::Engine,
    ] {
        app.pref_section = sec;
        render_with_modifiers(&ctx, &mut app, egui::Modifiers::NONE);
    }
    app.prefs_open = true;
    let esc_input = egui::RawInput {
        events: vec![egui::Event::Key {
            key: egui::Key::Escape,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: egui::Modifiers::NONE,
        }],
        ..Default::default()
    };
    let mut out = ctx.run_ui(esc_input, |ui| app.draw_ui(ui));
    out.textures_delta.clear();
    assert!(!app.prefs_open);

    app.donate_open = true;
    render_with_modifiers(&ctx, &mut app, egui::Modifiers::NONE);
    assert!(app.donate_open);
    let esc_input2 = egui::RawInput {
        events: vec![egui::Event::Key {
            key: egui::Key::Escape,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: egui::Modifiers::NONE,
        }],
        ..Default::default()
    };
    let mut out2 = ctx.run_ui(esc_input2, |ui| app.draw_ui(ui));
    out2.textures_delta.clear();
    assert!(!app.donate_open);

    app.about_open = true;
    render_with_modifiers(&ctx, &mut app, egui::Modifiers::NONE);
}

#[test]
fn unsaved_exit_dialog_intercepts_and_protects_dirty_work() {
    let ctx = egui::Context::default();
    let (mut app, _port) = sample_app(&ctx);
    assert!(!app.has_unsaved_changes());
    app.project_dirty = true;
    assert!(app.has_unsaved_changes());
    app.request_exit(&ctx);
    assert!(app.unsaved_exit_open);
    assert!(!app.allow_close_confirmed);
    render_with_modifiers(&ctx, &mut app, egui::Modifiers::NONE);

    let mut close_input = raw_input(1440.0, 900.0);
    close_input
        .viewports
        .entry(egui::ViewportId::ROOT)
        .or_default()
        .events
        .push(egui::ViewportEvent::Close);
    let mut close_out = ctx.run_ui(close_input, |ui| {
        assert!(app.intercept_unsaved_close(ui.ctx()));
    });
    close_out.textures_delta.clear();
    app.prefs.confirm_unsaved_exit = false;
    app.request_exit(&ctx);
    assert!(app.allow_close_confirmed);
}

#[test]
fn vector_tool_icons_transport_icons_and_zoom_math_work() {
    let ctx = egui::Context::default();
    let (mut app, _port) = sample_app(&ctx);
    app.studio_mode = StudioMode::Edit;
    app.dock.tool = TimelineTool::Zoom;
    app.dock.playing = true;
    render_with_modifiers(&ctx, &mut app, egui::Modifiers::NONE);
    render_with_modifiers(&ctx, &mut app, egui::Modifiers::ALT);

    app.dock.tool = TimelineTool::Hand;
    render_with_modifiers(&ctx, &mut app, egui::Modifiers::NONE);

    let mut icon_out = ctx.run_ui(raw_input(400.0, 400.0), |ui| {
        let p = ui.painter();
        let rect = Rect::from_min_size(pos2(10.0, 10.0), vec2(28.0, 28.0));
        for tool in TimelineTool::ALL {
            icons::paint_tool_icon(p, rect, tool, egui::Color32::WHITE, false);
            icons::paint_tool_icon(p, rect, tool, egui::Color32::WHITE, true);
        }
        for icon in [
            TransportIcon::First,
            TransportIcon::StepBack,
            TransportIcon::Play,
            TransportIcon::Pause,
            TransportIcon::StepForward,
            TransportIcon::Last,
            TransportIcon::MarkIn,
            TransportIcon::MarkOut,
            TransportIcon::SafeMargins,
        ] {
            icons::paint_transport_icon(p, rect, icon, egui::Color32::WHITE);
        }
        icons::paint_zoom_cursor_badge(p, pos2(120.0, 120.0), false, egui::Color32::LIGHT_BLUE);
        icons::paint_zoom_cursor_badge(p, pos2(120.0, 120.0), true, egui::Color32::LIGHT_BLUE);
    });
    icon_out.textures_delta.clear();

    let mut zoom = 1.0_f32;
    let mut scroll = 0.0_f32;
    zoom_around_cursor(&mut zoom, &mut scroll, 240.0, 1.5);
    assert!((zoom - 1.5).abs() < 0.01);
    assert!(scroll > 0.0);
    zoom_around_cursor(&mut zoom, &mut scroll, 240.0, 100.0);
    assert_eq!(zoom, 8.0);
    zoom_around_cursor(&mut zoom, &mut scroll, 240.0, 0.001);
    assert_eq!(zoom, 0.25);
}

#[test]
fn export_studio_commands_split_pane_and_open_edit_mode_work() {
    let ctx = egui::Context::default();
    let (mut app, _port) = sample_app(&ctx);
    app.studio_mode = StudioMode::Export;
    render_with_modifiers(&ctx, &mut app, egui::Modifiers::NONE);

    app.selected = None;
    app.asset_detail = None;
    render_with_modifiers(&ctx, &mut app, egui::Modifiers::NONE);

    app.command_workspace.open = true;
    render_with_modifiers(&ctx, &mut app, egui::Modifiers::NONE);
    app.open_edit_mode(&ctx);
    assert!(!app.command_workspace.open);
    assert_eq!(app.studio_mode, StudioMode::Edit);

    let prefs_json = serde_json::to_value(StudioPreferences {
        palette: StudioPalette::Slate,
        font_size: 16.0,
        ..Default::default()
    })
    .expect("prefs serialize");
    let req1 = Request::query(nw_domain::preferences::GET_COMMAND, json!({}));
    app.pending = Some(Pending {
        request: req1.clone(),
        action: Action::PreferencesGet,
    });
    app.waiting = true;
    if let Ok(mut slot) = app.inbox.lock() {
        *slot = Some(Received {
            request_id: Some(req1.request_id.clone()),
            action: Action::PreferencesGet,
            response: Ok(Response::success(&req1.request_id, prefs_json)),
        });
    }
    app.receive(&ctx);
    assert_eq!(app.prefs.palette, StudioPalette::Slate);
    assert_eq!(app.prefs.font_size, 16.0);

    let req2 = Request::query(nw_domain::preferences::SET_COMMAND, json!({}));
    app.pending = Some(Pending {
        request: req2.clone(),
        action: Action::PreferencesSet,
    });
    app.waiting = true;
    if let Ok(mut slot) = app.inbox.lock() {
        *slot = Some(Received {
            request_id: Some(req2.request_id.clone()),
            action: Action::PreferencesSet,
            response: Ok(Response::success(&req2.request_id, json!({"ok": true}))),
        });
    }
    app.receive(&ctx);
    assert_eq!(app.status, "Preferences saved");
}
