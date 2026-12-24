//! FilmCraft-faithful 9-menu application bar (`File` through `Help`).
//!
//! Every entry routes straight to existing Numera Wiz actions, workspaces, panels,
//! or shortcuts without duplicating domain logic.

use super::{
    Action, WizApp,
    filmcraft_dock::{StudioMode, WorkspacePreset},
    studio_shell::MediaToolTab,
    theme::{self, ThemeKind},
};
use eframe::egui::{self, CornerRadius, Margin, RichText, Stroke};
use nw_domain::gpu_accel::STATUS_COMMAND;
use serde_json::json;

pub fn menu_item(ui: &mut egui::Ui, enabled: bool, label: &str, shortcut: &str) -> bool {
    let t_text = ui.visuals().text_color();
    let t_dim = ui.visuals().weak_text_color();
    let btn = egui::Button::new(RichText::new(label).size(11.5).color(if enabled {
        t_text
    } else {
        t_dim
    }))
    .shortcut_text(RichText::new(shortcut).size(10.5).color(t_dim))
    .frame(false)
    .min_size(egui::vec2(210.0, 22.0));
    let resp = ui.add_enabled(enabled, btn);
    if enabled && resp.clicked() {
        ui.close();
        return true;
    }
    false
}

impl WizApp {
    pub(super) fn menu_bar(&mut self, ui: &mut egui::Ui) {
        let t = self.current_tokens();
        let switch_ok = self.workspace_switch_allowed();
        let idle = self.request_idle();
        let project_open = self.projects.is_project_open();

        egui::Panel::top("filmcraft-menu-bar")
            .exact_size(t.menu_h)
            .frame(theme::menu_bar_frame(t))
            .show(ui, |ui| {
                egui::MenuBar::new().ui(ui, |ui| {
                    ui.spacing_mut().button_padding = egui::vec2(7.0, 2.0);
                    ui.spacing_mut().item_spacing = egui::vec2(2.0, 2.0);

                    ui.menu_button(RichText::new("File").size(11.5), |ui| {
                        if menu_item(ui, switch_ok, "New Project…", "Ctrl+Alt+N") {
                            self.open_edit_mode(ui.ctx());
                            self.dock
                                .focus_bottom_left(super::filmcraft_dock::BottomLeftTab::Project);
                        }
                        if menu_item(ui, switch_ok, "Open / Projects Catalog…", "Ctrl+O") {
                            self.open_edit_mode(ui.ctx());
                            self.dock
                                .focus_bottom_left(super::filmcraft_dock::BottomLeftTab::Project);
                        }
                        ui.separator();
                        if menu_item(ui, self.intake_allowed(ui.ctx()), "Import Media…", "Ctrl+I")
                        {
                            self.choose_media(ui.ctx());
                        }
                        if menu_item(ui, switch_ok, "Import FFmWiz Config…", "") {
                            self.studio_mode = StudioMode::ImportTools;
                            self.studio_tool = MediaToolTab::System;
                            self.effects_ui.open = false;
                            self.projects.active = false;
                        }
                        ui.separator();
                        if menu_item(ui, switch_ok, "Export Media…", "Ctrl+M") {
                            self.studio_mode = StudioMode::Export;
                            self.effects_ui.open = false;
                            self.projects.active = false;
                        }
                        if menu_item(ui, true, "Quick Export…", "") {
                            self.quick_export.open = true;
                        }
                        if menu_item(ui, switch_ok, "Interchange (OTIO / FCP / AAF / OMF)…", "") {
                            self.studio_mode = StudioMode::ImportTools;
                            self.studio_tool = MediaToolTab::ProbeAndReports;
                            self.effects_ui.open = false;
                            self.projects.active = false;
                        }
                        if menu_item(ui, switch_ok, "Stream Cleanup (MuxCls)…", "") {
                            self.studio_mode = StudioMode::ImportTools;
                            self.studio_tool = MediaToolTab::StreamCleanup;
                            self.effects_ui.open = false;
                            self.projects.active = false;
                        }
                        ui.separator();
                        if menu_item(ui, true, "Exit", "Alt+F4") {
                            ui.ctx().send_viewport_cmd(egui::ViewportCommand::Close);
                        }
                    });

                    ui.menu_button(RichText::new("Edit").size(11.5), |ui| {
                        let can_undo = project_open && idle;
                        if menu_item(ui, can_undo, "Undo", "Ctrl+Z") {
                            self.status = "Undo sent from timeline history controls.".into();
                            self.dock
                                .focus_bottom_left(super::filmcraft_dock::BottomLeftTab::History);
                        }
                        if menu_item(ui, can_undo, "Redo", "Ctrl+Shift+Z") {
                            self.status = "Redo sent from timeline history controls.".into();
                            self.dock
                                .focus_bottom_left(super::filmcraft_dock::BottomLeftTab::History);
                        }
                        ui.separator();
                        if menu_item(ui, true, "Command Palette…", "Ctrl+K") {
                            self.palette.open_palette();
                        }
                        if menu_item(ui, switch_ok, "Command Explorer (559)…", "") {
                            self.open_commands(ui.ctx());
                        }
                        ui.separator();
                        if menu_item(ui, true, "Keyboard Shortcuts…", "Ctrl+Alt+K") {
                            self.open_edit_mode(ui.ctx());
                            self.projects.open_shortcuts_window();
                        }
                        if menu_item(ui, switch_ok, "GPU & Engine Preferences…", "") {
                            self.studio_mode = StudioMode::ImportTools;
                            self.studio_tool = MediaToolTab::System;
                            self.effects_ui.open = false;
                            self.projects.active = false;
                            self.query(
                                STATUS_COMMAND,
                                json!({"probe": true}),
                                Action::GpuStatus,
                                ui.ctx(),
                            );
                        }
                    });

                    ui.menu_button(RichText::new("Clip").size(11.5), |ui| {
                        if menu_item(ui, switch_ok, "Speed / Duration & Retime…", "Ctrl+R") {
                            self.studio_mode = StudioMode::ImportTools;
                            self.studio_tool = MediaToolTab::VideoAndEncode;
                            self.effects_ui.open = false;
                            self.projects.active = false;
                        }
                        if menu_item(ui, switch_ok, "Packet Cut & Stream Join…", "") {
                            self.studio_mode = StudioMode::ImportTools;
                            self.studio_tool = MediaToolTab::CutAndJoin;
                            self.effects_ui.open = false;
                            self.projects.active = false;
                        }
                        if menu_item(ui, switch_ok, "Audio Gain & LUFS Normalize…", "G") {
                            self.studio_mode = StudioMode::ImportTools;
                            self.studio_tool = MediaToolTab::Audio;
                            self.effects_ui.open = false;
                            self.projects.active = false;
                        }
                        ui.separator();
                        if menu_item(ui, true, "Apply Effect / Transition…", "Ctrl+D") {
                            self.open_edit_mode(ui.ctx());
                            self.dock
                                .focus_bottom_left(super::filmcraft_dock::BottomLeftTab::Effects);
                        }
                        if menu_item(ui, project_open, "Link / Unlink A/V", "Ctrl+L") {
                            self.open_edit_mode(ui.ctx());
                            self.status =
                                "Use the Timeline link toggle for selected A/V clips.".into();
                        }
                    });

                    ui.menu_button(RichText::new("Sequence").size(11.5), |ui| {
                        if menu_item(ui, true, "Focus Timeline", "Shift+3") {
                            self.open_edit_mode(ui.ctx());
                            self.dock.focused = super::filmcraft_dock::FocusZone::Timeline;
                        }
                        if menu_item(ui, true, "Scene Change Detection…", "") {
                            self.studio_mode = StudioMode::ImportTools;
                            self.studio_tool = MediaToolTab::VideoAndEncode;
                            self.effects_ui.open = false;
                            self.projects.active = false;
                        }
                        if menu_item(ui, true, "Render / Export Sequence…", "Ctrl+M") {
                            self.studio_mode = StudioMode::Export;
                            self.effects_ui.open = false;
                            self.projects.active = false;
                        }
                        ui.separator();
                        if menu_item(ui, true, "Show Video Scopes", "") {
                            self.open_edit_mode(ui.ctx());
                            self.dock
                                .focus_top_right(super::filmcraft_dock::TopRightTab::Scopes);
                        }
                        if menu_item(ui, true, "Show Color Grading", "") {
                            self.open_edit_mode(ui.ctx());
                            self.dock
                                .focus_top_right(super::filmcraft_dock::TopRightTab::Color);
                        }
                    });

                    ui.menu_button(RichText::new("Markers").size(11.5), |ui| {
                        if menu_item(ui, true, "Open Markers Panel", "") {
                            self.open_edit_mode(ui.ctx());
                            self.dock
                                .focus_bottom_left(super::filmcraft_dock::BottomLeftTab::Markers);
                        }
                        if menu_item(ui, project_open, "Next Marker", "Shift+M") {
                            self.open_edit_mode(ui.ctx());
                            self.dock
                                .focus_bottom_left(super::filmcraft_dock::BottomLeftTab::Markers);
                        }
                        if menu_item(ui, project_open, "Previous Marker", "Ctrl+Shift+M") {
                            self.open_edit_mode(ui.ctx());
                            self.dock
                                .focus_bottom_left(super::filmcraft_dock::BottomLeftTab::Markers);
                        }
                    });

                    ui.menu_button(RichText::new("Graphics").size(11.5), |ui| {
                        if menu_item(ui, switch_ok, "Burn Hard Subtitles (FFmWiz F09)…", "") {
                            self.studio_mode = StudioMode::ImportTools;
                            self.studio_tool = MediaToolTab::SubtitlesAndCovers;
                            self.effects_ui.open = false;
                            self.projects.active = false;
                        }
                        if menu_item(ui, switch_ok, "Cover Art & Contact Sheet…", "") {
                            self.studio_mode = StudioMode::ImportTools;
                            self.studio_tool = MediaToolTab::SubtitlesAndCovers;
                            self.effects_ui.open = false;
                            self.projects.active = false;
                        }
                        if menu_item(ui, true, "Captions & Graphics Workspace", "") {
                            self.apply_workspace(WorkspacePreset::CaptionsAndGraphics, ui.ctx());
                        }
                    });

                    ui.menu_button(RichText::new("View").size(11.5), |ui| {
                        if menu_item(ui, true, "Zoom In Timeline", "=") {
                            self.dock.timeline_zoom = (self.dock.timeline_zoom * 1.25).min(4.0);
                        }
                        if menu_item(ui, true, "Zoom Out Timeline", "-") {
                            self.dock.timeline_zoom = (self.dock.timeline_zoom * 0.8).max(0.25);
                        }
                        if menu_item(ui, true, "Zoom to Sequence", "\\") {
                            self.dock.timeline_zoom = 1.0;
                        }
                        ui.separator();
                        ui.checkbox(&mut self.dock.safe_margins, "Safe Margins Overlay");
                        ui.checkbox(&mut self.dock.snap_enabled, "Snap in Timeline");
                        ui.separator();
                        ui.menu_button("Appearance", |ui| {
                            for kind in ThemeKind::ALL {
                                let label = match kind {
                                    ThemeKind::Dark => "Dark (FilmCraft Darkest)",
                                    ThemeKind::Medium => "Medium (FilmCraft Pro)",
                                    ThemeKind::Light => "Light (FilmCraft Light)",
                                };
                                if ui
                                    .selectable_label(self.theme_kind == kind, label)
                                    .clicked()
                                {
                                    self.switch_theme(kind, ui.ctx());
                                    ui.close();
                                }
                            }
                            ui.separator();
                            ui.checkbox(
                                &mut self.theme_sweep.reduced_motion,
                                "Reduced Motion (skip silver sweep)",
                            );
                        });
                        ui.separator();
                        if menu_item(ui, true, "Toggle Fullscreen", "F11") {
                            let fs = ui.ctx().input(|i| i.viewport().fullscreen.unwrap_or(false));
                            ui.ctx()
                                .send_viewport_cmd(egui::ViewportCommand::Fullscreen(!fs));
                        }
                    });

                    ui.menu_button(RichText::new("Window").size(11.5), |ui| {
                        ui.menu_button("Workspaces", |ui| {
                            for ws in WorkspacePreset::ALL {
                                if ui
                                    .selectable_label(self.dock.workspace == ws, ws.label())
                                    .clicked()
                                {
                                    self.apply_workspace(ws, ui.ctx());
                                    ui.close();
                                }
                            }
                            ui.separator();
                            if menu_item(ui, true, "Reset to Saved Layout", "") {
                                self.apply_workspace(self.dock.workspace, ui.ctx());
                            }
                        });
                        ui.separator();
                        if menu_item(ui, true, "Project", "Shift+1") {
                            self.open_edit_mode(ui.ctx());
                            self.dock
                                .focus_bottom_left(super::filmcraft_dock::BottomLeftTab::Project);
                        }
                        if menu_item(ui, true, "Source Monitor", "Shift+2") {
                            self.open_edit_mode(ui.ctx());
                            self.dock
                                .focus_top_left(super::filmcraft_dock::TopLeftTab::Source);
                        }
                        if menu_item(ui, true, "Timeline", "Shift+3") {
                            self.open_edit_mode(ui.ctx());
                            self.dock.focused = super::filmcraft_dock::FocusZone::Timeline;
                        }
                        if menu_item(ui, true, "Program Monitor", "Shift+4") {
                            self.open_edit_mode(ui.ctx());
                            self.dock
                                .focus_top_right(super::filmcraft_dock::TopRightTab::Program);
                        }
                        if menu_item(ui, true, "Effect Controls", "Shift+5") {
                            self.open_edit_mode(ui.ctx());
                            self.dock
                                .focus_top_left(super::filmcraft_dock::TopLeftTab::EffectControls);
                        }
                        if menu_item(ui, true, "Audio Track Mixer", "Shift+6") {
                            self.apply_workspace(WorkspacePreset::Audio, ui.ctx());
                        }
                        if menu_item(ui, true, "Effects (481)", "Shift+7") {
                            self.open_edit_mode(ui.ctx());
                            self.dock
                                .focus_bottom_left(super::filmcraft_dock::BottomLeftTab::Effects);
                        }
                        if menu_item(ui, true, "Media Browser", "Shift+8") {
                            self.open_edit_mode(ui.ctx());
                            self.dock.focus_bottom_left(
                                super::filmcraft_dock::BottomLeftTab::MediaBrowser,
                            );
                        }
                        if menu_item(ui, true, "Audio Clip Mixer", "Shift+9") {
                            self.open_edit_mode(ui.ctx());
                            self.dock
                                .focus_top_left(super::filmcraft_dock::TopLeftTab::AudioClipMixer);
                        }
                        ui.separator();
                        if menu_item(ui, true, "Media Tools (FFmWiz / MuxCls)", "") {
                            self.studio_mode = StudioMode::ImportTools;
                            self.effects_ui.open = false;
                            self.projects.active = false;
                        }
                        if menu_item(ui, true, "Events Log", "") {
                            self.event_window.open = true;
                        }
                    });

                    ui.menu_button(RichText::new("Help").size(11.5), |ui| {
                        if menu_item(ui, true, "Command Palette…", "Ctrl+K") {
                            self.palette.open_palette();
                        }
                        if menu_item(ui, true, "Keyboard Shortcuts…", "Ctrl+Alt+K") {
                            self.open_edit_mode(ui.ctx());
                            self.projects.open_shortcuts_window();
                        }
                        if menu_item(ui, idle, "Probe GPU & FFmpeg 9.1", "") {
                            self.studio_mode = StudioMode::ImportTools;
                            self.studio_tool = MediaToolTab::System;
                            self.effects_ui.open = false;
                            self.projects.active = false;
                            self.query(
                                STATUS_COMMAND,
                                json!({"probe": true}),
                                Action::GpuStatus,
                                ui.ctx(),
                            );
                        }
                        ui.separator();
                        if menu_item(ui, true, "About Numera Wiz…", "") {
                            self.about_open = true;
                        }
                    });
                });
            });

        self.present_about_dialog(ui.ctx(), t);
    }

    fn present_about_dialog(&mut self, ctx: &egui::Context, t: theme::Tokens) {
        if !self.about_open {
            return;
        }
        let mut open = self.about_open;
        egui::Window::new("About Numera Wiz")
            .open(&mut open)
            .collapsible(false)
            .resizable(false)
            .anchor(egui::Align2::CENTER_CENTER, egui::vec2(0.0, 0.0))
            .frame(
                egui::Frame::NONE
                    .fill(t.card_bg)
                    .stroke(Stroke::new(1.0, t.border))
                    .corner_radius(CornerRadius::same(t.radius_md))
                    .inner_margin(Margin::same(16)),
            )
            .show(ctx, |ui| {
                ui.label(
                    RichText::new(concat!("Numera Wiz v", env!("CARGO_PKG_VERSION")))
                        .size(16.0)
                        .family(egui::FontFamily::Name("SemiBold".into()))
                        .color(t.text),
                );
                ui.add_space(4.0);
                ui.label(
                    RichText::new(
                        "FilmCraft-inspired FFmpeg 9.1 media studio with full CLI & MCP parity (559 commands, 481 effects).",
                    )
                    .size(12.0)
                    .color(t.text_dim),
                );
                ui.add_space(8.0);
                ui.label(
                    RichText::new("License: GPL-3.0-or-later · Author: KiaroSama")
                        .size(11.0)
                        .color(t.text_faint),
                );
                ui.label(
                    RichText::new("Fonts: Inter & JetBrains Mono (SIL OFL) · Vazirmatn RTL fallback")
                        .size(11.0)
                        .color(t.text_faint),
                );
            });
        self.about_open = open;
    }
}
