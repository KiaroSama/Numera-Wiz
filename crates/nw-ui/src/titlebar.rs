//! Unified 38px custom integrated title bar, resize borders, mode tabs, workspace switcher,
//! quick actions, and Windows-style caption buttons matching the reference NLE studio chrome.

use super::{
    WizApp,
    icons::{self, ChromeIcon},
    icons_tools,
    studio_dock::{StudioMode, WorkspacePreset},
    studio_shell::MediaToolTab,
    theme::Tokens,
};
use eframe::egui::{
    self, Color32, CornerRadius, CursorIcon, FontFamily, FontId, Margin, PointerButton,
    ResizeDirection, Role, Sense, Stroke, Vec2, ViewportCommand, WidgetInfo, pos2,
};
use nw_domain::preferences::StudioPalette;

pub(super) const TITLEBAR_HEIGHT: f32 = 38.0;

pub(super) fn inline_menu_button(
    ui: &mut egui::Ui,
    t: Tokens,
    label: &str,
    on_open: impl FnOnce(),
    add_contents: impl FnOnce(&mut egui::Ui),
) {
    let btn = egui::containers::menu::MenuButton::new(
        egui::RichText::new(label)
            .size(12.0)
            .family(FontFamily::Name("Regular".into()))
            .color(t.text),
    );
    let mut on_open_opt = Some(on_open);
    let (resp, _) = btn.ui(ui, |ui| {
        if let Some(cb) = on_open_opt.take() {
            cb();
        }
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
}

fn header_icon_btn(
    ui: &mut egui::Ui,
    size: f32,
    active: bool,
    t: Tokens,
    label: &str,
    tip: &str,
    paint: impl FnOnce(&egui::Painter, egui::Rect, Color32),
) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(Vec2::splat(size), Sense::click());
    let resp = resp.on_hover_cursor(CursorIcon::PointingHand);
    if active {
        ui.painter()
            .rect_filled(rect, CornerRadius::same(3), t.accent_soft);
    } else if resp.hovered() {
        ui.painter()
            .rect_filled(rect, CornerRadius::same(3), t.row_selected);
    }
    let col = if active || resp.hovered() {
        t.text
    } else {
        t.text_dim
    };
    paint(ui.painter(), rect, col);
    resp.widget_info(|| WidgetInfo::labeled(Role::Button, true, label));
    resp.on_hover_text(tip)
}

fn caption_button(
    ui: &mut egui::Ui,
    is_close: bool,
    is_maximize: bool,
    is_maximized_state: bool,
    bar_bg: Color32,
    t: Tokens,
) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(46.0, TITLEBAR_HEIGHT), Sense::click());
    let resp = resp.on_hover_cursor(CursorIcon::PointingHand);
    let bg = if resp.hovered() {
        if is_close {
            Color32::from_rgb(232, 17, 35)
        } else {
            Color32::from_rgba_unmultiplied(255, 255, 255, 22)
        }
    } else {
        Color32::TRANSPARENT
    };
    ui.painter().rect_filled(rect, CornerRadius::ZERO, bg);
    let fg = if resp.hovered() && is_close {
        Color32::WHITE
    } else {
        t.text_dim
    };
    let st = Stroke::new(1.1, fg);
    let c = rect.center();
    if is_close {
        ui.painter()
            .line_segment([pos2(c.x - 5.0, c.y - 5.0), pos2(c.x + 5.0, c.y + 5.0)], st);
        ui.painter()
            .line_segment([pos2(c.x - 5.0, c.y + 5.0), pos2(c.x + 5.0, c.y - 5.0)], st);
        resp.widget_info(|| WidgetInfo::labeled(Role::Button, true, "Close"));
        resp.on_hover_text("Close")
    } else if is_maximize {
        if is_maximized_state {
            let back = egui::Rect::from_min_size(pos2(c.x - 3.0, c.y - 5.5), Vec2::splat(8.0));
            ui.painter()
                .rect_stroke(back, CornerRadius::ZERO, st, egui::StrokeKind::Inside);
            let front = egui::Rect::from_min_size(pos2(c.x - 5.0, c.y - 3.5), Vec2::splat(8.0));
            ui.painter().rect_filled(
                front,
                CornerRadius::ZERO,
                if resp.hovered() { bg } else { bar_bg },
            );
            ui.painter()
                .rect_stroke(front, CornerRadius::ZERO, st, egui::StrokeKind::Inside);
            resp.widget_info(|| WidgetInfo::labeled(Role::Button, true, "Restore"));
            resp.on_hover_text("Restore")
        } else {
            let r = egui::Rect::from_center_size(c, Vec2::splat(10.0));
            ui.painter()
                .rect_stroke(r, CornerRadius::ZERO, st, egui::StrokeKind::Inside);
            resp.widget_info(|| WidgetInfo::labeled(Role::Button, true, "Maximize"));
            resp.on_hover_text("Maximize")
        }
    } else {
        ui.painter()
            .line_segment([pos2(c.x - 5.0, c.y), pos2(c.x + 5.0, c.y)], st);
        resp.widget_info(|| WidgetInfo::labeled(Role::Button, true, "Minimize"));
        resp.on_hover_text("Minimize")
    }
}

fn mode_tab(ui: &mut egui::Ui, t: Tokens, active: bool, enabled: bool, label: &str) -> bool {
    let fg = if active {
        t.text
    } else if enabled {
        t.text_dim
    } else {
        t.text_faint
    };
    let font_id = FontId::new(
        12.5,
        FontFamily::Name(if active { "Medium" } else { "Regular" }.into()),
    );
    let galley = ui.painter().layout_no_wrap(label.to_owned(), font_id, fg);
    let w = (galley.size().x + 12.0).max(40.0);
    let (rect, resp) = ui.allocate_exact_size(
        Vec2::new(w, 26.0),
        if enabled {
            Sense::click()
        } else {
            Sense::hover()
        },
    );
    let resp = if enabled {
        resp.on_hover_cursor(CursorIcon::PointingHand)
    } else {
        resp
    };
    if enabled && resp.hovered() && !active {
        ui.painter()
            .rect_filled(rect, CornerRadius::same(3), t.row_selected);
    }
    ui.painter().galley(
        pos2(
            rect.center().x - galley.size().x * 0.5,
            rect.center().y - galley.size().y * 0.5 - 1.0,
        ),
        galley,
        fg,
    );
    if active {
        let bar = egui::Rect::from_min_max(
            pos2(rect.min.x + 4.0, rect.max.y - 2.0),
            pos2(rect.max.x - 4.0, rect.max.y),
        );
        ui.painter()
            .rect_filled(bar, CornerRadius::ZERO, Color32::from_rgb(63, 148, 240));
    }
    resp.widget_info(|| WidgetInfo::labeled(Role::Button, enabled, format!("Mode: {label}")));
    enabled && resp.clicked()
}

fn handle_window_resize_borders(ctx: &egui::Context) {
    let is_max = ctx.input(|i| i.viewport().maximized.unwrap_or(false));
    if is_max {
        return;
    }
    let Some(pos) = ctx.input(|i| i.pointer.hover_pos()) else {
        return;
    };
    let rect = ctx.viewport_rect();
    let edge = 5.0;
    let left = pos.x - rect.min.x < edge;
    let right = rect.max.x - pos.x < edge;
    let top = pos.y - rect.min.y < edge;
    let bottom = rect.max.y - pos.y < edge;
    let dir = match (left, right, top, bottom) {
        (true, _, true, _) => Some((ResizeDirection::NorthWest, CursorIcon::ResizeNwSe)),
        (_, true, true, _) => Some((ResizeDirection::NorthEast, CursorIcon::ResizeNeSw)),
        (true, _, _, true) => Some((ResizeDirection::SouthWest, CursorIcon::ResizeNeSw)),
        (_, true, _, true) => Some((ResizeDirection::SouthEast, CursorIcon::ResizeNwSe)),
        (true, _, _, _) => Some((ResizeDirection::West, CursorIcon::ResizeHorizontal)),
        (_, true, _, _) => Some((ResizeDirection::East, CursorIcon::ResizeHorizontal)),
        (_, _, true, _) => Some((ResizeDirection::North, CursorIcon::ResizeVertical)),
        (_, _, _, true) => Some((ResizeDirection::South, CursorIcon::ResizeVertical)),
        _ => None,
    };
    if let Some((resize_dir, cursor)) = dir {
        ctx.set_cursor_icon(cursor);
        if ctx.input(|i| i.pointer.primary_pressed()) {
            ctx.send_viewport_cmd(ViewportCommand::BeginResize(resize_dir));
        }
    }
}

impl WizApp {
    pub(super) fn render_custom_titlebar(&mut self, ui: &mut egui::Ui) {
        let ctx = ui.ctx().clone();
        handle_window_resize_borders(&ctx);
        let t = self.current_tokens();
        let switch_ok = self.workspace_switch_allowed();
        let idle = self.request_idle();
        let project_open = self.projects.is_project_open();
        let intake_ok = self.intake_allowed(&ctx);
        let is_max = ctx.input(|i| i.viewport().maximized.unwrap_or(false));

        let bar_bg = if self.prefs.palette.is_dark() {
            Color32::from_rgb(34, 30, 37)
        } else {
            t.header_bg
        };

        egui::Panel::top("nw-custom-titlebar")
            .exact_size(TITLEBAR_HEIGHT)
            .frame(
                egui::Frame::NONE
                    .fill(bar_bg)
                    .stroke(Stroke::new(1.0, t.border_subtle))
                    .inner_margin(Margin {
                        left: 10,
                        right: 0,
                        top: 0,
                        bottom: 0,
                    }),
            )
            .show(ui, |ui| {
                let full_rect = ui.max_rect();
                let drag_resp = ui.interact(
                    full_rect.shrink2(Vec2::new(220.0, 0.0)),
                    ui.scope_id().with("nw-titlebar-drag"),
                    Sense::click_and_drag(),
                );
                if drag_resp.drag_started_by(PointerButton::Primary) {
                    ctx.send_viewport_cmd(ViewportCommand::StartDrag);
                }
                if drag_resp.double_clicked_by(PointerButton::Primary) {
                    ctx.send_viewport_cmd(ViewportCommand::Maximized(!is_max));
                }

                let title_text = if self.project_dirty {
                    format!("{} •", self.demo.title)
                } else {
                    self.demo.title.clone()
                };
                ui.painter().text(
                    pos2(full_rect.center().x + 60.0, full_rect.center().y),
                    egui::Align2::CENTER_CENTER,
                    title_text,
                    FontId::new(12.5, FontFamily::Name("Medium".into())),
                    t.text,
                );

                ui.horizontal_centered(|ui| {
                    ui.spacing_mut().item_spacing.x = 6.0;
                    let logo = self.studio_logo_handle(&ctx);
                    ui.add(
                        egui::Image::new(&logo)
                            .fit_to_exact_size(Vec2::splat(18.0))
                            .alt_text("Numera Wiz"),
                    );
                    if header_icon_btn(
                        ui,
                        24.0,
                        self.demo.home_open,
                        t,
                        "Home",
                        "Toggle project home overview",
                        |p, r, col| {
                            let c = r.center();
                            let st = Stroke::new(1.25, col);
                            p.line_segment([pos2(c.x - 6.0, c.y), pos2(c.x, c.y - 5.5)], st);
                            p.line_segment([pos2(c.x, c.y - 5.5), pos2(c.x + 6.0, c.y)], st);
                            p.line_segment(
                                [pos2(c.x - 4.5, c.y - 1.0), pos2(c.x - 4.5, c.y + 5.0)],
                                st,
                            );
                            p.line_segment(
                                [pos2(c.x + 4.5, c.y - 1.0), pos2(c.x + 4.5, c.y + 5.0)],
                                st,
                            );
                            p.line_segment(
                                [pos2(c.x - 4.5, c.y + 5.0), pos2(c.x + 4.5, c.y + 5.0)],
                                st,
                            );
                        },
                    )
                    .clicked()
                    {
                        self.demo.home_open = !self.demo.home_open;
                    }

                    let cmd_open = self.command_workspace.open;
                    let fx_open = self.effects_ui.open;
                    let on_import = !cmd_open
                        && !fx_open
                        && !self.projects.active
                        && self.studio_mode == StudioMode::ImportTools;
                    let on_edit = !cmd_open
                        && !fx_open
                        && (self.studio_mode == StudioMode::Edit || self.projects.active);
                    let on_export = !cmd_open && !fx_open && self.studio_mode == StudioMode::Export;

                    if mode_tab(ui, t, on_import, switch_ok, "Import") {
                        if cmd_open && self.can_close_commands() {
                            self.close_commands(&ctx);
                        }
                        self.demo.home_open = false;
                        self.open_import_tab(MediaToolTab::StreamCleanup);
                    }
                    if mode_tab(ui, t, on_edit, switch_ok, "Edit") {
                        if cmd_open && self.can_close_commands() {
                            self.close_commands(&ctx);
                        }
                        self.demo.home_open = false;
                        self.open_edit_mode(&ctx);
                    }
                    if mode_tab(ui, t, on_export, switch_ok, "Export") {
                        if cmd_open && self.can_close_commands() {
                            self.close_commands(&ctx);
                        }
                        self.demo.home_open = false;
                        self.open_export_mode();
                    }

                    ui.add_space(6.0);
                    self.inline_menus(ui, t, switch_ok, idle, project_open, intake_ok);

                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        ui.spacing_mut().item_spacing.x = 2.0;
                        if caption_button(ui, true, false, is_max, bar_bg, t).clicked() {
                            self.request_exit(&ctx);
                        }
                        if caption_button(ui, false, true, is_max, bar_bg, t).clicked() {
                            ctx.send_viewport_cmd(ViewportCommand::Maximized(!is_max));
                        }
                        if caption_button(ui, false, false, is_max, bar_bg, t).clicked() {
                            ctx.send_viewport_cmd(ViewportCommand::Minimized(true));
                        }
                        ui.add_space(6.0);
                        if header_icon_btn(
                            ui,
                            26.0,
                            false,
                            t,
                            "Full screen",
                            "Toggle full screen (F11)",
                            icons_tools::paint_fullscreen_icon,
                        )
                        .clicked()
                        {
                            let fs = ctx.input(|i| i.viewport().fullscreen.unwrap_or(false));
                            ctx.send_viewport_cmd(ViewportCommand::Fullscreen(!fs));
                        }
                        if header_icon_btn(
                            ui,
                            26.0,
                            self.dock.a1_muted,
                            t,
                            "Volume",
                            "Toggle master mute",
                            |p, r, col| {
                                icons_tools::paint_volume_icon(
                                    p,
                                    r,
                                    col,
                                    self.dock.a1_muted,
                                    t.danger,
                                );
                            },
                        )
                        .clicked()
                        {
                            self.dock.a1_muted = !self.dock.a1_muted;
                        }
                        if header_icon_btn(
                            ui,
                            26.0,
                            self.palette.open,
                            t,
                            "Search",
                            "Command Palette (Ctrl+K)",
                            |p, r, col| {
                                icons_tools::paint_tool_glyph(
                                    p,
                                    r.shrink(2.0),
                                    icons_tools::ToolId::Zoom,
                                    col,
                                    false,
                                )
                            },
                        )
                        .clicked()
                        {
                            let open = !self.palette.open;
                            self.close_transient_overlays();
                            if open {
                                self.palette.open_palette();
                            }
                        }
                        if header_icon_btn(
                            ui,
                            26.0,
                            false,
                            t,
                            "Progress",
                            "Open Export queue & job progress",
                            icons_tools::paint_bell_icon,
                        )
                        .clicked()
                        {
                            self.open_export_mode();
                        }
                        if header_icon_btn(
                            ui,
                            26.0,
                            self.quick_export.open,
                            t,
                            "Quick Export",
                            "Quick Export (Ctrl+Alt+M)",
                            icons_tools::paint_export_icon,
                        )
                        .clicked()
                        {
                            let next = !self.quick_export.open;
                            self.close_transient_overlays();
                            self.quick_export.open = next;
                        }
                        let theme_icon = if self.prefs.palette.is_dark() {
                            ChromeIcon::Moon
                        } else {
                            ChromeIcon::Sun
                        };
                        let theme_resp = header_icon_btn(
                            ui,
                            26.0,
                            false,
                            t,
                            "Toggle theme",
                            "Switch Dark / Light theme (right-click for all 14 palettes)",
                            |p, r, col| icons::paint_chrome_icon(p, r, theme_icon, col),
                        );
                        if theme_resp.clicked() {
                            self.toggle_theme(&ctx);
                        }
                        theme_resp.context_menu(|ui| {
                            for p in StudioPalette::ALL {
                                if ui
                                    .selectable_label(self.prefs.palette == p, p.label())
                                    .on_hover_cursor(CursorIcon::PointingHand)
                                    .clicked()
                                {
                                    self.prefs.palette = p;
                                    self.apply_preferences(&ctx);
                                    ui.close();
                                }
                            }
                            ui.separator();
                            if ui
                                .button("Preferences…")
                                .on_hover_cursor(CursorIcon::PointingHand)
                                .clicked()
                            {
                                self.close_transient_overlays();
                                self.prefs_open = true;
                                ui.close();
                            }
                        });
                        if header_icon_btn(
                            ui,
                            26.0,
                            self.prefs_open,
                            t,
                            "Preferences",
                            "Studio Preferences (Ctrl+,)",
                            |p, r, col| icons::paint_chrome_icon(p, r, ChromeIcon::Gear, col),
                        )
                        .clicked()
                        {
                            let next = !self.prefs_open;
                            self.close_transient_overlays();
                            self.prefs_open = next;
                        }
                        let ws_label = self.dock.workspace.label().to_ascii_uppercase();
                        let ws_btn = egui::Button::new(
                            egui::RichText::new(ws_label)
                                .size(11.0)
                                .family(FontFamily::Name("Medium".into()))
                                .color(t.text),
                        )
                        .fill(Color32::TRANSPARENT)
                        .stroke(Stroke::NONE)
                        .min_size(Vec2::new(62.0, 24.0));
                        let ws_resp = ui
                            .add(ws_btn)
                            .on_hover_cursor(CursorIcon::PointingHand)
                            .on_hover_text("Switch workspace preset");
                        ws_resp.widget_info(|| {
                            WidgetInfo::labeled(Role::Button, true, "Workspace Switcher")
                        });
                        egui::Popup::menu(&ws_resp).show(|ui| {
                            for preset in WorkspacePreset::ALL {
                                if ui
                                    .selectable_label(self.dock.workspace == preset, preset.label())
                                    .on_hover_cursor(CursorIcon::PointingHand)
                                    .clicked()
                                {
                                    self.dock.apply_preset(preset);
                                    self.open_edit_mode(&ctx);
                                    ui.close();
                                }
                            }
                            ui.separator();
                            if ui
                                .button("Reset to Saved Layout")
                                .on_hover_cursor(CursorIcon::PointingHand)
                                .clicked()
                            {
                                self.dock.apply_preset(self.dock.workspace);
                                ui.close();
                            }
                        });
                    });
                });
            });
    }
}
