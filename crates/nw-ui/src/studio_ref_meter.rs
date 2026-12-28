//! Vertical grouped Tools rail (40 px, 17 Phosphor SVG tools) and 116 px `Aud` peak/LUFS meter
//! for the reference Editing workspace.

use super::{
    WizApp,
    demo_project::DEMO_FPS,
    demo_video,
    icons_tools::ToolId,
    studio_ref_edit::{
        ACCENT_FILL, PANEL_HEADER_H, header_bg, paint_pane_frame, pane_border, well_bg,
    },
    svg_icons::{UiIcon, paint_flyout_triangle, paint_svg_icon, tool_svg},
    theme::Tokens,
};
use eframe::egui::{
    self, Color32, CornerRadius, CursorIcon, FontFamily, FontId, Rect, Role, Sense, Stroke, Vec2,
    WidgetInfo, pos2,
};

impl WizApp {
    pub(super) fn render_ref_tools_rail(&mut self, ui: &mut egui::Ui, t: Tokens, dark: bool) {
        let ctx = ui.ctx().clone();
        let full = ui.available_rect_before_wrap();
        paint_pane_frame(ui.painter(), full, dark);
        let strip_r = Rect::from_min_size(full.min, Vec2::new(full.width(), PANEL_HEADER_H));
        ui.painter()
            .rect_filled(strip_r.shrink(1.0), CornerRadius::ZERO, header_bg(dark));
        ui.painter().line_segment(
            [
                pos2(full.min.x + 1.0, strip_r.max.y - 0.5),
                pos2(full.max.x - 1.0, strip_r.max.y - 0.5),
            ],
            Stroke::new(1.0, pane_border(dark)),
        );
        paint_svg_icon(
            &ctx,
            ui.painter(),
            Rect::from_center_size(strip_r.center(), Vec2::splat(15.0)),
            UiIcon::List,
            t.text_faint,
        );

        let alt_held = ctx.input(|i| i.modifiers.alt);
        let active_tool = self.dock.active_tool;
        let mut next_tool = active_tool;
        let mut y = full.min.y + PANEL_HEADER_H + 5.0;
        for (gi, group) in ToolId::GROUPS.iter().enumerate() {
            let shown = group
                .iter()
                .copied()
                .find(|id| *id == active_tool)
                .unwrap_or(group[0]);
            let is_act = shown == active_tool;
            let slot_r = Rect::from_center_size(pos2(full.center().x, y + 15.0), Vec2::splat(30.0));
            let resp = ui
                .interact(
                    slot_r,
                    ui.scope_id().with(("nw-tool-slot", gi)),
                    Sense::click(),
                )
                .on_hover_cursor(CursorIcon::PointingHand);
            if is_act {
                ui.painter()
                    .rect_filled(slot_r, CornerRadius::same(4), ACCENT_FILL);
            } else if resp.hovered() {
                ui.painter().rect_filled(
                    slot_r,
                    CornerRadius::same(4),
                    if dark {
                        Color32::from_rgb(0x2c, 0x2c, 0x2c)
                    } else {
                        t.row_selected
                    },
                );
            }
            let icon_col = if is_act { Color32::WHITE } else { t.text_dim };
            paint_svg_icon(
                &ctx,
                ui.painter(),
                Rect::from_center_size(slot_r.center(), Vec2::splat(16.0)),
                tool_svg(shown, alt_held && shown == ToolId::Zoom),
                icon_col,
            );
            if group.len() > 1 {
                paint_flyout_triangle(
                    ui.painter(),
                    slot_r,
                    if is_act { Color32::WHITE } else { t.text_faint },
                );
            }
            let tip = if shown.shortcut().is_empty() {
                format!("{}\n{}", shown.label(), shown.hint())
            } else {
                format!("{} ({})\n{}", shown.label(), shown.shortcut(), shown.hint())
            };
            resp.widget_info(|| WidgetInfo::labeled(Role::Button, true, shown.label()));
            let resp = resp.on_hover_text(tip);
            if resp.clicked() {
                next_tool = shown;
                self.status = shown.hint().into();
            }
            if group.len() > 1 {
                resp.context_menu(|ui| {
                    for &tool in *group {
                        let lbl = if tool.shortcut().is_empty() {
                            tool.label().to_owned()
                        } else {
                            format!("{} ({})", tool.label(), tool.shortcut())
                        };
                        if ui
                            .selectable_label(tool == active_tool, lbl)
                            .on_hover_cursor(CursorIcon::PointingHand)
                            .clicked()
                        {
                            next_tool = tool;
                            ui.close();
                        }
                    }
                });
            }
            y += 33.0;
        }
        if next_tool != active_tool {
            self.dock.active_tool = next_tool;
            self.dock.tool = match next_tool {
                ToolId::Selection => super::studio_dock::TimelineTool::Select,
                ToolId::TrackSelectForward | ToolId::TrackSelectBackward => {
                    super::studio_dock::TimelineTool::TrackSelect
                }
                ToolId::Ripple => super::studio_dock::TimelineTool::Ripple,
                ToolId::Rolling => super::studio_dock::TimelineTool::Roll,
                ToolId::RateStretch | ToolId::Remix => {
                    super::studio_dock::TimelineTool::RateStretch
                }
                ToolId::Razor => super::studio_dock::TimelineTool::Razor,
                ToolId::Slip => super::studio_dock::TimelineTool::Slip,
                ToolId::Slide => super::studio_dock::TimelineTool::Slide,
                ToolId::Hand => super::studio_dock::TimelineTool::Hand,
                ToolId::Zoom => super::studio_dock::TimelineTool::Zoom,
                ToolId::Pen
                | ToolId::Rectangle
                | ToolId::Ellipse
                | ToolId::Type
                | ToolId::VerticalType => self.dock.tool,
            };
        }
    }

    pub(super) fn render_ref_audio_meter(&self, ui: &mut egui::Ui, t: Tokens, dark: bool) {
        let ctx = ui.ctx().clone();
        let full = ui.available_rect_before_wrap();
        paint_pane_frame(ui.painter(), full, dark);
        let strip_r = Rect::from_min_size(
            pos2(full.min.x + 1.0, full.min.y + 1.0),
            Vec2::new(full.width() - 2.0, PANEL_HEADER_H - 1.0),
        );
        ui.painter()
            .rect_filled(strip_r, CornerRadius::ZERO, header_bg(dark));
        ui.painter().line_segment(
            [
                pos2(full.min.x + 1.0, strip_r.max.y),
                pos2(full.max.x - 1.0, strip_r.max.y),
            ],
            Stroke::new(1.0, pane_border(dark)),
        );
        paint_svg_icon(
            &ctx,
            ui.painter(),
            Rect::from_center_size(
                pos2(strip_r.min.x + 13.0, strip_r.center().y),
                Vec2::splat(15.0),
            ),
            UiIcon::List,
            t.text_faint,
        );
        ui.painter().text(
            pos2(strip_r.min.x + 28.0, strip_r.center().y),
            egui::Align2::LEFT_CENTER,
            "Aud",
            FontId::new(12.0, FontFamily::Name("Medium".into())),
            t.text,
        );

        let meter_well = Rect::from_min_max(
            pos2(full.min.x + 10.0, strip_r.max.y + 8.0),
            pos2(full.max.x - 10.0, full.max.y - 90.0),
        );
        ui.painter()
            .rect_filled(meter_well, CornerRadius::same(2), well_bg(dark));
        let t_sec = self.dock.playhead_frame as f32 / DEMO_FPS as f32;
        let (l_val, r_val) = if self.dock.playing && !self.dock.a1_muted {
            demo_video::demo_audio_peak(t_sec)
        } else {
            (0.0, 0.0)
        };
        let bar_top = meter_well.min.y + 6.0;
        let bar_bot = meter_well.max.y - 6.0;
        let bar_h = (bar_bot - bar_top).max(20.0);
        let l_bar = Rect::from_min_max(
            pos2(meter_well.min.x + 8.0, bar_top),
            pos2(meter_well.min.x + 30.0, bar_bot),
        );
        let r_bar = Rect::from_min_max(
            pos2(meter_well.min.x + 36.0, bar_top),
            pos2(meter_well.min.x + 58.0, bar_bot),
        );
        let seg_count = 36;
        let seg_step = bar_h / seg_count as f32;
        for (bar, val) in [(l_bar, l_val), (r_bar, r_val)] {
            ui.painter()
                .rect_filled(bar, CornerRadius::ZERO, Color32::from_rgb(0x14, 0x14, 0x16));
            let active_segs = (val * seg_count as f32).round() as i32;
            for si in 0..active_segs {
                let frac = (si as f32 + 0.5) / seg_count as f32;
                let col = if frac > 0.88 {
                    Color32::from_rgb(0xe5, 0x39, 0x35)
                } else if frac > 0.70 {
                    Color32::from_rgb(0xea, 0xc4, 0x35)
                } else {
                    Color32::from_rgb(0x43, 0xa0, 0x47)
                };
                let y1 = bar_bot - si as f32 * seg_step;
                let y0 = y1 - (seg_step - 1.5).max(1.0);
                ui.painter().rect_filled(
                    Rect::from_min_max(pos2(bar.min.x + 1.0, y0), pos2(bar.max.x - 1.0, y1)),
                    CornerRadius::ZERO,
                    col,
                );
            }
        }
        let db_steps = [
            0, -3, -6, -9, -12, -15, -18, -21, -24, -27, -30, -33, -36, -39, -42, -45, -48, -51,
            -54, -57,
        ];
        for (i, db) in db_steps.iter().enumerate() {
            let ty = bar_top + (i as f32 / (db_steps.len() - 1) as f32) * bar_h;
            ui.painter().text(
                pos2(meter_well.max.x - 4.0, ty),
                egui::Align2::RIGHT_CENTER,
                format!("{db}"),
                FontId::new(8.5, FontFamily::Monospace),
                t.text_faint,
            );
        }

        let lbl_y = meter_well.max.y + 10.0;
        ui.painter().text(
            pos2(l_bar.center().x, lbl_y),
            egui::Align2::CENTER_CENTER,
            "L",
            FontId::new(9.5, FontFamily::Monospace),
            t.text_dim,
        );
        ui.painter().text(
            pos2(r_bar.center().x, lbl_y),
            egui::Align2::CENTER_CENTER,
            "R",
            FontId::new(9.5, FontFamily::Monospace),
            t.text_dim,
        );
        ui.painter().text(
            pos2(meter_well.max.x - 4.0, lbl_y),
            egui::Align2::RIGHT_CENTER,
            "dB",
            FontId::new(9.0, FontFamily::Monospace),
            t.text_faint,
        );

        let fy = lbl_y + 16.0;
        for (idx, (tag, val)) in [
            ("M", "– LUFS"),
            ("S", "– LUFS"),
            ("I", "– LUFS"),
            ("TP", "– dBTP"),
        ]
        .iter()
        .enumerate()
        {
            let row_y = fy + idx as f32 * 13.5;
            ui.painter().text(
                pos2(full.min.x + 10.0, row_y),
                egui::Align2::LEFT_CENTER,
                *tag,
                FontId::new(9.0, FontFamily::Monospace),
                t.text_faint,
            );
            ui.painter().text(
                pos2(full.max.x - 10.0, row_y),
                egui::Align2::RIGHT_CENTER,
                *val,
                FontId::new(9.0, FontFamily::Monospace),
                t.text_dim,
            );
        }
    }
}
