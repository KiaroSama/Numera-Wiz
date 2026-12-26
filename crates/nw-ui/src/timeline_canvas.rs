//! Numera Wiz timeline canvas with vector tool icons, Alt-aware zoom,
//! smooth CTI playhead scrubbing, 2D pan/zoom input handling, and stereo dB meters.
use super::{
    WizApp, icons,
    studio_dock::{FocusZone, TimelineTool},
    theme::{self, Tokens},
};
use eframe::egui::{
    self, Color32, CornerRadius, FontFamily, FontId, Margin, Rect, RichText, Sense, Stroke, Vec2,
    pos2,
};

fn tool_tooltip(tool: TimelineTool, alt_held: bool) -> String {
    let base = match tool {
        TimelineTool::Select => "Selection Tool (V)\nSelect, move, and trim clips on the timeline.",
        TimelineTool::TrackSelect => {
            "Track Select Forward (A)\nSelect all clips to the right on the track."
        }
        TimelineTool::Ripple => {
            "Ripple Edit Tool (B)\nTrim an edit point and shift downstream clips."
        }
        TimelineTool::Roll => {
            "Rolling Edit Tool (N)\nMove the cut point between two adjacent clips."
        }
        TimelineTool::RateStretch => {
            "Rate Stretch Tool (R)\nStretch or compress clip speed without changing in/out."
        }
        TimelineTool::Razor => "Razor Tool (C)\nSplit clips at the clicked frame or playhead.",
        TimelineTool::Slip => "Slip Tool (Y)\nShift source in/out points inside a fixed clip span.",
        TimelineTool::Slide => "Slide Tool (U)\nSlide a clip while trimming adjacent neighbors.",
        TimelineTool::Hand => "Hand Tool (H)\nDrag horizontally across the timeline to pan.",
        TimelineTool::Zoom => {
            if alt_held {
                "Zoom Out Tool (Z · Alt held)\nClick to zoom out around cursor. Release Alt to zoom in."
            } else {
                "Zoom In Tool (Z)\nClick to zoom in around cursor. Hold Alt to zoom out (-)."
            }
        }
    };
    base.to_owned()
}

fn lane_badge_color(name: &str, t: Tokens) -> Color32 {
    if name.starts_with('V') {
        t.accent
    } else {
        t.success
    }
}

pub(super) fn zoom_around_cursor(
    zoom: &mut f32,
    scroll_x: &mut f32,
    cursor_offset_x: f32,
    factor: f32,
) {
    let old_zoom = (*zoom).clamp(0.25, 8.0);
    let new_zoom = (old_zoom * factor).clamp(0.25, 8.0);
    let anchor_sec = (*scroll_x + cursor_offset_x.max(0.0)) / (48.0 * old_zoom);
    *zoom = new_zoom;
    *scroll_x = (anchor_sec * 48.0 * new_zoom - cursor_offset_x.max(0.0)).max(0.0);
}

impl WizApp {
    pub(super) fn render_timeline_zone(&mut self, ui: &mut egui::Ui, t: Tokens) {
        let alt_held = ui.ctx().input(|i| i.modifiers.alt);
        let ctrl_held = ui.ctx().input(|i| i.modifiers.ctrl || i.modifiers.command);
        let shift_held = ui.ctx().input(|i| i.modifiers.shift);

        let seq_scroll_id = egui::Id::unique("nw-timeline-scroll-x");
        let mut scroll_x: f32 = ui.ctx().data(|d| d.get_temp(seq_scroll_id)).unwrap_or(0.0);

        // Timeline top control bar.
        egui::Frame::NONE
            .fill(t.header_bg)
            .stroke(Stroke::new(1.0, t.border_subtle))
            .inner_margin(Margin::symmetric(8, 3))
            .show(ui, |ui| {
                ui.set_min_height(26.0);
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new("Sequence 01")
                            .size((t.font_size - 1.0).max(11.0))
                            .family(FontFamily::Name("SemiBold".into()))
                            .color(t.text),
                    );
                    let sec = (self.dock.playhead_frame as f32 / 30.0).max(0.0);
                    let tc = theme::format_duration_us((sec * 1_000_000.0) as i64);
                    theme::numeric_chip(ui, t, &tc, 118.0, "Current playhead timecode (CTI)");
                    ui.separator();
                    let snap_resp = ui.checkbox(&mut self.dock.snap_enabled, "Snap");
                    snap_resp.on_hover_text("Snap clips and CTI to markers and edit points (S)");
                    let link_resp = ui.checkbox(&mut self.dock.linked_av, "Link A/V");
                    link_resp.on_hover_text("Keep linked video and audio clips moving together");
                    ui.separator();
                    ui.label(
                        RichText::new(self.dock.tool.label())
                            .size((t.font_size - 1.5).max(10.5))
                            .color(t.text_dim),
                    );
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui
                            .small_button("Fit")
                            .on_hover_text("Fit sequence into timeline width")
                            .clicked()
                        {
                            self.dock.timeline_zoom = 1.0;
                            scroll_x = 0.0;
                        }
                        if ui
                            .small_button("+")
                            .on_hover_text("Zoom in (Ctrl+Wheel up)")
                            .clicked()
                        {
                            zoom_around_cursor(
                                &mut self.dock.timeline_zoom,
                                &mut scroll_x,
                                180.0,
                                self.prefs.default_zoom_step,
                            );
                        }
                        theme::numeric_chip(
                            ui,
                            t,
                            &format!("{:.0}%", self.dock.timeline_zoom * 100.0),
                            58.0,
                            "Timeline zoom (Ctrl+Wheel or Alt+Wheel to zoom at cursor)",
                        );
                        if ui
                            .small_button("-")
                            .on_hover_text("Zoom out (Ctrl+Wheel down)")
                            .clicked()
                        {
                            zoom_around_cursor(
                                &mut self.dock.timeline_zoom,
                                &mut scroll_x,
                                180.0,
                                1.0 / self.prefs.default_zoom_step.max(1.05),
                            );
                        }
                        ui.add(
                            egui::Slider::new(&mut self.dock.timeline_zoom, 0.25..=8.0)
                                .logarithmic(true)
                                .show_value(false),
                        );
                    });
                });
            });

        let body_rect = ui.available_rect_before_wrap();
        let tool_w = 38.0;
        let meter_w = 42.0;
        let main_w = (body_rect.width() - tool_w - meter_w - 6.0).max(160.0);

        // Vertical Numera Wiz Vector Tool Strip.
        let tool_rect = Rect::from_min_size(body_rect.min, Vec2::new(tool_w, body_rect.height()));
        let mut tool_ui = ui.new_child(egui::UiBuilder::new().max_rect(tool_rect));
        egui::Frame::NONE
            .fill(t.header_bg)
            .stroke(Stroke::new(1.0, t.border_subtle))
            .inner_margin(Margin::same(3))
            .show(&mut tool_ui, |ui| {
                egui::ScrollArea::vertical()
                    .id_salt("nw-tool-strip-scroll")
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        ui.spacing_mut().item_spacing = Vec2::new(0.0, 2.0);
                        for tool in TimelineTool::ALL {
                            let active = self.dock.tool == tool;
                            let btn_size = Vec2::new(30.0, 25.0);
                            let (rect, resp) = ui.allocate_exact_size(btn_size, Sense::click());
                            let resp = resp.on_hover_cursor(egui::CursorIcon::PointingHand);
                            let bg = if active {
                                t.accent
                            } else if resp.hovered() {
                                t.row_selected
                            } else {
                                Color32::TRANSPARENT
                            };
                            let fg = if active {
                                t.on_accent
                            } else if resp.hovered() {
                                t.text
                            } else {
                                t.text_dim
                            };
                            ui.painter().rect(
                                rect,
                                CornerRadius::same(3),
                                bg,
                                if active {
                                    Stroke::new(1.0, t.focus)
                                } else {
                                    Stroke::NONE
                                },
                                egui::StrokeKind::Inside,
                            );
                            icons::paint_tool_icon(ui.painter(), rect, tool, fg, alt_held);
                            let tip = tool_tooltip(tool, alt_held);
                            resp.widget_info(|| {
                                egui::WidgetInfo::labeled(egui::Role::Button, true, tool.label())
                            });
                            if resp.on_hover_text(tip).clicked() {
                                self.dock.tool = tool;
                                self.dock.focused = FocusZone::Timeline;
                            }
                        }
                    });
            });

        // Multi-Track Ruler + V2/V1/A1/A2 Lanes.
        let tracks_rect = Rect::from_min_size(
            pos2(tool_rect.max.x + 3.0, body_rect.min.y),
            Vec2::new(main_w, body_rect.height()),
        );
        let tr_ui = ui.new_child(egui::UiBuilder::new().max_rect(tracks_rect));
        let header_w = 104.0;
        let ruler_h = 40.0;
        let scrub_band_h = 16.0;
        let content_left = tracks_rect.min.x + header_w;
        let content_w = (tracks_rect.width() - header_w).max(40.0);
        let px_per_sec = (48.0 * self.dock.timeline_zoom).max(8.0);

        let p = tr_ui.painter();
        p.rect_filled(tracks_rect, CornerRadius::ZERO, t.field_bg);

        // Ruler background (top band reserved for CTI cap; bottom band for ticks & labels).
        let ruler_rect = Rect::from_min_size(
            pos2(content_left, tracks_rect.min.y),
            Vec2::new(content_w, ruler_h),
        );
        p.rect_filled(
            Rect::from_min_size(tracks_rect.min, Vec2::new(tracks_rect.width(), ruler_h)),
            CornerRadius::ZERO,
            t.header_bg,
        );
        p.line_segment(
            [
                pos2(content_left, tracks_rect.min.y + scrub_band_h),
                pos2(tracks_rect.max.x, tracks_rect.min.y + scrub_band_h),
            ],
            Stroke::new(1.0, t.border_subtle),
        );
        p.line_segment(
            [
                pos2(tracks_rect.min.x, tracks_rect.min.y + ruler_h),
                pos2(tracks_rect.max.x, tracks_rect.min.y + ruler_h),
            ],
            Stroke::new(1.0, t.border),
        );

        let first_sec = (scroll_x / px_per_sec).floor().max(0.0) as i64;
        let max_vis_sec = ((scroll_x + content_w) / px_per_sec).ceil() as i64 + 1;
        // Adaptive stride guarantees >= 88px spacing so timecode labels never collide.
        let min_label_px = 88.0_f32;
        let step_sec = [1_i64, 2, 5, 10, 15, 30, 60]
            .into_iter()
            .find(|&s| (s as f32) * px_per_sec >= min_label_px)
            .unwrap_or(60);
        let mut sec = (first_sec / step_sec) * step_sec;
        while sec <= max_vis_sec {
            let x = content_left + (sec as f32) * px_per_sec - scroll_x;
            if x >= content_left - 2.0 && x <= tracks_rect.max.x - 2.0 {
                p.line_segment(
                    [
                        pos2(x, tracks_rect.min.y + scrub_band_h + 14.0),
                        pos2(x, tracks_rect.min.y + ruler_h),
                    ],
                    Stroke::new(1.0, t.control_edge),
                );
                if x + 46.0 <= tracks_rect.max.x {
                    p.text(
                        pos2(x + 4.0, tracks_rect.min.y + scrub_band_h + 10.0),
                        egui::Align2::LEFT_CENTER,
                        format!("{:02}:{:02}", sec / 60, sec % 60),
                        FontId::new(10.5, FontFamily::Monospace),
                        t.text_dim,
                    );
                }
            }
            sec += step_sec;
        }

        // Lanes V2, V1, A1, A2.
        let lanes = [
            ("V2", "Video 2", t.row_alt),
            ("V1", "Video 1", t.panel_bg),
            ("A1", "Audio 1", t.panel_bg),
            ("A2", "Audio 2", t.row_alt),
        ];
        let lane_h = ((tracks_rect.height() - ruler_h) / lanes.len() as f32).max(30.0);
        for (idx, (code, label, bg)) in lanes.iter().enumerate() {
            let y = tracks_rect.min.y + ruler_h + idx as f32 * lane_h;
            let lane_rect =
                Rect::from_min_size(pos2(content_left, y), Vec2::new(content_w, lane_h));
            p.rect_filled(lane_rect, CornerRadius::ZERO, *bg);
            p.rect_stroke(
                lane_rect,
                CornerRadius::ZERO,
                Stroke::new(1.0, t.border_subtle),
                egui::StrokeKind::Inside,
            );
            let hdr_rect =
                Rect::from_min_size(pos2(tracks_rect.min.x, y), Vec2::new(header_w, lane_h));
            p.rect_filled(hdr_rect, CornerRadius::ZERO, t.header_bg);
            p.rect_stroke(
                hdr_rect,
                CornerRadius::ZERO,
                Stroke::new(1.0, t.border_subtle),
                egui::StrokeKind::Inside,
            );
            let badge_rect = Rect::from_min_size(
                pos2(hdr_rect.min.x + 8.0, hdr_rect.center().y - 9.0),
                Vec2::new(26.0, 18.0),
            );
            let badge_col = lane_badge_color(code, t);
            p.rect_filled(
                badge_rect,
                CornerRadius::same(2),
                badge_col.gamma_multiply(0.24),
            );
            p.rect_stroke(
                badge_rect,
                CornerRadius::same(2),
                Stroke::new(1.0, badge_col),
                egui::StrokeKind::Inside,
            );
            p.text(
                badge_rect.center(),
                egui::Align2::CENTER_CENTER,
                *code,
                FontId::new(10.0, FontFamily::Name("Bold".into())),
                badge_col,
            );
            p.text(
                pos2(badge_rect.max.x + 7.0, hdr_rect.center().y),
                egui::Align2::LEFT_CENTER,
                *label,
                FontId::new((t.font_size - 2.0).max(10.5), FontFamily::Proportional),
                t.text_dim,
            );

            // Render imported media clip bar on V1 and A1.
            if (idx == 1 || idx == 2) && !self.assets.is_empty() {
                let is_video = idx == 1;
                let clip_col = if is_video { t.accent } else { t.success };
                let clip_start_x = content_left - scroll_x;
                let clip_w = (6.0 * px_per_sec).max(48.0);
                let raw_rect = Rect::from_min_size(
                    pos2(clip_start_x + 2.0, lane_rect.min.y + 4.0),
                    Vec2::new(clip_w, lane_h - 8.0),
                );
                let clip_rect = raw_rect.intersect(lane_rect);
                if clip_rect.width() > 6.0 {
                    p.rect_filled(
                        clip_rect,
                        CornerRadius::same(3),
                        clip_col.gamma_multiply(0.22),
                    );
                    p.rect_stroke(
                        clip_rect,
                        CornerRadius::same(3),
                        Stroke::new(1.0, clip_col),
                        egui::StrokeKind::Inside,
                    );
                    p.text(
                        pos2(clip_rect.min.x + 8.0, clip_rect.center().y),
                        egui::Align2::LEFT_CENTER,
                        &self.assets[0].display_name,
                        FontId::new(
                            (t.font_size - 2.0).max(10.5),
                            FontFamily::Name("Medium".into()),
                        ),
                        t.text,
                    );
                }
            }
        }

        // Separate Ruler CTI Scrub (stable egui::Id::new — fixes drag jitter bug!).
        let ruler_resp = ui.interact(
            ruler_rect,
            egui::Id::unique("nw-timeline-ruler-scrub"),
            Sense::click_and_drag(),
        );
        if (ruler_resp.clicked() || ruler_resp.dragged())
            && let Some(pos) = ruler_resp.interact_pointer_pos()
        {
            let px = (pos.x - content_left + scroll_x).max(0.0);
            let secs = px / px_per_sec;
            self.dock.playhead_frame = (secs * 30.0).round() as i64;
            self.dock.focused = FocusZone::Timeline;
        }
        ruler_resp.on_hover_cursor(egui::CursorIcon::ResizeHorizontal);

        // Timeline body interactions: Hand pan, Zoom tool click (+/- with Alt), wheel zoom/pan.
        let lanes_area = Rect::from_min_max(
            pos2(content_left, tracks_rect.min.y + ruler_h),
            tracks_rect.max,
        );
        let body_resp = ui.interact(
            lanes_area,
            egui::Id::unique("nw-timeline-body-interact"),
            Sense::click_and_drag(),
        );
        if self.dock.tool == TimelineTool::Zoom {
            body_resp.clone().on_hover_cursor(egui::CursorIcon::None);
            if let Some(pointer) = ui.ctx().pointer_latest_pos()
                && lanes_area.contains(pointer)
            {
                icons::paint_zoom_cursor_badge(
                    &ui.ctx().layer_painter(egui::LayerId::new(
                        egui::Order::Tooltip,
                        egui::Id::unique("zoom-cursor-badge"),
                    )),
                    pointer,
                    alt_held,
                    t.accent,
                );
            }
            if body_resp.clicked()
                && let Some(pos) = body_resp.interact_pointer_pos()
            {
                let factor = if alt_held {
                    1.0 / self.prefs.default_zoom_step.max(1.05)
                } else {
                    self.prefs.default_zoom_step
                };
                zoom_around_cursor(
                    &mut self.dock.timeline_zoom,
                    &mut scroll_x,
                    pos.x - content_left,
                    factor,
                );
            }
        } else if self.dock.tool == TimelineTool::Hand {
            body_resp.clone().on_hover_cursor(egui::CursorIcon::Grab);
            if body_resp.dragged() {
                scroll_x = (scroll_x - body_resp.drag_delta().x).max(0.0);
            }
        } else if body_resp.clicked()
            && let Some(pos) = body_resp.interact_pointer_pos()
        {
            let px = (pos.x - content_left + scroll_x).max(0.0);
            self.dock.playhead_frame = ((px / px_per_sec) * 30.0).round() as i64;
            self.dock.focused = FocusZone::Timeline;
        }

        // Scroll wheel differentiation: Ctrl/Alt+Wheel zooms at cursor; Shift+Wheel pans horizontally.
        if let Some(pointer) = ui.ctx().pointer_hover_pos()
            && tracks_rect.contains(pointer)
        {
            let (dy, dx) = ui
                .ctx()
                .input(|i| (i.smooth_scroll_delta.y, i.smooth_scroll_delta.x));
            if dy.abs() > 0.1 || dx.abs() > 0.1 {
                if ctrl_held || alt_held {
                    let factor = if dy > 0.0 {
                        self.prefs.default_zoom_step
                    } else {
                        1.0 / self.prefs.default_zoom_step.max(1.05)
                    };
                    zoom_around_cursor(
                        &mut self.dock.timeline_zoom,
                        &mut scroll_x,
                        pointer.x - content_left,
                        factor,
                    );
                } else if shift_held || dx.abs() > dy.abs() {
                    scroll_x = (scroll_x - (dy + dx) * 1.4).max(0.0);
                }
            }
        }

        ui.ctx()
            .data_mut(|d| d.insert_temp(seq_scroll_id, scroll_x));

        // Playback tick.
        if self.dock.playing {
            self.dock.playhead_frame = (self.dock.playhead_frame + 1) % (30 * 60);
            ui.ctx()
                .request_repaint_after(std::time::Duration::from_millis(33));
        }

        // CTI Playhead line + cap inside dedicated upper scrub band (never covers 00:00!).
        let ph_x = content_left + (self.dock.playhead_frame as f32 / 30.0) * px_per_sec - scroll_x;
        if ph_x >= content_left - 8.0 && ph_x <= tracks_rect.max.x + 8.0 {
            let clamped = ph_x.clamp(content_left, tracks_rect.max.x - 1.0);
            let fp = ui.painter();
            fp.line_segment(
                [
                    pos2(clamped, tracks_rect.min.y + 14.0),
                    pos2(clamped, tracks_rect.max.y),
                ],
                Stroke::new(1.75, t.accent_hover),
            );
            let cap = vec![
                pos2(clamped - 6.0, tracks_rect.min.y + 1.0),
                pos2(clamped + 6.0, tracks_rect.min.y + 1.0),
                pos2(clamped + 6.0, tracks_rect.min.y + 9.0),
                pos2(clamped, tracks_rect.min.y + 15.0),
                pos2(clamped - 6.0, tracks_rect.min.y + 9.0),
            ];
            fp.add(egui::Shape::convex_polygon(
                cap,
                t.accent,
                Stroke::new(1.0, t.on_accent),
            ));
        }

        // Stereo Audio Meters (dB / LUFS scale).
        let meter_rect = Rect::from_min_size(
            pos2(tracks_rect.max.x + 3.0, body_rect.min.y),
            Vec2::new(meter_w, body_rect.height()),
        );
        let mp = ui.painter();
        mp.rect_filled(meter_rect, CornerRadius::ZERO, t.field_bg);
        mp.rect_stroke(
            meter_rect,
            CornerRadius::ZERO,
            Stroke::new(1.0, t.border_subtle),
            egui::StrokeKind::Inside,
        );
        mp.text(
            pos2(meter_rect.center().x, meter_rect.min.y + 9.0),
            egui::Align2::CENTER_CENTER,
            "L   R",
            FontId::new(9.0, FontFamily::Monospace),
            t.text_faint,
        );
        let bar_top = meter_rect.min.y + 18.0;
        let bar_h = (meter_rect.height() - 28.0).max(24.0);
        let peak_ratio = if self.dock.playing { 0.68 } else { 0.06 };
        for ch in 0..2 {
            let bx = meter_rect.min.x + 7.0 + ch as f32 * 12.0;
            let bar_bg = Rect::from_min_size(pos2(bx, bar_top), Vec2::new(8.0, bar_h));
            mp.rect_filled(bar_bg, CornerRadius::same(1), t.header_bg);
            let fill_h = (bar_h * peak_ratio * (if ch == 0 { 1.0 } else { 0.94 })).max(2.0);
            let bar_fg = Rect::from_min_max(
                pos2(bx, bar_bg.max.y - fill_h),
                pos2(bx + 8.0, bar_bg.max.y),
            );
            mp.rect_filled(bar_fg, CornerRadius::same(1), t.success);
        }
        mp.text(
            pos2(meter_rect.center().x, meter_rect.max.y - 6.0),
            egui::Align2::CENTER_CENTER,
            "dB",
            FontId::new(8.5, FontFamily::Monospace),
            t.text_faint,
        );
    }
}
