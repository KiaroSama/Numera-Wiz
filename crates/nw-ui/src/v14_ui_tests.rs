//! Targeted regression tests for v1.4.0 custom title bar, 6-panel reference Edit workspace,
//! built-in demo media, 17 grouped vector tools, EN/FA shortcuts, and V13-BACKLOG-001/002 fixes.

use super::{
    WizApp,
    demo_project::{
        DEMO_INITIAL_PLAYHEAD_FRAME, ProjectBin, ProjectViewMode, SourceItem, format_timecode_24,
    },
    demo_video::{
        self, DemoGraphic, DemoScene, demo_audio_peak, render_graphic_image, render_scene_image,
    },
    icons_chrome,
    icons_tools::{self, ToolId},
    preferences::PrefSection,
    root_test_cases::Port,
    studio_dock::{BottomLeftTab, StudioMode, TopLeftTab, TopRightTab},
    theme::ThemeKind,
};
use eframe::egui::{self, Color32, Event, Key, Modifiers, Rect, pos2, vec2};
use std::sync::Arc;

fn sample_app(ctx: &egui::Context) -> WizApp {
    WizApp::with_context(ctx, Arc::new(Port::default()), "v14-test".into())
}

fn render_frame(ctx: &egui::Context, app: &mut WizApp, w: f32, h: f32, events: Vec<Event>) {
    let input = egui::RawInput {
        screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(w, h))),
        events,
        ..Default::default()
    };
    let mut out = ctx.run_ui(input, |ui| app.draw_ui(ui));
    out.textures_delta.clear();
}

#[test]
fn v14_demo_project_timecode_scenes_graphics_and_razor_split() {
    assert_eq!(format_timecode_24(0), "00:00:00:00");
    assert_eq!(
        format_timecode_24(DEMO_INITIAL_PLAYHEAD_FRAME),
        "00:00:04:06"
    );
    assert_eq!(format_timecode_24(24 * 65 + 12), "00:01:05:12");

    for scene in DemoScene::ALL {
        let img = render_scene_image(scene, 48, 27, 1.5);
        assert_eq!(img.resolution(), [48, 27]);
        assert!(!scene.file_name().is_empty());
        let px = demo_video::demo_pixel(scene, 0.5, 0.5, 16.0 / 9.0, 1.2);
        assert!(px.iter().all(|c| c.is_finite() && *c >= 0.0 && *c <= 1.0));
    }
    for graphic in DemoGraphic::ALL {
        let img = render_graphic_image(graphic, 48, 27, 0.5);
        assert_eq!(img.resolution(), [48, 27]);
        assert!(!graphic.name().is_empty());
    }
    let (l, r) = demo_audio_peak(4.25);
    assert!((0.0..=1.0).contains(&l) && (0.0..=1.0).contains(&r));

    let ctx = egui::Context::default();
    let mut app = sample_app(&ctx);
    let initial_count = app.demo.clips.len();
    assert!(!app.demo.split_at_playhead(0));
    assert!(app.demo.split_at_playhead(DEMO_INITIAL_PLAYHEAD_FRAME));
    assert_eq!(app.demo.clips.len(), initial_count + 1);

    let (scene, local_t) = app.demo.active_scene_at(4.25);
    assert!(local_t >= 0.0);
    let _ = app
        .demo
        .ensure_program_texture(&ctx, DEMO_INITIAL_PLAYHEAD_FRAME);
    let _ = app.demo.ensure_scene_thumb(&ctx, scene);
    let _ = app
        .demo
        .ensure_graphic_thumb(&ctx, DemoGraphic::BarsAndTone);
    let _ = app
        .demo
        .ensure_source_texture(&ctx, SourceItem::Scene(scene));
    let _ = app
        .demo
        .ensure_source_texture(&ctx, SourceItem::Graphic(DemoGraphic::CountingLeader));
}

#[test]
fn v14_custom_titlebar_edit_workspace_bins_and_secondary_tabs_render() {
    let ctx = egui::Context::default();
    let mut app = sample_app(&ctx);
    app.studio_mode = StudioMode::Edit;
    app.demo.home_open = false;

    for theme in [ThemeKind::Dark, ThemeKind::Light] {
        app.switch_theme(theme, &ctx);
        for bin in [
            ProjectBin::Root,
            ProjectBin::Footage,
            ProjectBin::Audio,
            ProjectBin::Graphics,
            ProjectBin::Sequences,
        ] {
            app.demo.current_bin = bin;
            for mode in [
                ProjectViewMode::List,
                ProjectViewMode::Icon,
                ProjectViewMode::Freeform,
            ] {
                app.demo.view_mode = mode;
                render_frame(&ctx, &mut app, 1600.0, 960.0, vec![]);
            }
        }
    }

    app.switch_theme(ThemeKind::Dark, &ctx);
    app.demo.safe_margins = true;
    app.demo.loaded_source = Some(SourceItem::Scene(DemoScene::OceanSunset));
    app.demo.selected_clip_id = app.demo.clips.first().map(|c| c.id);
    app.dock.playing = true;
    app.dock.a1_muted = false;
    for tab in [
        TopLeftTab::Source,
        TopLeftTab::EffectControls,
        TopLeftTab::AudioClipMixer,
        TopLeftTab::Metadata,
    ] {
        app.dock.top_left = tab;
        render_frame(&ctx, &mut app, 1600.0, 960.0, vec![]);
    }
    for tab in [
        TopRightTab::Program,
        TopRightTab::Scopes,
        TopRightTab::Color,
        TopRightTab::Reference,
    ] {
        app.dock.top_right = tab;
        render_frame(&ctx, &mut app, 1600.0, 960.0, vec![]);
    }
    for tab in [
        BottomLeftTab::Project,
        BottomLeftTab::MediaBrowser,
        BottomLeftTab::Effects,
        BottomLeftTab::Markers,
        BottomLeftTab::History,
        BottomLeftTab::Info,
        BottomLeftTab::MediaTools,
    ] {
        app.dock.bottom_left = tab;
        render_frame(&ctx, &mut app, 1600.0, 960.0, vec![]);
    }

    app.dock.a1_muted = true;
    app.demo.home_open = true;
    render_frame(&ctx, &mut app, 1600.0, 960.0, vec![]);
}

#[test]
fn v14_all_17_tools_chrome_glyphs_and_en_fa_shortcuts_sync() {
    let ctx = egui::Context::default();
    let mut app = sample_app(&ctx);
    let mut out = ctx.run_ui(
        egui::RawInput {
            screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(400.0, 400.0))),
            ..Default::default()
        },
        |ui| {
            let p = ui.painter();
            let r = Rect::from_min_size(pos2(8.0, 8.0), vec2(24.0, 24.0));
            for group in ToolId::GROUPS {
                for &tool in group {
                    assert!(!tool.label().is_empty());
                    assert!(!tool.hint().is_empty());
                    let _ = tool.shortcut();
                    icons_tools::paint_tool_glyph(p, r, tool, Color32::WHITE, false);
                    icons_tools::paint_tool_glyph(p, r, tool, Color32::WHITE, true);
                }
            }
            icons_tools::paint_amber_folder(p, r);
            icons_tools::paint_hamburger(p, r, Color32::GRAY);
            icons_tools::paint_flyout_triangle(p, r, Color32::WHITE);
            icons_chrome::paint_bell_icon(p, r, Color32::WHITE);
            icons_chrome::paint_export_icon(p, r, Color32::WHITE);
            icons_chrome::paint_fullscreen_icon(p, r, Color32::WHITE);
            icons_chrome::paint_volume_icon(p, r, Color32::WHITE, false, Color32::RED);
            icons_chrome::paint_volume_icon(p, r, Color32::WHITE, true, Color32::RED);
            icons_chrome::paint_lock_icon(p, r, Color32::WHITE);
            icons_chrome::paint_eye_icon(p, r, Color32::WHITE);
            icons_chrome::paint_mic_icon(p, r, Color32::WHITE);
            icons_chrome::paint_magnet_icon(p, r, Color32::WHITE);
            icons_chrome::paint_link_icon(p, r, Color32::WHITE);
            icons_chrome::paint_marker_icon(p, r, Color32::WHITE);
            icons_chrome::paint_loop_icon(p, r, Color32::WHITE);
            icons_chrome::paint_camera_icon(p, r, Color32::WHITE);
            for mode in 0u8..3 {
                icons_chrome::paint_view_mode_icon(p, r, Color32::WHITE, mode);
            }
        },
    );
    out.textures_delta.clear();

    let key_cases = [
        (Key::V, Modifiers::NONE, ToolId::Selection),
        (Key::A, Modifiers::SHIFT, ToolId::TrackSelectBackward),
        (Key::A, Modifiers::NONE, ToolId::TrackSelectForward),
        (Key::B, Modifiers::NONE, ToolId::Ripple),
        (Key::N, Modifiers::NONE, ToolId::Rolling),
        (Key::R, Modifiers::NONE, ToolId::RateStretch),
        (Key::C, Modifiers::NONE, ToolId::Razor),
        (Key::Y, Modifiers::NONE, ToolId::Slip),
        (Key::U, Modifiers::NONE, ToolId::Slide),
        (Key::P, Modifiers::NONE, ToolId::Pen),
        (Key::H, Modifiers::NONE, ToolId::Hand),
        (Key::Z, Modifiers::NONE, ToolId::Zoom),
        (Key::T, Modifiers::NONE, ToolId::Type),
    ];
    for (key, mods, expected) in key_cases {
        let press = Event::Key {
            key,
            physical_key: Some(key),
            pressed: true,
            repeat: false,
            modifiers: mods,
        };
        let release = Event::Key {
            key,
            physical_key: Some(key),
            pressed: false,
            repeat: false,
            modifiers: mods,
        };
        render_frame(&ctx, &mut app, 1440.0, 900.0, vec![press]);
        assert_eq!(app.dock.active_tool, expected);
        render_frame(&ctx, &mut app, 1440.0, 900.0, vec![release]);
    }

    for (fa_ch, expected) in [
        ("ر", ToolId::Selection),
        ("ش", ToolId::TrackSelectForward),
        ("ز", ToolId::Razor),
        ("ح", ToolId::Pen),
        ("ف", ToolId::Type),
    ] {
        render_frame(
            &ctx,
            &mut app,
            1440.0,
            900.0,
            vec![Event::Text(fa_ch.into())],
        );
        assert_eq!(app.dock.active_tool, expected);
    }
}

#[test]
fn v14_backlog_001_media_import_wrapped_and_materialize_dir() {
    let ctx = egui::Context::default();
    let mut app = sample_app(&ctx);
    app.prefs_open = true;
    app.pref_section = PrefSection::MediaImport;
    for _ in 0..4 {
        render_frame(&ctx, &mut app, 1180.0, 760.0, vec![]);
    }
    assert!(app.prefs_open);
    let dir = super::demo_materialize::default_demo_dir(Some(r"G:\TempCache"));
    assert!(dir.ends_with("demo-media"));
    assert!(dir.starts_with(r"G:\TempCache"));
    assert!(!super::demo_materialize::resolve_ffmpeg(Some("custom-ffmpeg.exe")).is_empty());
}
