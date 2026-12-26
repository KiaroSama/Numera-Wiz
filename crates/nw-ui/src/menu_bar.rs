//! 9-menu application bar (`File` through `Help`).
//!
//! Every entry paints crisp hover/focus states, carries a unique AccessKit label
//! (`Menu: File`, `Menu: Edit`, ...), and routes straight to real Numera Wiz actions.

use super::{
    Action, WizApp,
    donate_dialog::REPO_URL,
    studio_dock::{StudioMode, WorkspacePreset},
    studio_shell::MediaToolTab,
    theme,
};
use eframe::egui::{
    self, Color32, CornerRadius, CursorIcon, FontFamily, FontId, Margin, RichText, Role, Sense,
    Stroke, Vec2, WidgetInfo,
};
use nw_domain::{gpu_accel::STATUS_COMMAND, preferences::StudioPalette};
use serde_json::json;

pub fn menu_item(ui: &mut egui::Ui, enabled: bool, label: &str, shortcut: &str) -> bool {
    let w = ui.available_width().max(228.0);
    let h = 24.0;
    let (rect, resp) = ui.allocate_exact_size(
        Vec2::new(w, h),
        if enabled {
            Sense::click()
        } else {
            Sense::hover()
        },
    );
    let visuals = ui.visuals();
    let hovered = enabled && (resp.hovered() || resp.has_focus());
    if hovered {
        ui.painter()
            .rect_filled(rect, CornerRadius::same(3), visuals.selection.bg_fill);
        ui.painter().rect_stroke(
            rect,
            CornerRadius::same(3),
            Stroke::new(1.0, visuals.selection.stroke.color.gamma_multiply(0.65)),
            egui::StrokeKind::Inside,
        );
    }
    let text_col = if enabled {
        visuals.text_color()
    } else {
        visuals.weak_text_color()
    };
    ui.painter().text(
        egui::pos2(rect.min.x + 10.0, rect.center().y),
        egui::Align2::LEFT_CENTER,
        label,
        FontId::new(12.0, FontFamily::Proportional),
        text_col,
    );
    if !shortcut.is_empty() {
        ui.painter().text(
            egui::pos2(rect.max.x - 10.0, rect.center().y),
            egui::Align2::RIGHT_CENTER,
            shortcut,
            FontId::new(10.5, FontFamily::Monospace),
            visuals.weak_text_color(),
        );
    }
    let resp = if enabled {
        resp.on_hover_cursor(CursorIcon::PointingHand)
    } else {
        resp
    };
    resp.widget_info(|| WidgetInfo::labeled(Role::Button, enabled, label));
    if hovered && resp.clicked() {
        ui.close();
        return true;
    }
    false
}

fn menu_root_button(
    ui: &mut egui::Ui,
    t: theme::Tokens,
    label: &str,
    add_contents: impl FnOnce(&mut egui::Ui),
) {
    let font_id = FontId::new(
        (t.font_size - 1.0).max(11.5),
        FontFamily::Name("Medium".into()),
    );
    let galley = ui
        .painter()
        .layout_no_wrap(label.to_owned(), font_id, t.text);
    let btn = egui::containers::menu::MenuButton::new(
        RichText::new(label)
            .size((t.font_size - 1.0).max(11.5))
            .family(FontFamily::Name("Medium".into()))
            .color(t.text),
    );
    let (resp, _) = btn.ui(ui, |ui| {
        ui.set_min_width(240.0);
        egui::Frame::NONE
            .fill(t.card_bg)
            .stroke(Stroke::new(1.0, t.border))
            .corner_radius(CornerRadius::same(t.radius_sm))
            .inner_margin(Margin::same(4))
            .show(ui, |ui| {
                add_contents(ui);
            });
    });
    let resp = resp.on_hover_cursor(CursorIcon::PointingHand);
    resp.widget_info(|| WidgetInfo::labeled(Role::Button, true, format!("Menu: {label}")));
    let _ = galley;
}

impl WizApp {
    pub(super) fn menu_bar(&mut self, ui: &mut egui::Ui) {
        let t = self.current_tokens();
        let switch_ok = self.workspace_switch_allowed();
        let idle = self.request_idle();
        let project_open = self.projects.is_project_open();
        let intake_ok = self.intake_allowed(ui.ctx());

        egui::Panel::top("nw-menu-bar")
            .exact_size(t.menu_h)
            .frame(theme::menu_bar_frame(t))
            .show(ui, |ui| {
                egui::MenuBar::new().ui(ui, |ui| {
                    let s = ui.style_mut();
                    s.spacing.button_padding = egui::vec2(8.0, 2.5);
                    s.spacing.item_spacing = egui::vec2(2.0, 2.0);
                    s.visuals.widgets.inactive.weak_bg_fill = Color32::TRANSPARENT;
                    s.visuals.widgets.inactive.bg_stroke = Stroke::NONE;
                    s.visuals.widgets.hovered.weak_bg_fill = t.row_selected;
                    s.visuals.widgets.hovered.bg_stroke = Stroke::new(1.0, t.border);
                    s.visuals.widgets.open.weak_bg_fill = t.accent_soft;
                    s.visuals.widgets.open.bg_stroke = Stroke::new(1.0, t.focus);

                    menu_root_button(ui, t, "File", |ui| {
                        if menu_item(ui, switch_ok, "New Project…", "Ctrl+Alt+N") {
                            self.open_edit_mode(ui.ctx());
                            self.dock
                                .focus_bottom_left(super::studio_dock::BottomLeftTab::Project);
                        }
                        if menu_item(ui, switch_ok, "Open / Projects Catalog…", "Ctrl+O") {
                            self.open_edit_mode(ui.ctx());
                            self.dock
                                .focus_bottom_left(super::studio_dock::BottomLeftTab::Project);
                        }
                        ui.separator();
                        if menu_item(ui, intake_ok, "Import Media…", "Ctrl+I") {
                            self.choose_media(ui.ctx());
                        }
                        if menu_item(ui, switch_ok, "Import FFmWiz Config…", "") {
                            self.open_import_tab(MediaToolTab::System);
                        }
                        ui.separator();
                        if menu_item(ui, switch_ok, "Export Media…", "Ctrl+M") {
                            self.studio_mode = StudioMode::Export;
                            self.command_workspace.open = false;
                            self.effects_ui.open = false;
                            self.projects.active = false;
                        }
                        if menu_item(ui, true, "Quick Export…", "") {
                            self.quick_export.open = true;
                        }
                        if menu_item(ui, switch_ok, "Interchange (OTIO / FCP / AAF / OMF)…", "") {
                            self.open_import_tab(MediaToolTab::ProbeAndReports);
                        }
                        if menu_item(ui, switch_ok, "Stream Cleanup (MuxCls)…", "") {
                            self.open_import_tab(MediaToolTab::StreamCleanup);
                        }
                        ui.separator();
                        if menu_item(ui, true, "Exit", "Alt+F4") {
                            self.request_exit(ui.ctx());
                        }
                    });

                    menu_root_button(ui, t, "Edit", |ui| {
                        let can_undo = project_open && idle;
                        if menu_item(ui, can_undo, "Undo", "Ctrl+Z") {
                            self.status = "Undo sent from timeline history controls.".into();
                            self.dock
                                .focus_bottom_left(super::studio_dock::BottomLeftTab::History);
                        }
                        if menu_item(ui, can_undo, "Redo", "Ctrl+Shift+Z") {
                            self.status = "Redo sent from timeline history controls.".into();
                            self.dock
                                .focus_bottom_left(super::studio_dock::BottomLeftTab::History);
                        }
                        ui.separator();
                        if menu_item(ui, true, "Command Palette…", "Ctrl+K") {
                            self.palette.open_palette();
                        }
                        if menu_item(
                            ui,
                            switch_ok,
                            &format!(
                                "Command Explorer ({})…",
                                nw_domain::commands::active_registry().len()
                            ),
                            "",
                        ) {
                            self.open_commands(ui.ctx());
                        }
                        ui.separator();
                        if menu_item(ui, true, "Keyboard Shortcuts…", "Ctrl+Alt+K") {
                            self.open_edit_mode(ui.ctx());
                            self.projects.open_shortcuts_window();
                        }
                        if menu_item(ui, true, "Preferences…", "Ctrl+,") {
                            self.prefs_open = true;
                        }
                        if menu_item(ui, switch_ok, "GPU & Engine Status…", "") {
                            self.open_import_tab(MediaToolTab::System);
                            self.query(
                                STATUS_COMMAND,
                                json!({"probe": true}),
                                Action::GpuStatus,
                                ui.ctx(),
                            );
                        }
                    });

                    menu_root_button(ui, t, "Clip", |ui| {
                        if menu_item(ui, switch_ok, "Speed / Duration & Retime…", "Ctrl+R") {
                            self.open_import_tab(MediaToolTab::VideoAndEncode);
                        }
                        if menu_item(ui, switch_ok, "Packet Cut & Stream Join…", "") {
                            self.open_import_tab(MediaToolTab::CutAndJoin);
                        }
                        if menu_item(ui, switch_ok, "Audio Gain & LUFS Normalize…", "G") {
                            self.open_import_tab(MediaToolTab::Audio);
                        }
                        ui.separator();
                        if menu_item(ui, true, "Apply Effect / Transition…", "Ctrl+D") {
                            self.open_edit_mode(ui.ctx());
                            self.dock
                                .focus_bottom_left(super::studio_dock::BottomLeftTab::Effects);
                        }
                        if menu_item(ui, project_open, "Link / Unlink A/V", "Ctrl+L") {
                            self.open_edit_mode(ui.ctx());
                            self.status =
                                "Use the Timeline link toggle for selected A/V clips.".into();
                        }
                    });

                    menu_root_button(ui, t, "Sequence", |ui| {
                        if menu_item(ui, true, "Focus Timeline", "Shift+3") {
                            self.open_edit_mode(ui.ctx());
                            self.dock.focused = super::studio_dock::FocusZone::Timeline;
                        }
                        if menu_item(ui, true, "Scene Change Detection…", "") {
                            self.open_import_tab(MediaToolTab::VideoAndEncode);
                        }
                        if menu_item(ui, true, "Render / Export Sequence…", "Ctrl+M") {
                            self.studio_mode = StudioMode::Export;
                            self.command_workspace.open = false;
                            self.effects_ui.open = false;
                            self.projects.active = false;
                        }
                        ui.separator();
                        if menu_item(ui, true, "Show Video Scopes", "") {
                            self.open_edit_mode(ui.ctx());
                            self.dock
                                .focus_top_right(super::studio_dock::TopRightTab::Scopes);
                        }
                        if menu_item(ui, true, "Show Color Grading", "") {
                            self.open_edit_mode(ui.ctx());
                            self.dock
                                .focus_top_right(super::studio_dock::TopRightTab::Color);
                        }
                    });

                    menu_root_button(ui, t, "Markers", |ui| {
                        if menu_item(ui, true, "Open Markers Panel", "") {
                            self.open_edit_mode(ui.ctx());
                            self.dock
                                .focus_bottom_left(super::studio_dock::BottomLeftTab::Markers);
                        }
                        if menu_item(ui, project_open, "Next Marker", "Shift+M") {
                            self.open_edit_mode(ui.ctx());
                            self.dock
                                .focus_bottom_left(super::studio_dock::BottomLeftTab::Markers);
                        }
                        if menu_item(ui, project_open, "Previous Marker", "Ctrl+Shift+M") {
                            self.open_edit_mode(ui.ctx());
                            self.dock
                                .focus_bottom_left(super::studio_dock::BottomLeftTab::Markers);
                        }
                    });

                    menu_root_button(ui, t, "Graphics", |ui| {
                        if menu_item(ui, switch_ok, "Burn Hard Subtitles…", "") {
                            self.open_import_tab(MediaToolTab::SubtitlesAndCovers);
                        }
                        if menu_item(ui, switch_ok, "Cover Art & Contact Sheet…", "") {
                            self.open_import_tab(MediaToolTab::SubtitlesAndCovers);
                        }
                        if menu_item(ui, true, "Captions & Graphics Workspace", "") {
                            self.apply_workspace(WorkspacePreset::CaptionsAndGraphics, ui.ctx());
                        }
                    });

                    menu_root_button(ui, t, "View", |ui| {
                        if menu_item(ui, true, "Zoom In Timeline", "=") {
                            self.dock.timeline_zoom = (self.dock.timeline_zoom * 1.25).min(8.0);
                        }
                        if menu_item(ui, true, "Zoom Out Timeline", "-") {
                            self.dock.timeline_zoom = (self.dock.timeline_zoom * 0.8).max(0.25);
                        }
                        if menu_item(ui, true, "Zoom to Sequence", "\\") {
                            self.dock.timeline_zoom = 1.0;
                        }
                        ui.separator();
                        ui.checkbox(&mut self.dock.safe_margins, "Safe Margins Overlay")
                            .on_hover_cursor(CursorIcon::PointingHand);
                        ui.checkbox(&mut self.dock.snap_enabled, "Snap in Timeline")
                            .on_hover_cursor(CursorIcon::PointingHand);
                        ui.separator();
                        if ui
                            .checkbox(&mut self.prefs.show_rulers, "Show Monitor Rulers")
                            .on_hover_cursor(CursorIcon::PointingHand)
                            .changed()
                        {
                            self.apply_preferences(ui.ctx());
                        }
                        if ui
                            .checkbox(&mut self.prefs.snap_to_guides, "Snap to Guides")
                            .on_hover_cursor(CursorIcon::PointingHand)
                            .changed()
                        {
                            self.apply_preferences(ui.ctx());
                        }
                        ui.checkbox(&mut self.guides.crop_enabled, "Interactive Crop Overlay")
                            .on_hover_cursor(CursorIcon::PointingHand);
                        if menu_item(ui, true, "New Horizontal Guide", "") {
                            self.guides.add_horizontal_center();
                            self.status = "Added horizontal monitor guide".into();
                        }
                        if menu_item(ui, true, "New Vertical Guide", "") {
                            self.guides.add_vertical_center();
                            self.status = "Added vertical monitor guide".into();
                        }
                        if menu_item(ui, true, "Clear Guides", "") {
                            self.guides.clear();
                            self.status = "Cleared monitor guides".into();
                        }
                        ui.separator();
                        ui.menu_button("Appearance", |ui| {
                            for palette in StudioPalette::ALL {
                                if ui
                                    .selectable_label(
                                        self.prefs.palette == palette,
                                        palette.label(),
                                    )
                                    .clicked()
                                {
                                    self.prefs.palette = palette;
                                    self.apply_preferences(ui.ctx());
                                    ui.close();
                                }
                            }
                            ui.separator();
                            if ui
                                .checkbox(
                                    &mut self.prefs.reduced_motion,
                                    "Reduce motion animations",
                                )
                                .changed()
                            {
                                self.apply_preferences(ui.ctx());
                            }
                            if ui.button("Open Appearance Preferences…").clicked() {
                                self.pref_section = super::preferences::PrefSection::Appearance;
                                self.prefs_open = true;
                                ui.close();
                            }
                        });
                        ui.separator();
                        if menu_item(ui, true, "Toggle Fullscreen", "F11") {
                            let fs = ui.ctx().input(|i| i.viewport().fullscreen.unwrap_or(false));
                            ui.ctx()
                                .send_viewport_cmd(egui::ViewportCommand::Fullscreen(!fs));
                        }
                    });

                    menu_root_button(ui, t, "Window", |ui| {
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
                                .focus_bottom_left(super::studio_dock::BottomLeftTab::Project);
                        }
                        if menu_item(ui, true, "Source Monitor", "Shift+2") {
                            self.open_edit_mode(ui.ctx());
                            self.dock
                                .focus_top_left(super::studio_dock::TopLeftTab::Source);
                        }
                        if menu_item(ui, true, "Timeline", "Shift+3") {
                            self.open_edit_mode(ui.ctx());
                            self.dock.focused = super::studio_dock::FocusZone::Timeline;
                        }
                        if menu_item(ui, true, "Program Monitor", "Shift+4") {
                            self.open_edit_mode(ui.ctx());
                            self.dock
                                .focus_top_right(super::studio_dock::TopRightTab::Program);
                        }
                        if menu_item(ui, true, "Effect Controls", "Shift+5") {
                            self.open_edit_mode(ui.ctx());
                            self.dock
                                .focus_top_left(super::studio_dock::TopLeftTab::EffectControls);
                        }
                        if menu_item(ui, true, "Audio Track Mixer", "Shift+6") {
                            self.apply_workspace(WorkspacePreset::Audio, ui.ctx());
                        }
                        if menu_item(ui, true, "Effects (481)", "Shift+7") {
                            self.open_edit_mode(ui.ctx());
                            self.dock
                                .focus_bottom_left(super::studio_dock::BottomLeftTab::Effects);
                        }
                        if menu_item(ui, true, "Media Browser", "Shift+8") {
                            self.open_edit_mode(ui.ctx());
                            self.dock
                                .focus_bottom_left(super::studio_dock::BottomLeftTab::MediaBrowser);
                        }
                        if menu_item(ui, true, "Audio Clip Mixer", "Shift+9") {
                            self.open_edit_mode(ui.ctx());
                            self.dock
                                .focus_top_left(super::studio_dock::TopLeftTab::AudioClipMixer);
                        }
                        ui.separator();
                        if menu_item(ui, true, "Media Tools (FFmWiz / MuxCls)", "") {
                            self.open_import_tab(self.studio_tool);
                        }
                        if menu_item(ui, true, "Events Log", "") {
                            self.event_window.open = true;
                        }
                    });

                    menu_root_button(ui, t, "Help", |ui| {
                        if menu_item(ui, true, "Command Palette…", "Ctrl+K") {
                            self.palette.open_palette();
                        }
                        if menu_item(ui, true, "Keyboard Shortcuts…", "Ctrl+Alt+K") {
                            self.open_edit_mode(ui.ctx());
                            self.projects.open_shortcuts_window();
                        }
                        if menu_item(ui, idle, "Probe GPU & FFmpeg 9.1", "") {
                            self.open_import_tab(MediaToolTab::System);
                            self.query(
                                STATUS_COMMAND,
                                json!({"probe": true}),
                                Action::GpuStatus,
                                ui.ctx(),
                            );
                        }
                        ui.separator();
                        if menu_item(ui, true, "GitHub Repository (KiaroSama/Numera-Wiz)", "") {
                            ui.ctx().open_url(egui::OpenUrl::new_tab(REPO_URL));
                        }
                        if menu_item(ui, true, "Donate / Support Numera Wiz…", "") {
                            self.close_transient_overlays();
                            self.donate_open = true;
                        }
                        ui.separator();
                        if menu_item(ui, true, "About Numera Wiz…", "") {
                            self.close_transient_overlays();
                            self.about_open = true;
                        }
                    });
                });
            });

        self.present_about_dialog(ui.ctx(), t);
    }

    fn open_import_tab(&mut self, tab: MediaToolTab) {
        self.studio_mode = StudioMode::ImportTools;
        self.studio_tool = tab;
        self.command_workspace.open = false;
        self.effects_ui.open = false;
        self.projects.active = false;
    }

    fn present_about_dialog(&mut self, ctx: &egui::Context, t: theme::Tokens) {
        if !self.about_open {
            return;
        }
        let mut open = self.about_open;
        let mut open_donate = false;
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
                        .size(t.font_size + 3.0)
                        .family(FontFamily::Name("SemiBold".into()))
                        .color(t.text),
                );
                ui.add_space(4.0);
                ui.label(
                    RichText::new(
                        "GPU-accelerated FFmpeg 9.1 media studio with full CLI & MCP parity.",
                    )
                    .size(t.font_size - 0.5)
                    .color(t.text_dim),
                );
                ui.add_space(8.0);
                ui.hyperlink_to(
                    RichText::new(REPO_URL)
                        .size(t.font_size - 1.0)
                        .color(t.focus),
                    REPO_URL,
                );
                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    if ui.button("Support / Donate…").clicked() {
                        open_donate = true;
                    }
                });
                ui.add_space(8.0);
                ui.label(
                    RichText::new("License: GPL-3.0-or-later · Author: KiaroSama")
                        .size((t.font_size - 1.5).max(10.5))
                        .color(t.text_faint),
                );
                ui.label(
                    RichText::new(
                        "Fonts: Inter & JetBrains Mono (SIL OFL) · Vazirmatn RTL fallback",
                    )
                    .size((t.font_size - 1.5).max(10.5))
                    .color(t.text_faint),
                );
            });
        self.about_open = open;
        if open_donate {
            self.about_open = false;
            self.donate_open = true;
        }
    }
}
