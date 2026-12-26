//! Targeted regression tests for v1.3.0 UI, preferences, brand purge, overlays, and donor tools.
use super::{
    WizApp, preferences::PrefSection, root_test_cases::Port, studio_dock::StudioMode,
    studio_shell::MediaToolTab,
};
use eframe::egui::{self, Rect, pos2, vec2};
use nw_domain::preferences::{AccentSwatch, StudioPalette, contrast_ratio, parse_hex_rgb};
use std::sync::Arc;

fn render(ctx: &egui::Context, app: &mut WizApp, w: f32, h: f32) {
    let input = egui::RawInput {
        screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(w, h))),
        ..Default::default()
    };
    let mut out = ctx.run_ui(input, |ui| app.draw_ui(ui));
    out.textures_delta.clear();
}

#[test]
fn v13_defaults_14px_all_14_palettes_and_custom_hex_work() {
    let ctx = egui::Context::default();
    let mut app = WizApp::with_context(&ctx, Arc::new(Port::default()), "v13-test".into());
    assert_eq!(app.prefs.font_size, 14.0);
    assert_eq!(StudioPalette::ALL.len(), 14);
    assert_eq!(AccentSwatch::ALL.len(), 11);

    app.prefs.palette = StudioPalette::Custom;
    app.prefs.custom_bg_hex = "#10141A".into();
    app.prefs.custom_panel_hex = "#1A2230".into();
    app.prefs.custom_text_hex = "#F1F5F9".into();
    app.prefs.custom_border_hex = "#334155".into();
    app.prefs.accent = AccentSwatch::Custom;
    app.prefs.custom_accent_hex = "#38BDF8".into();
    app.prefs.brightness = 0.08;
    app.apply_preferences(&ctx);

    let bg = parse_hex_rgb(&app.prefs.custom_panel_hex).unwrap();
    let fg = parse_hex_rgb(&app.prefs.custom_text_hex).unwrap();
    assert!(contrast_ratio(bg, fg) > 8.0);
    render(&ctx, &mut app, 1440.0, 900.0);
}

#[test]
fn v13_transient_overlays_close_exclusively_and_prefs_stays_bounded() {
    let ctx = egui::Context::default();
    let mut app = WizApp::with_context(&ctx, Arc::new(Port::default()), "v13-test".into());
    app.prefs_open = true;
    app.donate_open = true;
    app.about_open = true;
    app.quick_export.open = true;
    app.palette.open = true;
    app.close_transient_overlays();
    assert!(
        !app.prefs_open
            && !app.donate_open
            && !app.about_open
            && !app.quick_export.open
            && !app.palette.open
    );

    // DD-002 regression: Preferences -> Media & Import stays bounded across frames
    app.prefs_open = true;
    app.pref_section = PrefSection::MediaImport;
    for _ in 0..8 {
        render(&ctx, &mut app, 1280.0, 800.0);
    }
    assert!(app.prefs_open);
}

#[test]
fn v13_commands_mode_and_quick_tools_panel_render_cleanly() {
    let ctx = egui::Context::default();
    let mut app = WizApp::with_context(&ctx, Arc::new(Port::default()), "v13-test".into());
    app.studio_mode = StudioMode::ImportTools;
    app.studio_tool = MediaToolTab::QuickTools;
    app.donor_tools.quick_result = "-vf fps=15,scale=480:-1".into();
    app.donor_tools.comp_result = "[0:v][1:v]hstack=inputs=2[v]".into();
    app.donor_tools.mux_in_dir = r"G:\Media\In".into();
    app.donor_tools.mux_out_dir = r"G:\Media\Out".into();
    render(&ctx, &mut app, 1440.0, 900.0);

    app.donor_tools.mux_out_dir = r"G:\Media\In\Nested".into();
    render(&ctx, &mut app, 1440.0, 900.0);

    app.guides.add_horizontal_center();
    app.guides.add_horizontal_center();
    app.guides.add_vertical_center();
    app.guides.add_vertical_center();
    assert_eq!(app.guides.horizontal_norm.len(), 2);
    assert_eq!(app.guides.vertical_norm.len(), 2);
    app.guides.crop_enabled = true;
    app.prefs.show_rulers = true;
    app.prefs.snap_to_guides = true;
    app.studio_mode = StudioMode::Edit;
    render(&ctx, &mut app, 1440.0, 900.0);
    app.guides.clear();
    assert!(app.guides.horizontal_norm.is_empty());

    app.prefs_open = true;
    for section in [
        PrefSection::Appearance,
        PrefSection::General,
        PrefSection::PerformanceGpu,
        PrefSection::Timeline,
        PrefSection::Engine,
    ] {
        app.pref_section = section;
        render(&ctx, &mut app, 1440.0, 900.0);
    }
    app.prefs_open = false;

    app.command_workspace.open = true;
    render(&ctx, &mut app, 1440.0, 900.0);
    assert!(app.command_workspace.open);
}
