//! Headless egui rendering and dispatch tests covering v1.7.0 menus, dialogs, panels,
//! live Color Grading + Video Scopes, Graphics/Captions overlays, and Export/Home modes.

use super::{
    WizApp,
    root_test_cases::Port,
    studio_dialogs::StudioDialog,
    studio_dock::WorkspacePreset,
    studio_engine::{
        DisplayMode, GeneratedItemKind, GraphicsKind, GraphicsLayer, LabelColor, ScopeMode,
        TimeInterpolation, clipboard::AttributeMask, graphics_captions::CaptionSegment,
    },
    studio_shell::MediaToolTab,
    theme::{self, ThemeKind},
    titlebar_menus::MenuAct,
};
use eframe::egui;
use nw_domain::preferences::StudioPalette;
use serde_json::json;
use std::sync::Arc;

fn raw_input(width: f32, height: f32) -> egui::RawInput {
    egui::RawInput {
        screen_rect: Some(egui::Rect::from_min_size(
            egui::Pos2::ZERO,
            egui::vec2(width, height),
        )),
        ..egui::RawInput::default()
    }
}

fn boot() -> (egui::Context, WizApp) {
    let ctx = egui::Context::default();
    let port = Arc::new(Port::default());
    let mut app = WizApp::with_context(&ctx, port.clone(), "studio-parity-ui-test".into());
    let empty_assets = json!({"schema_version":1,"project_revision":null,"snapshot_id":"a","snapshot_expires_at":"30","projection":"assets.summary.v1","items":[],"next_cursor":null,"event_cursor":null,"total_count":0,"count_accuracy":"exact"});
    let empty_jobs = json!({"schema_version":1,"project_revision":null,"snapshot_id":"j","snapshot_expires_at":"30","projection":"jobs.summary.v1","items":[],"next_cursor":null,"event_cursor":null,"total_count":0,"count_accuracy":"exact"});
    port.complete(empty_assets);
    app.receive(&ctx);
    port.complete(empty_jobs);
    app.receive(&ctx);
    (ctx, app)
}

#[test]
fn inline_menus_render_all_nine_menus_and_submenus() {
    let (ctx, mut app) = boot();
    let t = theme::Tokens::for_kind(ThemeKind::Dark);
    ctx.memory_mut(|m| m.set_everything_is_visible(true));
    ctx.run_ui(raw_input(1600.0, 900.0), |ui| {
        let max_x = app.inline_menus(ui, t, true, true, true, true);
        assert!(max_x > 100.0);
    })
    .drop_without_applying_deltas();
    // Also exercise checked/selected branch states
    app.studio.data.selected_ids = vec![1];
    app.demo.selected_clip_id = Some(1);
    app.studio.data.selected_layer = Some(1);
    app.studio.data.captions.push(CaptionSegment {
        id: 1,
        start_frame: 0,
        end_frame: 120,
        text: "Cap".into(),
        speaker: "S".into(),
    });
    app.studio.proxies_enabled = true;
    app.studio.high_quality_playback = true;
    app.studio.guides_locked = true;
    app.studio.ripple_markers = true;
    app.studio.selection_follows_playhead = true;
    app.studio.show_through_edits = true;
    app.studio.dynamic_waveforms = true;
    app.studio.multicam_view = true;
    app.project_dirty = true;
    ctx.run_ui(raw_input(1600.0, 900.0), |ui| {
        let _ = app.inline_menus(ui, t, true, true, true, true);
    })
    .drop_without_applying_deltas();
}

#[test]
fn dispatch_menu_actions_cover_core_studio_commands() {
    let (ctx, mut app) = boot();
    let actions = [
        MenuAct::SelectAll,
        MenuAct::Copy,
        MenuAct::Paste,
        MenuAct::DuplicateClip,
        MenuAct::SetLabel(LabelColor::Mango),
        MenuAct::ToggleClipEnabled,
        MenuAct::ToggleClipLinked,
        MenuAct::ToggleClipGrouped,
        MenuAct::TimeInterp(TimeInterpolation::OpticalFlow),
        MenuAct::ApplyDefaultTransition,
        MenuAct::InsertClip,
        MenuAct::OverwriteClip,
        MenuAct::AddEdit,
        MenuAct::AddEditAllTracks,
        MenuAct::Lift,
        MenuAct::Extract,
        MenuAct::CloseGap,
        MenuAct::ToggleSnap,
        MenuAct::ToggleLinkedSel,
        MenuAct::ToggleSelFollows,
        MenuAct::ToggleThroughEdits,
        MenuAct::AddCaptionAtPlayhead,
        MenuAct::CaptionsFromTranscript,
        MenuAct::ToggleCaptions,
        MenuAct::MarkIn,
        MenuAct::MarkOut,
        MenuAct::MarkClip,
        MenuAct::GoToIn,
        MenuAct::GoToOut,
        MenuAct::ClearIn,
        MenuAct::ClearOut,
        MenuAct::ClearInOut,
        MenuAct::AddMarker,
        MenuAct::NextMarker,
        MenuAct::PrevMarker,
        MenuAct::ToggleRippleMarkers,
        MenuAct::NewLayer(GraphicsKind::Text),
        MenuAct::AlignLayer(0),
        MenuAct::AlignLayer(3),
        MenuAct::ArrangeLayer(0),
        MenuAct::ArrangeLayer(2),
        MenuAct::ResetGraphics,
        MenuAct::ToggleProxies,
        MenuAct::ZoomIn,
        MenuAct::ZoomOut,
        MenuAct::ZoomToSeq,
        MenuAct::ToggleHighQuality,
        MenuAct::SetDisplayMode(DisplayMode::Red),
        MenuAct::ToggleRulers,
        MenuAct::ToggleGuides,
        MenuAct::ToggleLockGuides,
        MenuAct::ToggleSnapGuides,
        MenuAct::AddHorizontalGuide,
        MenuAct::AddVerticalGuide,
        MenuAct::ClearGuides,
        MenuAct::ToggleDynamicWaveforms,
        MenuAct::ToggleMulticam,
        MenuAct::ToggleTheme,
        MenuAct::Palette(StudioPalette::Obsidian),
        MenuAct::Workspace(WorkspacePreset::Color),
        MenuAct::FocusPanel("project"),
        MenuAct::FocusPanel("media_browser"),
        MenuAct::FocusPanel("libraries"),
        MenuAct::FocusPanel("info"),
        MenuAct::FocusPanel("effects"),
        MenuAct::FocusPanel("markers"),
        MenuAct::FocusPanel("history"),
        MenuAct::FocusPanel("source"),
        MenuAct::FocusPanel("effect_controls"),
        MenuAct::FocusPanel("audio_mixer"),
        MenuAct::FocusPanel("metadata"),
        MenuAct::FocusPanel("program"),
        MenuAct::FocusPanel("color"),
        MenuAct::FocusPanel("scopes"),
        MenuAct::FocusPanel("reference"),
        MenuAct::FocusPanel("timeline"),
        MenuAct::OpenImport(MediaToolTab::QuickTools),
        MenuAct::OpenEdit,
        MenuAct::OpenEffects,
        MenuAct::OpenEvents,
        MenuAct::OpenDonate,
        MenuAct::OpenAbout,
        MenuAct::TogglePlay,
        MenuAct::OpenHome,
        MenuAct::Save,
        MenuAct::Revert,
        MenuAct::MakeOffline,
        MenuAct::SetLanguage("English"),
        MenuAct::ExportMarkersCsv,
        MenuAct::ExportCaptionsSrt,
        MenuAct::NewProject,
        MenuAct::NewSequence,
        MenuAct::NewGenerated(GeneratedItemKind::ColorMatte),
        MenuAct::ProjectSettings(0),
        MenuAct::ProjectManager,
        MenuAct::SequenceSettings,
        MenuAct::AddTracks,
        MenuAct::DeleteTracks,
        MenuAct::SpeedDuration,
        MenuAct::AudioGain,
        MenuAct::AudioChannels,
        MenuAct::PasteAttributes,
        MenuAct::RemoveAttributes,
        MenuAct::Find,
        MenuAct::AddChapterMarker,
        MenuAct::ExportFrame,
        MenuAct::SystemReport,
        MenuAct::OpenShortcuts,
        MenuAct::OpenPrefs,
        MenuAct::OpenPalette,
        MenuAct::ToggleQuickExport,
        MenuAct::Undo,
        MenuAct::Redo,
        MenuAct::Cut,
        MenuAct::SelectAll,
        MenuAct::ClearClip,
        MenuAct::SelectAll,
        MenuAct::RippleDelete,
        MenuAct::DeselectAll,
        MenuAct::ClearMarkers,
        MenuAct::ImportFromMediaBrowser,
        MenuAct::OpenExport,
        MenuAct::RequestClose,
        MenuAct::OpenCommands,
        MenuAct::LinkMedia,
        MenuAct::AlignLayer(1),
        MenuAct::AlignLayer(2),
        MenuAct::AlignLayer(4),
        MenuAct::AlignLayer(5),
        MenuAct::ArrangeLayer(1),
        MenuAct::ArrangeLayer(3),
        MenuAct::OpenDemoProject,
    ];
    for act in actions {
        app.dispatch_menu_action(act, &ctx);
    }
    assert_eq!(app.demo.title, "Numera Wiz – Demo Project");
}

#[test]
fn studio_dialogs_render_all_variants_without_panic() {
    let (ctx, mut app) = boot();
    let t = theme::Tokens::for_kind(ThemeKind::Dark);
    ctx.memory_mut(|m| m.set_everything_is_visible(true));
    let dialogs = [
        StudioDialog::NewProject {
            name: "Test".into(),
        },
        StudioDialog::NewSequence {
            name: "Seq".into(),
            width: 1920,
            height: 1080,
            fps: 24.0,
        },
        StudioDialog::SequenceSettings { tab: 0 },
        StudioDialog::SequenceSettings { tab: 1 },
        StudioDialog::SequenceSettings { tab: 2 },
        StudioDialog::ProjectSettings { tab: 0 },
        StudioDialog::ProjectSettings { tab: 1 },
        StudioDialog::ProjectSettings { tab: 2 },
        StudioDialog::ProjectManager,
        StudioDialog::SpeedDuration {
            speed_pct: 120.0,
            reverse: false,
            maintain_pitch: true,
            ripple: false,
            interp: TimeInterpolation::FrameBlending,
        },
        StudioDialog::AudioGain { mode: 0, db: -3.0 },
        StudioDialog::AudioChannels { channels: 2 },
        StudioDialog::AddTracks { video: 1, audio: 1 },
        StudioDialog::DeleteTracks {
            empty_video: true,
            empty_audio: true,
        },
        StudioDialog::GeneratedItem {
            kind: GeneratedItemKind::BarsAndTone,
            name: "Bars".into(),
            seconds: 10.0,
        },
        StudioDialog::EditMarker {
            name: "M".into(),
            comment: "C".into(),
            kind: "Comment",
            duration_frames: 0,
            color_idx: 0,
        },
        StudioDialog::PasteAttributes {
            mask: AttributeMask::default(),
        },
        StudioDialog::RemoveAttributes {
            mask: AttributeMask::default(),
        },
        StudioDialog::Find {
            query: "Ocean".into(),
        },
        StudioDialog::KeyboardShortcuts {
            search: String::new(),
            selected_key: "V".into(),
            preset: "Numera Wiz Default".into(),
        },
        StudioDialog::SystemReport,
        StudioDialog::ExportFrame {
            path: "frame.png".into(),
            format: "PNG",
        },
    ];
    for dlg in dialogs {
        app.active_dialog = Some(dlg);
        ctx.run_ui(raw_input(1440.0, 900.0), |ui| {
            app.render_studio_dialog(ui.ctx(), t);
        })
        .drop_without_applying_deltas();
    }
    app.active_dialog = Some(StudioDialog::SystemReport);
    let mut esc_input = raw_input(1440.0, 900.0);
    esc_input.events.push(egui::Event::Key {
        key: egui::Key::Escape,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: egui::Modifiers::NONE,
    });
    ctx.run_ui(esc_input, |ui| {
        app.render_studio_dialog(ui.ctx(), t);
    })
    .drop_without_applying_deltas();
    assert!(app.active_dialog.is_none());
}

#[test]
fn studio_ext_panels_and_program_overlays_render_cleanly() {
    let (ctx, mut app) = boot();
    let t = theme::Tokens::for_kind(ThemeKind::Dark);
    ctx.memory_mut(|m| m.set_everything_is_visible(true));

    // Unselected states
    ctx.run_ui(raw_input(1440.0, 900.0), |ui| {
        app.render_ext_color_grading(ui, t);
        app.render_ext_effect_controls(ui, t);
        app.render_ext_properties(ui, t);
        app.render_ext_essential_graphics(ui, t);
        app.render_ext_metadata_info(ui, t);
    })
    .drop_without_applying_deltas();

    // Populated clip-selected + graded + layers + captions states
    app.studio.data.selected_ids = vec![1];
    app.demo.selected_clip_id = Some(1);
    app.studio.apply_color_grade_to_selected();
    app.studio.props_mut(1).grade.exposure = 0.6;
    app.studio.attach_effect(1, "Gaussian Blur", false);
    for (id, kind) in [
        (10, GraphicsKind::Text),
        (11, GraphicsKind::Rectangle),
        (12, GraphicsKind::Ellipse),
        (13, GraphicsKind::Polygon),
    ] {
        app.studio
            .data
            .layers
            .push(GraphicsLayer::new_default(id, kind));
    }
    app.studio.data.selected_layer = Some(10);
    app.studio.data.captions.push(CaptionSegment {
        id: 1,
        start_frame: 0,
        end_frame: 200,
        text: "Opening caption".into(),
        speaker: "Host".into(),
    });
    app.studio.export_queue.push((
        "Main_Edit.mp4".into(),
        "Match Source - High Bitrate".into(),
        "Exports".into(),
    ));
    app.demo.home_open = true;

    for mode in ScopeMode::ALL {
        app.studio.scope_mode = mode;
        ctx.run_ui(raw_input(1440.0, 900.0), |ui| {
            app.render_ext_video_scopes(ui, t);
        })
        .drop_without_applying_deltas();
    }
    ctx.run_ui(raw_input(1440.0, 900.0), |ui| {
        app.render_ext_color_grading(ui, t);
        app.render_ext_effect_controls(ui, t);
        app.render_ext_properties(ui, t);
        app.render_ext_audio_mixer(ui, t);
        app.render_ext_essential_graphics(ui, t);
        app.render_ext_text_panel(ui, t);
        app.render_ext_markers(ui, t);
        app.render_ext_history(ui, t);
        app.render_ext_effects_quick(ui, t);
        app.render_ext_metadata_info(ui, t);
        app.render_ext_media_browser(ui, t);
        app.render_ext_export_workspace(ui, &ctx, t);
        app.render_ext_home_overlay(ui.ctx(), t);
    })
    .drop_without_applying_deltas();
    for dm in [
        DisplayMode::Composite,
        DisplayMode::Red,
        DisplayMode::Green,
        DisplayMode::Blue,
        DisplayMode::Alpha,
    ] {
        app.studio.display_mode = dm;
        app.demo.program_tex = None;
        ctx.run_ui(raw_input(1280.0, 720.0), |ui| {
            app.render_ref_program_panel(ui, &ctx, t, true);
        })
        .drop_without_applying_deltas();
    }
}
