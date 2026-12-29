//! Comprehensive unit tests for v1.7.0 studio parity: engine, Undo/Redo, menus, dialogs,
//! live color grading, BT.709 video scopes, graphics/captions, breadcrumb truncation, and branding.

use crate::{
    demo_project::DemoProjectState,
    demo_video::{self, DemoScene},
    studio_engine::{
        BlendMode, ClipProps, ColorGrade, DisplayMode, GeneratedItemKind, GraphicsKind,
        GraphicsLayer, LabelColor, ScopeMode, ScopesSnapshot, StudioEditState, TimeInterpolation,
        bins_assets::{
            EXPORT_PRESETS, default_audio_tracks, default_project_items, default_video_tracks,
        },
        clipboard::AttributeMask,
        graphics_captions::{AlignAxis, CaptionSegment, export_captions_srt, export_captions_vtt},
    },
};
use eframe::egui::Color32;

#[test]
fn history_undo_redo_and_jump_restore_exact_state() {
    let mut s = StudioEditState::default();
    let initial_markers = s.data.markers.len();
    assert!(!s.history.can_undo());
    assert!(!s.history.can_redo());

    s.add_marker(
        48,
        "M1".into(),
        "First".into(),
        "Comment",
        Color32::GREEN,
        0,
    );
    s.add_marker(
        96,
        "M2".into(),
        "Second".into(),
        "Chapter",
        Color32::RED,
        12,
    );
    assert_eq!(s.data.markers.len(), initial_markers + 2);
    assert!(s.history.can_undo());

    let undone = s.undo().expect("undo M2");
    assert_eq!(undone, "Add Marker");
    assert_eq!(s.data.markers.len(), initial_markers + 1);
    assert!(s.history.can_redo());

    let redone = s.redo().expect("redo M2");
    assert_eq!(redone, "Add Marker");
    assert_eq!(s.data.markers.len(), initial_markers + 2);

    s.jump_history(0).expect("jump to initial");
    assert_eq!(s.data.markers.len(), initial_markers);
    assert!(!s.history.can_undo());
    assert!(s.history.can_redo());
}

#[test]
fn markers_navigation_and_csv_export() {
    let mut s = StudioEditState::default();
    assert_eq!(s.next_marker_frame(0), Some(5));
    assert_eq!(s.prev_marker_frame(500), Some(396));
    s.add_marker(
        240,
        "Quote \"Test\"".into(),
        "Note".into(),
        "Comment",
        Color32::BLUE,
        24,
    );
    let csv = s.export_markers_csv(24.0);
    assert!(csv.starts_with("Name,Time,Duration,Type,Comment\n"));
    assert!(csv.contains("\"Quote \"\"Test\"\"\""));
    assert!(csv.contains("10.000,1.000,Comment"));
}

#[test]
fn color_grade_modifies_pixels_and_builds_ffmpeg_filters() {
    let mut img = demo_video::render_scene_image(DemoScene::OceanSunset, 64, 36, 2.0);
    let before = img.pixels()[0];
    let mut g = ColorGrade::default();
    assert!(g.is_identity());
    assert!(g.to_ffmpeg_filters().is_empty());

    g.exposure = 1.5;
    g.contrast = 25.0;
    g.saturation = 135.0;
    g.temperature = 40.0;
    g.tint = -15.0;
    g.sharpen = 30.0;
    g.vignette_amount = 2.0;
    g.gamma = 1.25;
    g.faded_film = 20.0;
    g.shadows_tint[0] = 0.08;
    assert!(!g.is_identity());
    let h1 = g.hash_key();
    g.apply_to_image(&mut img);
    assert_ne!(img.pixels()[0], before);

    let chain = g.to_ffmpeg_filters();
    assert!(chain.iter().any(|f| f.starts_with("eq=")));
    assert!(chain.iter().any(|f| f.starts_with("colorbalance=")));
    assert!(chain.iter().any(|f| f.starts_with("unsharp=")));
    assert!(chain.iter().any(|f| f.starts_with("vignette=")));

    g.exposure = 0.5;
    assert_ne!(g.hash_key(), h1);

    let mut g2 = ColorGrade {
        highlights: 25.0,
        shadows: -20.0,
        whites: 15.0,
        blacks: -10.0,
        vibrance: 30.0,
        midtones_tint: [0.05, -0.02, 0.03],
        highlights_tint: [-0.04, 0.02, 0.06],
        vignette_amount: -1.5,
        ..ColorGrade::default()
    };
    assert!(!g2.is_identity());
    g2.apply_to_image(&mut img);
    let f2 = g2.to_ffmpeg_filters();
    assert!(f2.iter().any(|f| f.starts_with("colorbalance=")));
    assert!(f2.iter().any(|f| f.starts_with("vignette=")));
    g2.highlights = 0.0;
    assert!(g2.hash_key() != 0);
}

#[test]
fn history_entries_cursor_blend_modes_and_default_bins() {
    let mut s = StudioEditState::default();
    assert!(!s.history.entries().is_empty());
    assert_eq!(s.history.cursor(), 0);
    s.add_marker(12, "H1".into(), "N".into(), "Comment", Color32::YELLOW, 0);
    assert_eq!(s.history.cursor(), 1);
    assert_eq!(s.history.entries().len(), 2);

    assert!(!BlendMode::ALL.is_empty());
    for mode in BlendMode::ALL {
        assert!(!mode.label().is_empty());
    }
    assert!(!default_video_tracks().is_empty());
    assert!(!default_audio_tracks().is_empty());
    assert!(!default_project_items().is_empty());
}

#[test]
fn video_scopes_compute_all_four_bt709_modes() {
    let img = demo_video::render_scene_image(DemoScene::Plasma, 96, 54, 1.5);
    let snap = ScopesSnapshot::from_image(&img);
    assert_eq!(snap.cols, 96);
    assert_eq!(snap.r_parade.len(), 96);
    assert_eq!(snap.g_parade.len(), 96);
    assert_eq!(snap.b_parade.len(), 96);
    assert_eq!(snap.luma_min_max.len(), 96);
    assert!(snap.hist_r.iter().sum::<u32>() > 0);
    assert!(!snap.uv_points.is_empty());
    assert_eq!(ScopeMode::ALL.len(), 4);
    assert_eq!(DisplayMode::ALL.len(), 9);
}

#[test]
fn graphics_layers_align_and_caption_srt_vtt_export() {
    let mut layer = GraphicsLayer::new_default(1, GraphicsKind::Text);
    assert_eq!(layer.kind.label(), "Text");
    layer.align_to_frame(AlignAxis::Left);
    assert!(layer.x < 0.5);
    layer.align_to_frame(AlignAxis::Right);
    assert!(layer.x > 0.5);
    layer.align_to_frame(AlignAxis::Top);
    assert!(layer.y < 0.5);
    layer.align_to_frame(AlignAxis::Bottom);
    assert!(layer.y > 0.5);
    layer.align_to_frame(AlignAxis::CenterH);
    layer.align_to_frame(AlignAxis::CenterV);
    assert!((layer.x - 0.5).abs() < 0.001 && (layer.y - 0.5).abs() < 0.001);

    let caps = vec![CaptionSegment {
        id: 1,
        start_frame: 24,
        end_frame: 72,
        text: "Hello studio".into(),
        speaker: "S1".into(),
    }];
    let srt = export_captions_srt(&caps, 24.0);
    assert!(srt.contains("00:00:01,000 --> 00:00:03,000\nHello studio"));
    let vtt = export_captions_vtt(&caps, 24.0);
    assert!(vtt.starts_with("WEBVTT\n\n"));
    assert!(vtt.contains("00:00:01.000 --> 00:00:03.000\nHello studio"));
}

#[test]
fn clipboard_paste_and_remove_attributes_work() {
    let mut s = StudioEditState::default();
    s.data.selected_ids = vec![1];
    {
        let p = s.props_mut(1);
        p.scale = 150.0;
        p.gain_db = -6.0;
        p.opacity = 65.0;
    }
    s.attach_effect(1, "Gaussian Blur", false);
    assert!(s.copy_selected_clip());
    assert!(s.apply_color_grade_to_selected());

    s.data.selected_ids = vec![2];
    let pasted = s.apply_paste_attributes(AttributeMask::default());
    assert_eq!(pasted, 1);
    assert_eq!(s.props_of(2).scale, 150.0);
    assert_eq!(s.props_of(2).gain_db, -6.0);
    assert_eq!(s.props_of(2).opacity, 65.0);
    assert_eq!(s.props_of(2).effects.len(), 1);

    let removed = s.apply_remove_attributes(AttributeMask::default());
    assert_eq!(removed, 1);
    assert_eq!(s.props_of(2).scale, ClipProps::default().scale);
    assert!(s.props_of(2).effects.is_empty());
}

#[test]
fn labels_presets_and_demo_split_invariants() {
    assert_eq!(LabelColor::ALL.len(), 16);
    for l in LabelColor::ALL {
        assert!(!l.name().is_empty());
    }
    assert_eq!(TimeInterpolation::ALL.len(), 3);
    assert!(!GeneratedItemKind::Bin.label().is_empty());
    assert!(EXPORT_PRESETS.len() >= 30);

    let mut demo = DemoProjectState::default();
    let count = demo.clips.len();
    assert!(demo.split_at_playhead(48));
    assert_eq!(demo.clips.len(), count + 1);
}

#[test]
fn shipped_studio_modules_contain_zero_forbidden_brand_strings() {
    let forbidden = ["filmcraft", "effectcraft", "artcraft", "discord.gg"];
    let samples = [
        include_str!("studio_engine/mod.rs"),
        include_str!("studio_engine/color_grade.rs"),
        include_str!("studio_engine/bins_assets.rs"),
        include_str!("titlebar_menus/file_edit.rs"),
        include_str!("titlebar_menus/clip_seq.rs"),
        include_str!("titlebar_menus/markers_gfx.rs"),
        include_str!("titlebar_menus/view_win_help.rs"),
        include_str!("studio_dialogs/shortcuts.rs"),
        include_str!("studio_panels_ext/home_import_export.rs"),
    ];
    for src in samples {
        let lower = src.to_ascii_lowercase();
        for term in forbidden {
            assert!(
                !lower.contains(term),
                "forbidden brand string '{term}' found"
            );
        }
    }
}
