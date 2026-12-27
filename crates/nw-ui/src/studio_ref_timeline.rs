//! Bottom-row panels for the reference Editing workspace: vertical grouped Tools rail (17 tools),
//! Main Edit Timeline (with hatch strips, `[1]` channel tags, waveforms, cross-dissolve box, and
//! playhead), and Aud peak meter.

use super::{
    WizApp,
    demo_project::{ClipTrack, DEMO_FPS, DEMO_MARKERS, DEMO_SEQ_DURATION_S, format_timecode_24},
    demo_video,
    icons_tools::{self, ToolId},
    studio_ref_edit::{PANEL_HEADER_H, panel_bg, panel_tab_bar},
    theme::Tokens,
};
use eframe::egui::{
    self, Color32, CornerRadius, CursorIcon, FontFamily, FontId, Rect, Role, Sense, Stroke,
    StrokeKind, Vec2, WidgetInfo, pos2,
};

impl WizApp {
    pub(super) fn render_ref_tools_rail(&mut self, ui: &mut egui::Ui, t: Tokens, dark: bool) {
        let full = ui.available_rect_before_wrap();
        ui.painter()
            .rect_filled(full, CornerRadius::ZERO, panel_bg(dark));
        let alt_held = ui.ctx().input(|i| i.modifiers.alt);
        let ham_r = Rect::from_min_size(full.min, Vec2::new(full.width(), PANEL_HEADER_H));
        icons_tools::paint_hamburger(ui.painter(), ham_r, t.text_faint);

        let active_tool = self.dock.active_tool;
        let mut next_tool = active_tool;
        let mut y = full.min.y + PANEL_HEADER_H + 4.0;
        for (gi, group) in ToolId::GROUPS.iter().enumerate() {
            let shown = group
                .iter()
                .copied()
                .find(|id| *id == active_tool)
                .unwrap_or(group[0]);
            let is_act = shown == active_tool;
            let slot_r = Rect::from_center_size(pos2(full.center().x, y + 13.0), Vec2::splat(26.0));
            let resp = ui
                .interact(
                    slot_r,
                    ui.scope_id().with(("nw-tool-slot", gi)),
                    Sense::click(),
                )
                .on_hover_cursor(CursorIcon::PointingHand);
            if is_act {
                ui.painter().rect_filled(
                    slot_r,
                    CornerRadius::same(3),
                    Color32::from_rgb(38, 91, 193),
                );
            } else if resp.hovered() {
                ui.painter()
                    .rect_filled(slot_r, CornerRadius::same(3), t.row_selected);
            }
            let icon_col = if is_act { Color32::WHITE } else { t.text_dim };
            icons_tools::paint_tool_glyph(
                ui.painter(),
                slot_r.shrink(3.0),
                shown,
                icon_col,
                alt_held && shown == ToolId::Zoom,
            );
            if group.len() > 1 {
                icons_tools::paint_flyout_triangle(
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
            y += 30.0;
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

    pub(super) fn render_ref_timeline_panel(
        &mut self,
        ui: &mut egui::Ui,
        ctx: &egui::Context,
        t: Tokens,
        dark: bool,
    ) {
        let full = ui.available_rect_before_wrap();
        ui.painter()
            .rect_filled(full, CornerRadius::ZERO, panel_bg(dark));

        let strip_r = Rect::from_min_size(full.min, Vec2::new(full.width(), PANEL_HEADER_H));
        ui.painter().rect_filled(
            strip_r,
            CornerRadius::ZERO,
            if dark {
                Color32::from_rgb(38, 38, 41)
            } else {
                t.header_bg
            },
        );
        ui.painter().text(
            pos2(strip_r.min.x + 12.0, strip_r.center().y),
            egui::Align2::LEFT_CENTER,
            format!("×  {}", self.demo.active_sequence),
            FontId::new(12.0, FontFamily::Name("Medium".into())),
            t.text,
        );
        icons_tools::paint_hamburger(
            ui.painter(),
            Rect::from_min_size(
                pos2(strip_r.min.x + 106.0, strip_r.min.y),
                Vec2::new(20.0, PANEL_HEADER_H),
            ),
            t.text_faint,
        );
        ui.painter().text(
            pos2(strip_r.min.x + 128.0, strip_r.center().y),
            egui::Align2::LEFT_CENTER,
            "Timeline",
            FontId::new(12.0, FontFamily::Proportional),
            t.text_dim,
        );

        let header_w = 136.0;
        let ruler_h = 46.0;
        let body_y = strip_r.max.y;
        let track_h = 44.0;

        let tl_bar = Rect::from_min_size(pos2(full.min.x, body_y), Vec2::new(header_w, ruler_h));
        ui.painter().text(
            pos2(tl_bar.min.x + 10.0, tl_bar.min.y + 12.0),
            egui::Align2::LEFT_CENTER,
            format_timecode_24(self.dock.playhead_frame),
            FontId::new(13.5, FontFamily::Monospace),
            Color32::from_rgb(63, 148, 240),
        );
        ui.scope_builder(
            egui::UiBuilder::new().max_rect(Rect::from_min_size(
                pos2(tl_bar.min.x + 8.0, tl_bar.min.y + 24.0),
                Vec2::new(header_w - 12.0, 20.0),
            )),
            |ui| {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 6.0;
                    for (idx, active, tip) in [
                        (0u8, self.dock.snap_enabled, "Snap (S)"),
                        (1u8, self.dock.linked_av, "Linked Selection"),
                        (2u8, false, "Add Marker (M)"),
                    ] {
                        let (r, resp) = ui.allocate_exact_size(Vec2::splat(18.0), Sense::click());
                        let resp = resp
                            .on_hover_cursor(CursorIcon::PointingHand)
                            .on_hover_text(tip);
                        if active {
                            ui.painter().rect_filled(
                                r,
                                CornerRadius::same(2),
                                Color32::from_rgb(38, 91, 193),
                            );
                        }
                        let col = if active { Color32::WHITE } else { t.text_dim };
                        match idx {
                            0 => icons_tools::paint_magnet_icon(ui.painter(), r, col),
                            1 => icons_tools::paint_link_icon(ui.painter(), r, col),
                            _ => icons_tools::paint_marker_icon(ui.painter(), r, col),
                        }
                        if resp.clicked() {
                            match idx {
                                0 => self.dock.snap_enabled = !self.dock.snap_enabled,
                                1 => self.dock.linked_av = !self.dock.linked_av,
                                _ => self
                                    .dock
                                    .markers
                                    .push((self.dock.playhead_frame, "Marker".into())),
                            }
                        }
                    }
                });
            },
        );

        let ruler_r = Rect::from_min_max(
            pos2(full.min.x + header_w, body_y),
            pos2(full.max.x, body_y + ruler_h),
        );
        let pps = 22.0 * self.dock.timeline_zoom.clamp(0.4, 6.0);
        let max_s = (ruler_r.width() / pps).max(30.0);
        let mut s = 0;
        while s as f32 <= max_s {
            let x = ruler_r.min.x + s as f32 * pps;
            ui.painter().line_segment(
                [pos2(x, ruler_r.max.y - 8.0), pos2(x, ruler_r.max.y)],
                Stroke::new(1.0, t.text_faint),
            );
            if s % 5 == 0 {
                let mm = s / 60;
                let ss = s % 60;
                ui.painter().text(
                    pos2(x + 2.0, ruler_r.max.y - 18.0),
                    egui::Align2::LEFT_CENTER,
                    format!("00:{mm:02}:{ss:02}:00"),
                    FontId::new(10.0, FontFamily::Monospace),
                    t.text_dim,
                );
            }
            s += 1;
        }
        for m in DEMO_MARKERS {
            let mx = ruler_r.min.x + m.time_s * pps;
            if mx < ruler_r.max.x {
                let mr = Rect::from_center_size(pos2(mx, ruler_r.min.y + 8.0), Vec2::new(7.0, 9.0));
                ui.painter().rect_filled(mr, CornerRadius::same(1), m.color);
                let _ = ui
                    .interact(
                        mr.expand(2.0),
                        ui.scope_id().with(("tl-mk", m.label)),
                        Sense::hover(),
                    )
                    .on_hover_text(m.label);
            }
        }
        let ruler_resp = ui
            .interact(
                ruler_r,
                ui.scope_id().with("nw-ref-ruler-scrub"),
                Sense::click_and_drag(),
            )
            .on_hover_cursor(CursorIcon::ResizeHorizontal);
        if (ruler_resp.clicked() || ruler_resp.dragged())
            && let Some(pos) = ruler_resp.interact_pointer_pos()
        {
            let secs = ((pos.x - ruler_r.min.x) / pps).clamp(0.0, DEMO_SEQ_DURATION_S);
            self.dock.playhead_frame = (secs * DEMO_FPS as f32).round() as i64;
        }
        // Alt+Wheel zooms timeline around the pointer using the shared anchor helper.
        let scroll_id = ui.scope_id().with("nw-ref-tl-scroll-x");
        let mut scroll_x = ui
            .ctx()
            .data(|d| d.get_temp::<f32>(scroll_id))
            .unwrap_or(0.0);
        let alt_wheel = ui.ctx().input(|i| {
            if i.modifiers.alt
                && let Some(pos) = i.pointer.hover_pos()
                && full.contains(pos)
                && i.smooth_scroll_delta.y.abs() > 0.5
            {
                Some((pos.x - ruler_r.min.x, i.smooth_scroll_delta.y))
            } else {
                None
            }
        });
        if let Some((cursor_dx, delta_y)) = alt_wheel {
            let factor = if delta_y > 0.0 { 1.15 } else { 1.0 / 1.15 };
            super::timeline_canvas::zoom_around_cursor(
                &mut self.dock.timeline_zoom,
                &mut scroll_x,
                cursor_dx,
                factor,
            );
            ui.ctx().data_mut(|d| d.insert_temp(scroll_id, scroll_x));
        }

        let tracks = [
            ("V3", "Video 3", true, false),
            ("V2", "Video 2", true, false),
            ("V1", "Video 1", true, true),
            ("A1", "Audio 1", false, true),
            ("A2", "Audio 2", false, false),
            ("A3", "Audio 3", false, false),
        ];
        let mut ty = body_y + ruler_h;
        for (idx, (code, name, is_vid, patched)) in tracks.iter().enumerate() {
            if idx == 3 {
                ui.painter().line_segment(
                    [pos2(full.min.x, ty), pos2(full.max.x, ty)],
                    Stroke::new(2.0, Color32::from_rgb(14, 14, 16)),
                );
                ty += 2.0;
            }
            let hr = Rect::from_min_size(pos2(full.min.x, ty), Vec2::new(header_w, track_h));
            ui.painter()
                .rect_filled(hr, CornerRadius::ZERO, panel_bg(dark));
            ui.painter().line_segment(
                [pos2(full.min.x, hr.max.y), pos2(full.max.x, hr.max.y)],
                Stroke::new(1.0, Color32::from_rgb(42, 42, 46)),
            );
            if *patched {
                let sp = Rect::from_min_size(
                    pos2(hr.min.x + 5.0, hr.min.y + 8.0),
                    Vec2::new(21.0, 26.0),
                );
                ui.painter()
                    .rect_filled(sp, CornerRadius::same(2), Color32::from_rgb(38, 91, 193));
                ui.painter().text(
                    sp.center(),
                    egui::Align2::CENTER_CENTER,
                    *code,
                    FontId::new(9.5, FontFamily::Name("Medium".into())),
                    Color32::WHITE,
                );
            }
            icons_tools::paint_lock_icon(
                ui.painter(),
                Rect::from_center_size(pos2(hr.min.x + 33.0, hr.center().y), Vec2::splat(13.0)),
                t.text_faint,
            );
            let tp =
                Rect::from_min_size(pos2(hr.min.x + 42.0, hr.min.y + 8.0), Vec2::new(21.0, 26.0));
            ui.painter()
                .rect_filled(tp, CornerRadius::same(2), Color32::from_rgb(38, 91, 193));
            ui.painter().text(
                tp.center(),
                egui::Align2::CENTER_CENTER,
                *code,
                FontId::new(9.5, FontFamily::Name("Medium".into())),
                Color32::WHITE,
            );
            if *is_vid {
                icons_tools::paint_eye_icon(
                    ui.painter(),
                    Rect::from_center_size(
                        pos2(hr.min.x + 76.0, hr.min.y + 13.0),
                        Vec2::splat(14.0),
                    ),
                    t.text_dim,
                );
            } else {
                ui.painter().text(
                    pos2(hr.min.x + 70.0, hr.min.y + 13.0),
                    egui::Align2::LEFT_CENTER,
                    "M   S",
                    FontId::new(9.5, FontFamily::Name("Medium".into())),
                    t.text_dim,
                );
                icons_tools::paint_mic_icon(
                    ui.painter(),
                    Rect::from_center_size(
                        pos2(hr.min.x + 112.0, hr.min.y + 13.0),
                        Vec2::splat(13.0),
                    ),
                    t.text_dim,
                );
            }
            ui.painter().text(
                pos2(hr.min.x + 70.0, hr.min.y + 30.0),
                egui::Align2::LEFT_CENTER,
                *name,
                FontId::new(10.5, FontFamily::Proportional),
                t.text_dim,
            );

            let lane_filter = match *code {
                "V2" => Some(ClipTrack::V2),
                "V1" => Some(ClipTrack::V1),
                "A1" => Some(ClipTrack::A1),
                "A2" => Some(ClipTrack::A2),
                _ => None,
            };
            if let Some(target_lane) = lane_filter {
                let clips: Vec<_> = self
                    .demo
                    .clips
                    .iter()
                    .filter(|c| c.track == target_lane)
                    .copied()
                    .collect();
                for clip in clips {
                    let cx = ruler_r.min.x + clip.start_s * pps;
                    let cw = (clip.duration_s * pps).max(16.0);
                    let cr =
                        Rect::from_min_size(pos2(cx, ty + 2.0), Vec2::new(cw - 1.0, track_h - 4.0));
                    let selected = self.demo.selected_clip_id == Some(clip.id);
                    ui.painter()
                        .rect_filled(cr, CornerRadius::same(2), clip.color);
                    if matches!(target_lane, ClipTrack::V1 | ClipTrack::V2)
                        && let Some(scene) = clip.scene
                    {
                        // Subtle 10px diagonal hatch strip next to media thumbnail
                        let hatch_r = Rect::from_min_size(
                            pos2(cr.min.x, cr.min.y + 13.0),
                            Vec2::new(9.0, cr.height() - 14.0),
                        );
                        let mut hy = hatch_r.min.y + 2.0;
                        while hy < hatch_r.max.y {
                            ui.painter().line_segment(
                                [
                                    pos2(hatch_r.min.x + 1.0, hy),
                                    pos2(hatch_r.max.x - 1.0, (hy - 5.0).max(hatch_r.min.y)),
                                ],
                                Stroke::new(
                                    1.0,
                                    Color32::from_rgba_unmultiplied(255, 255, 255, 70),
                                ),
                            );
                            hy += 4.0;
                        }
                        let tex = self.demo.ensure_scene_thumb(ctx, scene).id();
                        let thumb_r = Rect::from_min_size(
                            pos2(cr.min.x + 10.0, cr.min.y + 13.0),
                            Vec2::new((cr.width() - 12.0).min(46.0), cr.height() - 15.0),
                        );
                        if thumb_r.width() > 6.0 && thumb_r.height() > 6.0 {
                            ui.painter().image(
                                tex,
                                thumb_r,
                                Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)),
                                Color32::WHITE,
                            );
                        }
                    }
                    if matches!(target_lane, ClipTrack::A1 | ClipTrack::A2) {
                        let base_y = cr.max.y - 4.0;
                        let mut wx = cr.min.x + 12.0;
                        while wx < cr.max.x - 2.0 {
                            let h = 4.0 + (wx * 0.13).sin().abs() * 9.0;
                            ui.painter().line_segment(
                                [
                                    pos2(wx, base_y),
                                    pos2(wx, (base_y - h).max(cr.min.y + 14.0)),
                                ],
                                Stroke::new(
                                    1.0,
                                    Color32::from_rgba_unmultiplied(170, 220, 160, 110),
                                ),
                            );
                            wx += 2.0;
                        }
                        if target_lane == ClipTrack::A1 {
                            ui.painter().rect_filled(
                                Rect::from_min_size(
                                    pos2(cr.min.x + 2.0, cr.max.y - 12.0),
                                    Vec2::new(8.0, 10.0),
                                ),
                                CornerRadius::same(1),
                                Color32::from_rgba_unmultiplied(0, 0, 0, 110),
                            );
                            ui.painter().text(
                                pos2(cr.min.x + 6.0, cr.max.y - 7.0),
                                egui::Align2::CENTER_CENTER,
                                "1",
                                FontId::new(8.0, FontFamily::Monospace),
                                Color32::WHITE,
                            );
                        }
                    }
                    ui.painter().text(
                        pos2(cr.min.x + 4.0, cr.min.y + 7.0),
                        egui::Align2::LEFT_CENTER,
                        clip.name,
                        FontId::new(10.0, FontFamily::Proportional),
                        Color32::WHITE,
                    );
                    if clip.has_fx && cr.width() > 40.0 {
                        ui.painter().text(
                            pos2(cr.max.x - 4.0, cr.min.y + 7.0),
                            egui::Align2::RIGHT_CENTER,
                            "fx",
                            FontId::new(9.0, FontFamily::Name("Medium".into())),
                            Color32::from_rgb(245, 200, 75),
                        );
                    }
                    if clip.has_cross_dissolve {
                        let xr = Rect::from_center_size(
                            pos2(cr.min.x, cr.center().y),
                            Vec2::new(14.0, cr.height() - 4.0),
                        );
                        ui.painter().rect_filled(
                            xr,
                            CornerRadius::ZERO,
                            Color32::from_rgba_unmultiplied(20, 20, 22, 200),
                        );
                        ui.painter().rect_stroke(
                            xr,
                            CornerRadius::ZERO,
                            Stroke::new(1.0, Color32::WHITE),
                            StrokeKind::Inside,
                        );
                        ui.painter().line_segment(
                            [xr.left_top(), xr.right_bottom()],
                            Stroke::new(1.0, Color32::WHITE),
                        );
                        ui.painter().line_segment(
                            [xr.right_top(), xr.left_bottom()],
                            Stroke::new(1.0, Color32::WHITE),
                        );
                    }
                    if selected {
                        ui.painter().rect_stroke(
                            cr,
                            CornerRadius::same(2),
                            Stroke::new(1.8, Color32::WHITE),
                            StrokeKind::Inside,
                        );
                    }
                    let c_resp = ui
                        .interact(
                            cr,
                            ui.scope_id().with(("nw-demo-clip", clip.id)),
                            Sense::click(),
                        )
                        .on_hover_cursor(match self.dock.active_tool {
                            ToolId::Razor => CursorIcon::Crosshair,
                            ToolId::Zoom => CursorIcon::ZoomIn,
                            ToolId::Hand => CursorIcon::Grab,
                            _ => CursorIcon::PointingHand,
                        });
                    if c_resp.clicked() {
                        match self.dock.active_tool {
                            ToolId::Razor => {
                                if let Some(pos) = c_resp.interact_pointer_pos() {
                                    let secs = ((pos.x - ruler_r.min.x) / pps)
                                        .clamp(0.0, DEMO_SEQ_DURATION_S);
                                    let frame = (secs * DEMO_FPS as f32).round() as i64;
                                    self.dock.playhead_frame = frame;
                                    if self.demo.split_at_playhead(frame) {
                                        self.project_dirty = true;
                                        self.status = "Split clip with Razor tool.".into();
                                    }
                                }
                            }
                            ToolId::Zoom => {
                                let alt = ui.ctx().input(|i| i.modifiers.alt);
                                let dx = c_resp
                                    .interact_pointer_pos()
                                    .map_or(0.0, |p| p.x - ruler_r.min.x);
                                let mut sx = ui
                                    .ctx()
                                    .data(|d| d.get_temp::<f32>(scroll_id))
                                    .unwrap_or(0.0);
                                let factor = if alt { 1.0 / 1.25 } else { 1.25 };
                                super::timeline_canvas::zoom_around_cursor(
                                    &mut self.dock.timeline_zoom,
                                    &mut sx,
                                    dx,
                                    factor,
                                );
                                ui.ctx().data_mut(|d| d.insert_temp(scroll_id, sx));
                            }
                            _ => self.demo.selected_clip_id = Some(clip.id),
                        }
                    }
                }
            }
            ty += track_h;
        }

        let ph_x = ruler_r.min.x + (self.dock.playhead_frame as f32 / DEMO_FPS as f32) * pps;
        if ph_x >= ruler_r.min.x && ph_x <= ruler_r.max.x {
            let cap = vec![
                pos2(ph_x - 5.0, ruler_r.max.y - 11.0),
                pos2(ph_x + 5.0, ruler_r.max.y - 11.0),
                pos2(ph_x + 5.0, ruler_r.max.y - 5.0),
                pos2(ph_x, ruler_r.max.y),
                pos2(ph_x - 5.0, ruler_r.max.y - 5.0),
            ];
            ui.painter().add(egui::Shape::convex_polygon(
                cap,
                Color32::from_rgb(63, 148, 240),
                Stroke::NONE,
            ));
            ui.painter().line_segment(
                [pos2(ph_x, ruler_r.max.y), pos2(ph_x, ty)],
                Stroke::new(1.4, Color32::from_rgb(63, 148, 240)),
            );
        }

        let mix_r = Rect::from_min_size(
            pos2(full.min.x, full.max.y - 22.0),
            Vec2::new(header_w, 22.0),
        );
        ui.painter().text(
            pos2(mix_r.min.x + 10.0, mix_r.center().y),
            egui::Align2::LEFT_CENTER,
            "Mix",
            FontId::new(10.5, FontFamily::Proportional),
            t.text_dim,
        );
        ui.painter().text(
            pos2(mix_r.max.x - 10.0, mix_r.center().y),
            egui::Align2::RIGHT_CENTER,
            "0.0",
            FontId::new(10.5, FontFamily::Monospace),
            Color32::from_rgb(63, 148, 240),
        );
        let bar_r = Rect::from_min_max(
            pos2(ruler_r.min.x + 10.0, full.max.y - 13.0),
            pos2(ruler_r.max.x - 14.0, full.max.y - 9.0),
        );
        ui.painter()
            .rect_filled(bar_r, CornerRadius::same(2), Color32::from_rgb(56, 56, 62));
        ui.painter().circle_stroke(
            pos2(bar_r.min.x, bar_r.center().y),
            4.5,
            Stroke::new(1.3, t.text_dim),
        );
        ui.painter().circle_stroke(
            pos2(bar_r.min.x + 120.0, bar_r.center().y),
            4.5,
            Stroke::new(1.3, t.text_dim),
        );
    }

    pub(super) fn render_ref_audio_meter(&self, ui: &mut egui::Ui, t: Tokens, dark: bool) {
        let full = ui.available_rect_before_wrap();
        ui.painter()
            .rect_filled(full, CornerRadius::ZERO, panel_bg(dark));
        let mut dummy = 0u8;
        panel_tab_bar(ui, t, &[(0u8, "Aud")], &mut dummy, "nw-aud-tab");

        let body = Rect::from_min_max(
            pos2(full.min.x, full.min.y + PANEL_HEADER_H + 4.0),
            pos2(full.max.x, full.max.y - 54.0),
        );
        let t_sec = self.dock.playhead_frame as f32 / DEMO_FPS as f32;
        let (l_val, r_val) = if self.dock.playing && !self.dock.a1_muted {
            demo_video::demo_audio_peak(t_sec)
        } else {
            (0.0, 0.0)
        };
        let l_bar = Rect::from_min_max(
            pos2(body.min.x + 6.0, body.min.y),
            pos2(body.min.x + 18.0, body.max.y),
        );
        let r_bar = Rect::from_min_max(
            pos2(body.min.x + 22.0, body.min.y),
            pos2(body.min.x + 34.0, body.max.y),
        );
        for (bar, val) in [(l_bar, l_val), (r_bar, r_val)] {
            ui.painter()
                .rect_filled(bar, CornerRadius::ZERO, Color32::from_rgb(16, 16, 18));
            if val > 0.01 {
                let h = bar.height() * val;
                let fill_r = Rect::from_min_max(pos2(bar.min.x, bar.max.y - h), bar.max);
                let col = if val > 0.85 {
                    Color32::from_rgb(220, 62, 62)
                } else if val > 0.68 {
                    Color32::from_rgb(235, 195, 58)
                } else {
                    Color32::from_rgb(66, 186, 98)
                };
                ui.painter().rect_filled(fill_r, CornerRadius::ZERO, col);
            }
        }
        for (i, db) in [0, -6, -12, -18, -24, -30, -36, -42, -48, -57]
            .iter()
            .enumerate()
        {
            let ty = body.min.y + (i as f32 / 9.0) * body.height();
            ui.painter().text(
                pos2(body.max.x - 4.0, ty),
                egui::Align2::RIGHT_CENTER,
                format!("{db}"),
                FontId::new(8.5, FontFamily::Monospace),
                t.text_faint,
            );
        }
        let fy = full.max.y - 46.0;
        for (idx, lbl) in ["M  – LUFS", "S  – LUFS", "I  – LUFS", "TP  dBTP"]
            .iter()
            .enumerate()
        {
            ui.painter().text(
                pos2(full.min.x + 6.0, fy + idx as f32 * 11.0),
                egui::Align2::LEFT_CENTER,
                *lbl,
                FontId::new(8.5, FontFamily::Monospace),
                t.text_faint,
            );
        }
    }
}
