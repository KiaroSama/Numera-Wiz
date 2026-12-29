//! Audited `View`, `Window` (31 items + Workspaces), and `Help` (Numera Wiz branded) menus.

use super::MenuAct;
use crate::{
    menu_bar::menu_item, studio_dock::WorkspacePreset, studio_engine::DisplayMode,
    studio_shell::MediaToolTab, theme::Tokens, titlebar::inline_menu_button,
};
use eframe::egui;
use nw_domain::preferences::StudioPalette;

#[allow(clippy::too_many_arguments)]
pub(super) fn render_view_menu(
    ui: &mut egui::Ui,
    t: Tokens,
    mark_open: impl Fn(),
    proxies: bool,
    hq: bool,
    display_mode: DisplayMode,
    rulers: bool,
    safe_margins: bool,
    guides_locked: bool,
    snap_guides: bool,
    dyn_wave: bool,
    multicam: bool,
    act: &mut Option<MenuAct>,
) {
    inline_menu_button(ui, t, "View", mark_open, |ui| {
        if menu_item(
            ui,
            true,
            if proxies {
                "✓ Toggle Proxies"
            } else {
                "Toggle Proxies"
            },
            "",
        ) {
            *act = Some(MenuAct::ToggleProxies);
        }
        if menu_item(ui, true, "Zoom In", "=") {
            *act = Some(MenuAct::ZoomIn);
        }
        if menu_item(ui, true, "Zoom Out", "-") {
            *act = Some(MenuAct::ZoomOut);
        }
        if menu_item(ui, true, "Zoom to Sequence", "\\") {
            *act = Some(MenuAct::ZoomToSeq);
        }
        ui.separator();
        if menu_item(
            ui,
            true,
            if hq {
                "✓ High Quality Playback"
            } else {
                "High Quality Playback"
            },
            "",
        ) {
            *act = Some(MenuAct::ToggleHighQuality);
        }
        ui.menu_button("Display Mode", |ui| {
            for m in DisplayMode::ALL {
                let lbl = if m == display_mode {
                    format!("✓ {}", m.label())
                } else {
                    m.label().into()
                };
                if menu_item(ui, true, &lbl, "") {
                    *act = Some(MenuAct::SetDisplayMode(m));
                }
            }
        });
        ui.separator();
        if menu_item(
            ui,
            true,
            if rulers {
                "✓ Show Rulers"
            } else {
                "Show Rulers"
            },
            "",
        ) {
            *act = Some(MenuAct::ToggleRulers);
        }
        if menu_item(
            ui,
            true,
            if safe_margins {
                "✓ Show Safe Margins"
            } else {
                "Show Safe Margins"
            },
            "",
        ) {
            *act = Some(MenuAct::ToggleGuides);
        }
        if menu_item(
            ui,
            true,
            if guides_locked {
                "✓ Lock Guides"
            } else {
                "Lock Guides"
            },
            "",
        ) {
            *act = Some(MenuAct::ToggleLockGuides);
        }
        if menu_item(
            ui,
            true,
            if snap_guides {
                "✓ Snap in Program Monitor"
            } else {
                "Snap in Program Monitor"
            },
            "",
        ) {
            *act = Some(MenuAct::ToggleSnapGuides);
        }
        if menu_item(ui, true, "Add Horizontal Guide", "") {
            *act = Some(MenuAct::AddHorizontalGuide);
        }
        if menu_item(ui, true, "Add Vertical Guide", "") {
            *act = Some(MenuAct::AddVerticalGuide);
        }
        if menu_item(ui, true, "Clear Guides", "") {
            *act = Some(MenuAct::ClearGuides);
        }
        ui.separator();
        if menu_item(
            ui,
            true,
            if dyn_wave {
                "✓ Dynamic Audio Waveforms"
            } else {
                "Dynamic Audio Waveforms"
            },
            "",
        ) {
            *act = Some(MenuAct::ToggleDynamicWaveforms);
        }
        if menu_item(
            ui,
            true,
            if multicam {
                "✓ Multi-Camera View"
            } else {
                "Multi-Camera View"
            },
            "Shift+0",
        ) {
            *act = Some(MenuAct::ToggleMulticam);
        }
        ui.menu_button("Appearance", |ui| {
            if menu_item(ui, true, "Switch Dark / Light Theme", "") {
                *act = Some(MenuAct::ToggleTheme);
            }
            for p in [
                StudioPalette::Obsidian,
                StudioPalette::Graphite,
                StudioPalette::Daylight,
            ] {
                if menu_item(ui, true, p.label(), "") {
                    *act = Some(MenuAct::Palette(p));
                }
            }
        });
    });
}

pub(super) fn render_window_menu(
    ui: &mut egui::Ui,
    t: Tokens,
    mark_open: impl Fn(),
    switch_ok: bool,
    current_ws: WorkspacePreset,
    act: &mut Option<MenuAct>,
) {
    inline_menu_button(ui, t, "Window", mark_open, |ui| {
        ui.menu_button("Workspaces", |ui| {
            for preset in WorkspacePreset::ALL {
                let lbl = if preset == current_ws {
                    format!("✓ {}", preset.label())
                } else {
                    preset.label().into()
                };
                if menu_item(ui, switch_ok, &lbl, "") {
                    *act = Some(MenuAct::Workspace(preset));
                }
            }
        });
        ui.separator();
        for (lbl, id, sc) in [
            ("Project", "project", "Shift+1"),
            ("Media Browser", "media_browser", "Shift+8"),
            ("Libraries", "libraries", ""),
            ("Info", "info", ""),
            ("Effects", "effects", "Shift+7"),
            ("Markers", "markers", ""),
            ("History", "history", ""),
            ("Source", "source", "Shift+2"),
            ("Effect Controls", "effect_controls", "Shift+5"),
            ("Audio Clip Mixer", "audio_mixer", "Shift+9"),
            ("Metadata", "metadata", ""),
            ("Program", "program", "Shift+4"),
            ("Timeline", "timeline", "Shift+3"),
            ("Color Grading", "color", ""),
            ("Video Scopes", "scopes", ""),
            ("Reference Monitor", "reference", ""),
            ("Essential Graphics", "essential_graphics", ""),
            ("Properties", "properties", ""),
            ("Text", "text", ""),
        ] {
            if menu_item(ui, switch_ok, lbl, sc) {
                *act = Some(MenuAct::FocusPanel(id));
            }
        }
        ui.separator();
        if menu_item(ui, switch_ok, "Media Tools (FFmWiz & MuxCls)", "") {
            *act = Some(MenuAct::OpenImport(MediaToolTab::QuickTools));
        }
        if menu_item(ui, switch_ok, "Editor Workspace", "") {
            *act = Some(MenuAct::OpenEdit);
        }
        if menu_item(ui, true, "Events Log", "") {
            *act = Some(MenuAct::OpenEvents);
        }
    });
}

pub(super) fn render_help_menu(
    ui: &mut egui::Ui,
    t: Tokens,
    mark_open: impl Fn(),
    act: &mut Option<MenuAct>,
) -> f32 {
    let resp = inline_menu_button(ui, t, "Help", mark_open, |ui| {
        if menu_item(ui, true, "Donate / Support Numera Wiz…", "") {
            *act = Some(MenuAct::OpenDonate);
        }
        if menu_item(ui, true, "Numera Wiz on GitHub", "") {
            *act = Some(MenuAct::OpenRepo);
        }
        if menu_item(ui, true, "Report an Issue…", "") {
            *act = Some(MenuAct::OpenIssues);
        }
        ui.separator();
        if menu_item(ui, true, "System Compatibility Report…", "") {
            *act = Some(MenuAct::SystemReport);
        }
        if menu_item(ui, true, "About Numera Wiz…", "") {
            *act = Some(MenuAct::OpenAbout);
        }
    });
    resp.rect.max.x
}
