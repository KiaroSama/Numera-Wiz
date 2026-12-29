//! Main Edit Timeline panel for the reference Editing workspace (clipped ruler, render bar,
//! non-overlapping track headers, tiled filmstrip thumbnails, waveforms, cross-dissolve, playhead).

use super::{
    WizApp,
    demo_project::{ClipTrack, DEMO_FPS, DEMO_MARKERS, DEMO_SEQ_DURATION_S, format_timecode_24},
    icons_tools::ToolId,
    studio_ref_edit::{
        ACCENT_FILL, ACCENT_TEXT, PANEL_HEADER_H, header_bg, paint_pane_frame, pane_border,
        panel_bg,
    },
    svg_icons::{UiIcon, paint_svg_icon},
    theme::Tokens,
};
use eframe::egui::{
    self, Color32, CornerRadius, CursorIcon, FontFamily, FontId, Rect, Sense, Shape, Stroke,
    StrokeKind, Vec2, pos2,
};

fn clip_header_color(track: ClipTrack) -> Color32 {
    match track {
        ClipTrack::V1 | ClipTrack::A1 => Color32::from_rgb(0x23, 0x5c, 0x7b),
        ClipTrack::V2 => Color32::from_rgb(0x88, 0x45, 0x1b),
        ClipTrack::A2 => Color32::from_rgb(0x41, 0x67, 0x1e),
    }
}

fn paint_smooth_waveform(painter: &egui::Painter, cr: Rect, is_a2: bool, clip_id: u32) {
    let body_top = cr.min.y + 13.0;
    let body_bot = cr.max.y - 1.0;
    let body_h = (body_bot - body_top).max(6.0);
    let mid_y = body_top + body_h * 0.5;
    painter.line_segment(
        [pos2(cr.min.x + 1.0, mid_y), pos2(cr.max.x - 1.0, mid_y)],
        Stroke::new(0.8, Color32::from_rgba_unmultiplied(255, 255, 255, 22)),
    );
    let start_x = cr.min.x + 1.0;
    let end_x = cr.max.x - 1.0;
    if end_x - start_x < 4.0 {
        return;
    }
    let phase = (clip_id as f32) * 1.37;
    let fill = if is_a2 {
        Color32::from_rgba_unmultiplied(0x5a, 0x86, 0x2c, 155)
    } else {
        Color32::from_rgba_unmultiplied(0x3a, 0x76, 0x94, 145)
    };
    let mut pts = Vec::with_capacity(((end_x - start_x) / 2.0) as usize + 4);
    pts.push(pos2(start_x, body_bot));
    let mut wx = start_x;
    while wx < end_x {
        let env = (0.48
            + 0.26 * (wx * 0.035 + phase).sin()
            + 0.16 * (wx * 0.08 + phase * 0.7).sin()
            + 0.10 * (wx * 0.14 + phase * 1.9).cos())
        .clamp(0.18, 1.0);
        let h = if is_a2 {
            (4.0 + env * 5.0).min(body_h - 2.0)
        } else {
            (3.0 + env * 8.0).min(body_h - 2.0)
        };
        pts.push(pos2(wx, (body_bot - h).max(body_top)));
        wx += 2.0;
    }
    pts.push(pos2(
        end_x,
        (body_bot - if is_a2 { 5.0 } else { 4.0 }).max(body_top),
    ));
    pts.push(pos2(end_x, body_bot));
    // Draw contiguous vertical quads so concave silhouettes render accurately on every backend.
    for pair in pts[1..pts.len() - 1].windows(2) {
        let a = pair[0];
        let b = pair[1];
        painter.add(Shape::convex_polygon(
            vec![pos2(a.x, body_bot), a, b, pos2(b.x, body_bot)],
            fill,
            Stroke::NONE,
        ));
    }
}

fn paint_pentagon_marker(painter: &egui::Painter, x: f32, top_y: f32, color: Color32) {
    let pts = vec![
        pos2(x - 3.5, top_y),
        pos2(x + 3.5, top_y),
        pos2(x + 3.5, top_y + 5.5),
        pos2(x, top_y + 9.0),
        pos2(x - 3.5, top_y + 5.5),
    ];
    painter.add(Shape::convex_polygon(pts, color, Stroke::NONE));
}

fn paint_ring_handle(painter: &egui::Painter, center: egui::Pos2, fill: Color32, stroke: Color32) {
    painter.circle_filled(center, 4.5, fill);
    painter.circle_stroke(center, 4.5, Stroke::new(1.4, stroke));
}

impl WizApp {
    pub(super) fn render_ref_timeline_panel(
        &mut self,
        ui: &mut egui::Ui,
        ctx: &egui::Context,
        t: Tokens,
        dark: bool,
    ) {
        let full = ui.available_rect_before_wrap();
        paint_pane_frame(ui.painter(), full, dark);
        let border_col = pane_border(dark);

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
            Stroke::new(1.0, border_col),
        );
        let seq_tab_r = Rect::from_min_size(strip_r.min, Vec2::new(104.0, strip_r.height()));
        ui.painter().rect_filled(
            seq_tab_r,
            CornerRadius::ZERO,
            if dark {
                Color32::from_rgb(0x33, 0x33, 0x33)
            } else {
                t.row_selected
            },
        );
        ui.painter().text(
            pos2(strip_r.min.x + 12.0, strip_r.center().y),
            egui::Align2::LEFT_CENTER,
            format!("×  {}", self.demo.active_sequence),
            FontId::new(11.5, FontFamily::Name("Medium".into())),
            t.text,
        );
        paint_svg_icon(
            ctx,
            ui.painter(),
            Rect::from_center_size(
                pos2(seq_tab_r.max.x + 14.0, strip_r.center().y),
                Vec2::splat(15.0),
            ),
            UiIcon::List,
            t.text_faint,
        );
        ui.painter().text(
            pos2(seq_tab_r.max.x + 28.0, strip_r.center().y),
            egui::Align2::LEFT_CENTER,
            "Timeline",
            FontId::new(12.0, FontFamily::Proportional),
            t.text_dim,
        );

        let header_w = 166.0;
        let ruler_h = 48.0;
        let body_y = strip_r.max.y + 1.0;
        let track_h = 46.0;
        let lane_max_x = full.max.x - 1.0;

        let tl_bar = Rect::from_min_size(
            pos2(full.min.x + 1.0, body_y),
            Vec2::new(header_w - 1.0, ruler_h),
        );
        ui.painter().line_segment(
            [
                pos2(tl_bar.max.x, body_y),
                pos2(tl_bar.max.x, full.max.y - 1.0),
            ],
            Stroke::new(1.0, border_col),
        );
        ui.painter().text(
            pos2(tl_bar.min.x + 10.0, tl_bar.min.y + 13.0),
            egui::Align2::LEFT_CENTER,
            format_timecode_24(self.dock.playhead_frame),
            FontId::new(13.5, FontFamily::Monospace),
            ACCENT_TEXT,
        );
        ui.scope_builder(
            egui::UiBuilder::new().max_rect(Rect::from_min_size(
                pos2(tl_bar.min.x + 8.0, tl_bar.min.y + 24.0),
                Vec2::new(header_w - 16.0, 22.0),
            )),
            |ui| {
                ui.horizontal_centered(|ui| {
                    ui.spacing_mut().item_spacing.x = 5.0;
                    for (idx, icon, active, tip) in [
                        (0u8, UiIcon::Nest, false, "Insert as Nest"),
                        (1u8, UiIcon::Magnet, self.dock.snap_enabled, "Snap (S)"),
                        (2u8, UiIcon::Link, self.dock.linked_av, "Linked Selection"),
                        (3u8, UiIcon::Marker, false, "Add Marker (M)"),
                        (4u8, UiIcon::Wrench, false, "Timeline Display Settings"),
                    ] {
                        let (r, resp) = ui.allocate_exact_size(Vec2::splat(20.0), Sense::click());
                        let resp = resp
                            .on_hover_cursor(CursorIcon::PointingHand)
                            .on_hover_text(tip);
                        if active {
                            ui.painter().rect_filled(
                                r,
                                CornerRadius::same(3),
                                if dark {
                                    Color32::from_rgb(0x30, 0x30, 0x34)
                                } else {
                                    t.row_selected
                                },
                            );
                            ui.painter().rect_stroke(
                                r,
                                CornerRadius::same(3),
                                Stroke::new(
                                    1.0,
                                    if dark {
                                        Color32::from_rgb(0x4a, 0x4a, 0x50)
                                    } else {
                                        pane_border(dark)
                                    },
                                ),
                                StrokeKind::Inside,
                            );
                        } else if resp.hovered() {
                            ui.painter()
                                .rect_filled(r, CornerRadius::same(3), t.row_selected);
                        }
                        let col = if active {
                            if dark {
                                Color32::from_rgb(0xd4, 0xd4, 0xd8)
                            } else {
                                t.text
                            }
                        } else {
                            t.text_dim
                        };
                        paint_svg_icon(ctx, ui.painter(), r.shrink(3.5), icon, col);
                        if resp.clicked() {
                            match idx {
                                1 => self.dock.snap_enabled = !self.dock.snap_enabled,
                                2 => self.dock.linked_av = !self.dock.linked_av,
                                3 => self
                                    .dock
                                    .markers
                                    .push((self.dock.playhead_frame, "Marker".into())),
                                _ => {}
                            }
                        }
                    }
                });
            },
        );

        let ruler_r = Rect::from_min_max(
            pos2(full.min.x + header_w, body_y),
            pos2(lane_max_x, body_y + ruler_h),
        );
        ui.painter().line_segment(
            [
                pos2(full.min.x + 1.0, ruler_r.max.y),
                pos2(lane_max_x, ruler_r.max.y),
            ],
            Stroke::new(1.0, border_col),
        );

        // Alt+Wheel zooms timeline around the pointer.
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

        let pps = 26.0 * self.dock.timeline_zoom.clamp(0.4, 6.0);
        // Clip ruler ticks, labels, markers, and slim yellow render bar strictly to `ruler_r`.
        let r_painter = ui.painter_at(ruler_r);
        let render_y = ruler_r.max.y - 2.0;
        let seg_w = (DEMO_SEQ_DURATION_S * pps).min(ruler_r.width());
        r_painter.rect_filled(
            Rect::from_min_size(pos2(ruler_r.min.x, render_y), Vec2::new(seg_w, 2.0)),
            CornerRadius::ZERO,
            Color32::from_rgb(0xc8, 0xa8, 0x34),
        );

        let max_s = (ruler_r.width() / pps).ceil() as i32;
        for s in 0..=max_s {
            let x = ruler_r.min.x + s as f32 * pps;
            if x > ruler_r.max.x {
                break;
            }
            let tick_h = if s % 5 == 0 { 9.0 } else { 4.5 };
            r_painter.line_segment(
                [
                    pos2(x, ruler_r.max.y - tick_h - 3.0),
                    pos2(x, ruler_r.max.y - 3.0),
                ],
                Stroke::new(1.0, t.text_faint),
            );
            if s % 5 == 0 && x + 48.0 < ruler_r.max.x {
                let mm = s / 60;
                let ss = s % 60;
                r_painter.text(
                    pos2(x + 2.0, ruler_r.max.y - 20.0),
                    egui::Align2::LEFT_CENTER,
                    format!("00:{mm:02}:{ss:02}:00"),
                    FontId::new(10.0, FontFamily::Monospace),
                    t.text_dim,
                );
            }
        }
        for m in DEMO_MARKERS {
            let mx = ruler_r.min.x + m.time_s * pps;
            if mx < ruler_r.max.x - 4.0 {
                paint_pentagon_marker(&r_painter, mx, ruler_r.min.y + 4.0, m.color);
                let mr =
                    Rect::from_center_size(pos2(mx, ruler_r.min.y + 8.5), Vec2::new(9.0, 10.0));
                let _ = ui
                    .interact(mr, ui.scope_id().with(("tl-mk", m.label)), Sense::hover())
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

        let tracks = [
            ("V3", "Video 3", true, false),
            ("V2", "Video 2", true, false),
            ("V1", "Video 1", true, true),
            ("A1", "Audio 1", false, true),
            ("A2", "Audio 2", false, false),
            ("A3", "Audio 3", false, false),
        ];
        let mut ty = body_y + ruler_h + 1.0;
        let lane_clip_top = ty;
        for (idx, (code, name, is_vid, patched)) in tracks.iter().enumerate() {
            if idx == 3 {
                ui.painter().line_segment(
                    [pos2(full.min.x + 1.0, ty), pos2(lane_max_x, ty)],
                    Stroke::new(2.0, Color32::from_rgb(0x0c, 0x0c, 0x0e)),
                );
                ty += 2.0;
            }
            let hr = Rect::from_min_size(
                pos2(full.min.x + 1.0, ty),
                Vec2::new(header_w - 1.0, track_h),
            );
            ui.painter()
                .rect_filled(hr, CornerRadius::ZERO, panel_bg(dark));
            ui.painter().line_segment(
                [pos2(full.min.x + 1.0, hr.max.y), pos2(lane_max_x, hr.max.y)],
                Stroke::new(1.0, border_col),
            );

            // Non-overlapping track header slots: [patch x+8..26] [lock x+33] [target x+48..66] [controls x+76..]
            if *patched {
                let sp = Rect::from_min_size(
                    pos2(hr.min.x + 8.0, hr.min.y + 6.0),
                    Vec2::new(18.0, 34.0),
                );
                ui.painter()
                    .rect_filled(sp, CornerRadius::same(2), ACCENT_FILL);
                ui.painter().text(
                    sp.center(),
                    egui::Align2::CENTER_CENTER,
                    *code,
                    FontId::new(9.0, FontFamily::Name("Medium".into())),
                    Color32::WHITE,
                );
            }
            paint_svg_icon(
                ctx,
                ui.painter(),
                Rect::from_center_size(pos2(hr.min.x + 37.0, hr.center().y), Vec2::splat(12.5)),
                UiIcon::Lock,
                t.text_faint,
            );
            let tp =
                Rect::from_min_size(pos2(hr.min.x + 48.0, hr.min.y + 6.0), Vec2::new(18.0, 34.0));
            ui.painter()
                .rect_filled(tp, CornerRadius::same(2), ACCENT_FILL);
            ui.painter().text(
                tp.center(),
                egui::Align2::CENTER_CENTER,
                *code,
                FontId::new(9.0, FontFamily::Name("Medium".into())),
                Color32::WHITE,
            );

            if *is_vid {
                paint_svg_icon(
                    ctx,
                    ui.painter(),
                    Rect::from_center_size(
                        pos2(hr.min.x + 84.0, hr.min.y + 14.0),
                        Vec2::splat(13.5),
                    ),
                    UiIcon::Eye,
                    t.text_dim,
                );
                paint_svg_icon(
                    ctx,
                    ui.painter(),
                    Rect::from_center_size(
                        pos2(hr.min.x + 106.0, hr.min.y + 14.0),
                        Vec2::splat(12.5),
                    ),
                    UiIcon::TrackSyncLock,
                    t.text_faint,
                );
                paint_svg_icon(
                    ctx,
                    ui.painter(),
                    Rect::from_center_size(
                        pos2(hr.min.x + 128.0, hr.min.y + 14.0),
                        Vec2::splat(12.5),
                    ),
                    UiIcon::TrackKeyframes,
                    t.text_faint,
                );
            } else {
                ui.painter().text(
                    pos2(hr.min.x + 78.0, hr.min.y + 14.0),
                    egui::Align2::LEFT_CENTER,
                    "M   S",
                    FontId::new(10.0, FontFamily::Name("Medium".into())),
                    t.text_dim,
                );
                paint_svg_icon(
                    ctx,
                    ui.painter(),
                    Rect::from_center_size(
                        pos2(hr.min.x + 126.0, hr.min.y + 14.0),
                        Vec2::splat(13.0),
                    ),
                    UiIcon::TrackMic,
                    t.text_dim,
                );
            }
            ui.painter().text(
                pos2(hr.min.x + 78.0, hr.min.y + 32.0),
                egui::Align2::LEFT_CENTER,
                *name,
                FontId::new(10.5, FontFamily::Proportional),
                t.text_dim,
            );

            let lane_rect =
                Rect::from_min_max(pos2(ruler_r.min.x, ty), pos2(lane_max_x, ty + track_h));
            let lane_painter = ui.painter_at(lane_rect);
            let lane_bg = if dark {
                Color32::from_rgb(0x1b, 0x1b, 0x1d)
            } else {
                Color32::from_rgb(0xdc, 0xdc, 0xde)
            };
            lane_painter.rect_filled(
                Rect::from_min_max(lane_rect.min, pos2(lane_rect.max.x, lane_rect.max.y - 1.0)),
                CornerRadius::ZERO,
                lane_bg,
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
                    if cr.max.x < lane_rect.min.x || cr.min.x > lane_rect.max.x {
                        continue;
                    }
                    let selected = self.demo.selected_clip_id == Some(clip.id);
                    lane_painter.rect_filled(cr, CornerRadius::same(2), clip.color);
                    let hdr_r = Rect::from_min_size(cr.min, Vec2::new(cr.width(), 13.0));
                    lane_painter.rect_filled(
                        hdr_r,
                        CornerRadius {
                            nw: 2,
                            ne: 2,
                            sw: 0,
                            se: 0,
                        },
                        clip_header_color(target_lane),
                    );
                    if matches!(target_lane, ClipTrack::V1 | ClipTrack::V2)
                        && let Some(scene) = clip.scene
                    {
                        let tex = self.demo.ensure_scene_thumb(ctx, scene).id();
                        let strip_h = (cr.height() - 14.0).max(8.0);
                        let clip_body = Rect::from_min_max(
                            pos2(cr.min.x + 1.0, cr.min.y + 13.0),
                            pos2(cr.max.x - 1.0, cr.max.y - 1.0),
                        );
                        let thumb_w = (strip_h * 16.0 / 9.0)
                            .clamp(32.0, 56.0)
                            .min(clip_body.width());
                        let tp = lane_painter.with_clip_rect(clip_body.intersect(lane_rect));
                        tp.image(
                            tex,
                            Rect::from_min_size(clip_body.min, Vec2::new(thumb_w, strip_h)),
                            Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)),
                            Color32::WHITE,
                        );
                        if thumb_w < clip_body.width() - 2.0 {
                            let sep_x = clip_body.min.x + thumb_w;
                            tp.line_segment(
                                [pos2(sep_x, clip_body.min.y), pos2(sep_x, clip_body.max.y)],
                                Stroke::new(1.0, Color32::from_rgba_unmultiplied(0, 0, 0, 95)),
                            );
                        }
                    }
                    if matches!(target_lane, ClipTrack::A1 | ClipTrack::A2) {
                        paint_smooth_waveform(
                            &lane_painter,
                            cr,
                            target_lane == ClipTrack::A2,
                            clip.id,
                        );
                        if target_lane == ClipTrack::A1 {
                            lane_painter.rect_filled(
                                Rect::from_min_size(
                                    pos2(cr.min.x + 2.0, cr.max.y - 12.0),
                                    Vec2::new(9.0, 10.0),
                                ),
                                CornerRadius::same(1),
                                Color32::from_rgba_unmultiplied(0, 0, 0, 130),
                            );
                            lane_painter.text(
                                pos2(cr.min.x + 6.5, cr.max.y - 7.0),
                                egui::Align2::CENTER_CENTER,
                                "1",
                                FontId::new(8.0, FontFamily::Monospace),
                                Color32::WHITE,
                            );
                        }
                    }
                    let text_clip = Rect::from_min_max(
                        hdr_r.min,
                        pos2((hdr_r.max.x - 16.0).max(hdr_r.min.x), hdr_r.max.y),
                    );
                    lane_painter
                        .with_clip_rect(text_clip.intersect(lane_rect))
                        .text(
                            pos2(cr.min.x + 4.0, cr.min.y + 6.5),
                            egui::Align2::LEFT_CENTER,
                            clip.name,
                            FontId::new(9.5, FontFamily::Proportional),
                            Color32::WHITE,
                        );
                    if clip.has_fx && cr.width() > 34.0 {
                        lane_painter.text(
                            pos2(cr.max.x - 4.0, cr.min.y + 6.5),
                            egui::Align2::RIGHT_CENTER,
                            "fx",
                            FontId::new(9.0, FontFamily::Name("Medium".into())),
                            Color32::from_rgb(0xf5, 0xc8, 0x4b),
                        );
                    }
                    if clip.has_cross_dissolve {
                        let xr = Rect::from_center_size(
                            pos2(cr.min.x, cr.center().y),
                            Vec2::new(14.0, cr.height() - 2.0),
                        );
                        lane_painter.rect_filled(
                            xr,
                            CornerRadius::ZERO,
                            Color32::from_rgba_unmultiplied(48, 48, 54, 210),
                        );
                        let dissolve_stroke = Stroke::new(1.0, Color32::from_rgb(0xc4, 0xc4, 0xca));
                        lane_painter.rect_stroke(
                            xr,
                            CornerRadius::ZERO,
                            dissolve_stroke,
                            StrokeKind::Inside,
                        );
                        lane_painter
                            .line_segment([xr.left_top(), xr.right_bottom()], dissolve_stroke);
                        lane_painter
                            .line_segment([xr.right_top(), xr.left_bottom()], dissolve_stroke);
                    }
                    if selected {
                        lane_painter.rect_stroke(
                            cr,
                            CornerRadius::same(2),
                            Stroke::new(1.8, Color32::WHITE),
                            StrokeKind::Inside,
                        );
                    }
                    let hit = cr.intersect(lane_rect);
                    let c_resp = ui
                        .interact(
                            hit,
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
                            _ => {
                                self.demo.selected_clip_id = Some(clip.id);
                                self.studio.data.selected_ids = vec![clip.id];
                            }
                        }
                    }
                }
            }
            ty += track_h;
        }

        let ph_x = ruler_r.min.x + (self.dock.playhead_frame as f32 / DEMO_FPS as f32) * pps;
        if ph_x >= ruler_r.min.x && ph_x <= ruler_r.max.x {
            let cap = vec![
                pos2(ph_x - 5.0, ruler_r.max.y - 12.0),
                pos2(ph_x + 5.0, ruler_r.max.y - 12.0),
                pos2(ph_x + 5.0, ruler_r.max.y - 5.0),
                pos2(ph_x, ruler_r.max.y),
                pos2(ph_x - 5.0, ruler_r.max.y - 5.0),
            ];
            r_painter.add(Shape::convex_polygon(cap, ACCENT_TEXT, Stroke::NONE));
            ui.painter_at(Rect::from_min_max(
                pos2(ruler_r.min.x, lane_clip_top),
                pos2(lane_max_x, ty),
            ))
            .line_segment(
                [pos2(ph_x, lane_clip_top), pos2(ph_x, ty)],
                Stroke::new(1.5, ACCENT_TEXT),
            );
        }

        // Bottom Mix row + horizontal scrollbar with circular ring handles
        let mix_r = Rect::from_min_size(
            pos2(full.min.x + 1.0, full.max.y - 24.0),
            Vec2::new(header_w - 1.0, 23.0),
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
            ACCENT_TEXT,
        );
        let bar_r = Rect::from_min_max(
            pos2(ruler_r.min.x + 14.0, full.max.y - 14.0),
            pos2(lane_max_x - 14.0, full.max.y - 10.0),
        );
        ui.painter().rect_filled(
            bar_r,
            CornerRadius::same(2),
            if dark {
                Color32::from_rgb(0x2e, 0x2e, 0x32)
            } else {
                Color32::from_rgb(0xc4, 0xc4, 0xc8)
            },
        );
        let span = (bar_r.width() * 0.28).clamp(48.0, 260.0);
        let thumb_max_x = (bar_r.min.x + span).min(bar_r.max.x);
        ui.painter().rect_filled(
            Rect::from_min_max(bar_r.min, pos2(thumb_max_x, bar_r.max.y)),
            CornerRadius::same(2),
            if dark {
                Color32::from_rgb(0x54, 0x54, 0x58)
            } else {
                Color32::from_rgb(0x9a, 0x9a, 0xa0)
            },
        );
        paint_ring_handle(
            ui.painter(),
            pos2(bar_r.min.x, bar_r.center().y),
            panel_bg(dark),
            t.text_dim,
        );
        paint_ring_handle(
            ui.painter(),
            pos2(thumb_max_x, bar_r.center().y),
            panel_bg(dark),
            t.text_dim,
        );
    }
}
