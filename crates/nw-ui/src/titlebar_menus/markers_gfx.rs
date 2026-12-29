//! Audited `Markers` and `Graphics` menus with nested submenus.

use super::MenuAct;
use crate::{
    menu_bar::menu_item, studio_engine::GraphicsKind, studio_shell::MediaToolTab, theme::Tokens,
    titlebar::inline_menu_button,
};
use eframe::egui;

pub(super) fn render_markers_menu(
    ui: &mut egui::Ui,
    t: Tokens,
    mark_open: impl Fn(),
    has_markers: bool,
    ripple_markers: bool,
    act: &mut Option<MenuAct>,
) {
    inline_menu_button(ui, t, "Markers", mark_open, |ui| {
        if menu_item(ui, true, "Mark In", "I") {
            *act = Some(MenuAct::MarkIn);
        }
        if menu_item(ui, true, "Mark Out", "O") {
            *act = Some(MenuAct::MarkOut);
        }
        if menu_item(ui, true, "Mark Clip", "X") {
            *act = Some(MenuAct::MarkClip);
        }
        ui.separator();
        if menu_item(ui, true, "Go to In", "Shift+I") {
            *act = Some(MenuAct::GoToIn);
        }
        if menu_item(ui, true, "Go to Out", "Shift+O") {
            *act = Some(MenuAct::GoToOut);
        }
        if menu_item(ui, true, "Clear In", "Ctrl+Shift+I") {
            *act = Some(MenuAct::ClearIn);
        }
        if menu_item(ui, true, "Clear Out", "Ctrl+Shift+O") {
            *act = Some(MenuAct::ClearOut);
        }
        if menu_item(ui, true, "Clear In and Out", "Ctrl+Shift+X") {
            *act = Some(MenuAct::ClearInOut);
        }
        ui.separator();
        if menu_item(ui, true, "Add Marker", "M") {
            *act = Some(MenuAct::AddMarker);
        }
        if menu_item(ui, true, "Add Chapter Marker…", "") {
            *act = Some(MenuAct::AddChapterMarker);
        }
        if menu_item(ui, has_markers, "Go to Next Marker", "Shift+M") {
            *act = Some(MenuAct::NextMarker);
        }
        if menu_item(ui, has_markers, "Go to Previous Marker", "Ctrl+Shift+M") {
            *act = Some(MenuAct::PrevMarker);
        }
        if menu_item(ui, has_markers, "Export Markers as CSV", "") {
            *act = Some(MenuAct::ExportMarkersCsv);
        }
        if menu_item(ui, has_markers, "Clear Markers", "Ctrl+Alt+Shift+M") {
            *act = Some(MenuAct::ClearMarkers);
        }
        ui.separator();
        if menu_item(
            ui,
            true,
            if ripple_markers {
                "✓ Ripple Sequence Markers"
            } else {
                "Ripple Sequence Markers"
            },
            "",
        ) {
            *act = Some(MenuAct::ToggleRippleMarkers);
        }
        if menu_item(ui, true, "Chapters & Cues Tool…", "") {
            *act = Some(MenuAct::OpenImport(MediaToolTab::StreamCleanup));
        }
    });
}

pub(super) fn render_graphics_menu(
    ui: &mut egui::Ui,
    t: Tokens,
    mark_open: impl Fn(),
    has_layer: bool,
    switch_ok: bool,
    act: &mut Option<MenuAct>,
) {
    inline_menu_button(ui, t, "Graphics", mark_open, |ui| {
        ui.menu_button("New Layer", |ui| {
            for (kind, sc) in [
                (GraphicsKind::Text, "Ctrl+T"),
                (GraphicsKind::VerticalText, ""),
                (GraphicsKind::Rectangle, "Ctrl+Alt+R"),
                (GraphicsKind::Ellipse, "Ctrl+Alt+E"),
                (GraphicsKind::Polygon, ""),
            ] {
                if menu_item(ui, true, kind.label(), sc) {
                    *act = Some(MenuAct::NewLayer(kind));
                }
            }
        });
        ui.menu_button("Align to Video Frame", |ui| {
            for (idx, lbl) in [
                (0u8, "Left"),
                (1, "Center Horizontally"),
                (2, "Right"),
                (3, "Top"),
                (4, "Center Vertically"),
                (5, "Bottom"),
            ] {
                if menu_item(ui, has_layer, lbl, "") {
                    *act = Some(MenuAct::AlignLayer(idx));
                }
            }
        });
        ui.menu_button("Arrange", |ui| {
            for (idx, lbl, sc) in [
                (0u8, "Bring to Front", "Ctrl+Shift+]"),
                (1, "Bring Forward", "Ctrl+]"),
                (2, "Send Backward", "Ctrl+["),
                (3, "Send to Back", "Ctrl+Shift+["),
            ] {
                if menu_item(ui, has_layer, lbl, sc) {
                    *act = Some(MenuAct::ArrangeLayer(idx));
                }
            }
        });
        ui.separator();
        if menu_item(ui, has_layer, "Reset All Parameters", "") {
            *act = Some(MenuAct::ResetGraphics);
        }
        ui.separator();
        if menu_item(ui, switch_ok, "Burn Subtitles / Captions…", "") {
            *act = Some(MenuAct::OpenImport(MediaToolTab::SubtitlesAndCovers));
        }
        if menu_item(ui, switch_ok, "Effects Catalog (481)…", "") {
            *act = Some(MenuAct::OpenEffects);
        }
    });
}
