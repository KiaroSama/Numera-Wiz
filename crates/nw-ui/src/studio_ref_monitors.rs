//! Top-row panels for the reference Editing workspace: Source monitor, Program monitor
//! (with 3-row Phosphor SVG transport/scrub controls), and Properties / Essential Graphics / Text inspector.

use super::{
    WizApp,
    demo_project::{DEMO_FPS, DEMO_MARKERS, DEMO_SEQ_DURATION_S, SourceItem, format_timecode_24},
    studio_ref_edit::{ACCENT_TEXT, CenterRightTab, pane_border, panel_bg},
    svg_icons::{UiIcon, paint_svg_icon},
    theme::Tokens,
};
use eframe::egui::{
    self, Color32, CornerRadius, CursorIcon, FontFamily, FontId, Rect, RichText, Sense, Shape,
    Stroke, StrokeKind, Vec2, pos2,
};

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
    pub(super) fn render_ref_source_panel(&mut self, ui: &mut egui::Ui, t: Tokens, dark: bool) {
        let full = ui.available_rect_before_wrap();
        ui.painter()
            .rect_filled(full, CornerRadius::ZERO, panel_bg(dark));
        if let Some(item) = self.demo.loaded_source {
            let tex = self.demo.ensure_source_texture(ui.ctx(), item);
            let avail = full.shrink(12.0);
            let w = avail.width().min(avail.height() * 16.0 / 9.0).max(80.0);
            let h = w * 9.0 / 16.0;
            let img_rect = Rect::from_center_size(avail.center(), Vec2::new(w, h));
            ui.painter().image(
                tex.id(),
                img_rect,
                Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)),
                Color32::WHITE,
            );
            let name = match item {
                SourceItem::Scene(s) => s.file_name(),
                SourceItem::Graphic(g) => g.name(),
            };
            ui.painter().text(
                pos2(full.min.x + 12.0, full.max.y - 16.0),
                egui::Align2::LEFT_CENTER,
                name,
                FontId::new(11.5, FontFamily::Name("Medium".into())),
                t.text_dim,
            );
        } else {
            ui.painter().text(
                full.center(),
                egui::Align2::CENTER_CENTER,
                "(no clips)",
                FontId::new(12.0, FontFamily::Proportional),
                t.text_faint,
            );
        }
    }

    pub(super) fn render_ref_program_panel(
        &mut self,
        ui: &mut egui::Ui,
        ctx: &egui::Context,
        t: Tokens,
        dark: bool,
    ) {
        let full = ui.available_rect_before_wrap();
        let ctrl_h = 80.0;
        let canvas = Rect::from_min_max(
            full.min,
            pos2(full.max.x, (full.max.y - ctrl_h).max(full.min.y + 80.0)),
        );
        ui.painter().rect_filled(
            canvas,
            CornerRadius::ZERO,
            if dark {
                Color32::from_rgb(0x0a, 0x0a, 0x0a)
            } else {
                panel_bg(dark)
            },
        );

        let pad = canvas.shrink2(Vec2::new(4.0, 0.0));
        let fw = pad.width().min(pad.height() * 16.0 / 9.0).max(60.0);
        let fh = fw * 9.0 / 16.0;
        let frame_rect = Rect::from_center_size(pad.center(), Vec2::new(fw, fh));
        let active_grade = self
            .studio
            .primary_selected()
            .map(|id| self.studio.props_of(id))
            .filter(|p| p.color_grade_attached)
            .map(|p| p.grade);
        let tex = self.demo.ensure_program_texture_graded(
            ctx,
            self.dock.playhead_frame,
            active_grade.as_ref(),
            self.studio.display_mode,
        );
        ui.painter().image(
            tex.id(),
            frame_rect,
            Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)),
            Color32::WHITE,
        );
        // Live Graphics layers overlay on Program monitor
        for lyr in &self.studio.data.layers {
            if !lyr.visible {
                continue;
            }
            let cx = frame_rect.min.x + lyr.x * frame_rect.width();
            let cy = frame_rect.min.y + lyr.y * frame_rect.height();
            let lr = Rect::from_center_size(
                pos2(cx, cy),
                Vec2::new(lyr.w * frame_rect.width(), lyr.h * frame_rect.height()),
            );
            match lyr.kind {
                crate::studio_engine::GraphicsKind::Rectangle => {
                    ui.painter()
                        .rect_filled(lr, CornerRadius::same(4), lyr.bg_color);
                }
                crate::studio_engine::GraphicsKind::Ellipse => {
                    ui.painter().circle_filled(
                        lr.center(),
                        lr.width().min(lr.height()) * 0.5,
                        lyr.bg_color,
                    );
                }
                crate::studio_engine::GraphicsKind::Polygon => {
                    ui.painter()
                        .rect_filled(lr, CornerRadius::same(8), lyr.bg_color);
                }
                crate::studio_engine::GraphicsKind::Text
                | crate::studio_engine::GraphicsKind::VerticalText => {
                    ui.painter().text(
                        pos2(cx, cy),
                        egui::Align2::CENTER_CENTER,
                        &lyr.text,
                        FontId::proportional(
                            (lyr.font_size * frame_rect.height() / 360.0).max(10.0),
                        ),
                        lyr.color,
                    );
                }
            }
        }
        // Live active Captions overlay
        if self.studio.show_captions {
            for cap in &self.studio.data.captions {
                if self.dock.playhead_frame >= cap.start_frame
                    && self.dock.playhead_frame <= cap.end_frame
                {
                    let cy = frame_rect.max.y - frame_rect.height() * 0.12;
                    let pill = Rect::from_center_size(
                        pos2(frame_rect.center().x, cy),
                        Vec2::new(frame_rect.width() * 0.72, 26.0),
                    );
                    ui.painter().rect_filled(
                        pill,
                        CornerRadius::same(4),
                        Color32::from_rgba_unmultiplied(0, 0, 0, 190),
                    );
                    ui.painter().text(
                        pill.center(),
                        egui::Align2::CENTER_CENTER,
                        &cap.text,
                        FontId::proportional(13.0),
                        Color32::WHITE,
                    );
                    break;
                }
            }
        }
        self.guides.paint_and_interact(
            ui,
            frame_rect,
            t,
            self.prefs.show_rulers,
            self.prefs.snap_to_guides,
            "program-monitor-ref",
        );
        if self.demo.safe_margins {
            ui.painter().rect_stroke(
                frame_rect.shrink2(frame_rect.size() * 0.05),
                CornerRadius::ZERO,
                Stroke::new(1.0, Color32::from_rgba_unmultiplied(255, 255, 255, 110)),
                StrokeKind::Inside,
            );
            ui.painter().rect_stroke(
                frame_rect.shrink2(frame_rect.size() * 0.10),
                CornerRadius::ZERO,
                Stroke::new(1.0, Color32::from_rgba_unmultiplied(255, 255, 255, 80)),
                StrokeKind::Inside,
            );
        }

        let ctrl_rect = Rect::from_min_max(pos2(full.min.x, canvas.max.y), full.max);
        ui.painter()
            .rect_filled(ctrl_rect, CornerRadius::ZERO, panel_bg(dark));

        let row1 = Rect::from_min_size(ctrl_rect.min, Vec2::new(ctrl_rect.width(), 26.0));
        let row2 = Rect::from_min_size(
            pos2(ctrl_rect.min.x, row1.max.y),
            Vec2::new(ctrl_rect.width(), 22.0),
        );
        let row3 = Rect::from_min_size(
            pos2(ctrl_rect.min.x, row2.max.y),
            Vec2::new(ctrl_rect.width(), 32.0),
        );

        // Row 1: Timecode, Fit, Res, Wrench Settings, Duration
        ui.scope_builder(
            egui::UiBuilder::new().max_rect(row1.shrink2(Vec2::new(10.0, 2.0))),
            |ui| {
                let st = ui.style_mut();
                let flat_bg = if dark {
                    Color32::from_rgb(0x14, 0x14, 0x14)
                } else {
                    Color32::from_rgb(0xf2, 0xf2, 0xf4)
                };
                let flat_stroke = Stroke::new(
                    1.0,
                    if dark {
                        Color32::from_rgb(0x2e, 0x2e, 0x32)
                    } else {
                        pane_border(dark)
                    },
                );
                st.spacing.button_padding = Vec2::new(6.0, 2.0);
                st.visuals.widgets.inactive.weak_bg_fill = flat_bg;
                st.visuals.widgets.inactive.bg_fill = flat_bg;
                st.visuals.widgets.inactive.bg_stroke = flat_stroke;
                st.visuals.widgets.inactive.corner_radius = CornerRadius::same(2);
                st.visuals.widgets.hovered.weak_bg_fill = if dark {
                    Color32::from_rgb(0x22, 0x22, 0x26)
                } else {
                    t.row_selected
                };
                st.visuals.widgets.hovered.bg_stroke = flat_stroke;
                st.visuals.widgets.hovered.corner_radius = CornerRadius::same(2);
                st.visuals.widgets.open.weak_bg_fill = flat_bg;
                st.visuals.widgets.open.bg_stroke = flat_stroke;
                st.visuals.widgets.open.corner_radius = CornerRadius::same(2);
                ui.horizontal_centered(|ui| {
                    ui.label(
                        RichText::new(format_timecode_24(self.dock.playhead_frame))
                            .size(12.5)
                            .family(FontFamily::Monospace)
                            .color(ACCENT_TEXT),
                    );
                    ui.add_space(4.0);
                    egui::ComboBox::from_id_salt("nw-prog-zoom")
                        .selected_text(RichText::new(self.demo.program_zoom).size(11.0))
                        .width(52.0)
                        .show_ui(ui, |ui| {
                            for z in ["Fit", "25%", "50%", "100%", "200%"] {
                                ui.selectable_value(&mut self.demo.program_zoom, z, z);
                            }
                        });
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        let dur_frames = (DEMO_SEQ_DURATION_S * DEMO_FPS as f32) as i64;
                        ui.label(
                            RichText::new(format_timecode_24(dur_frames))
                                .size(11.5)
                                .family(FontFamily::Monospace)
                                .color(t.text),
                        );
                        ui.add_space(4.0);
                        let (wr, wresp) = ui.allocate_exact_size(Vec2::splat(20.0), Sense::click());
                        let wresp = wresp
                            .on_hover_cursor(CursorIcon::PointingHand)
                            .on_hover_text("Program Monitor Settings");
                        if wresp.hovered() {
                            ui.painter()
                                .rect_filled(wr, CornerRadius::same(3), t.row_selected);
                        }
                        paint_svg_icon(
                            ctx,
                            ui.painter(),
                            wr.shrink(3.0),
                            UiIcon::Wrench,
                            if wresp.hovered() { t.text } else { t.text_dim },
                        );
                        egui::Popup::menu(&wresp).show(|ui| {
                            ui.checkbox(&mut self.demo.safe_margins, "Safe Margins");
                            if ui
                                .checkbox(&mut self.prefs.show_rulers, "Show Rulers")
                                .changed()
                            {
                                self.apply_preferences(ctx);
                            }
                            if ui
                                .checkbox(&mut self.prefs.snap_to_guides, "Snap to Guides")
                                .changed()
                            {
                                self.apply_preferences(ctx);
                            }
                        });
                        ui.add_space(2.0);
                        egui::ComboBox::from_id_salt("nw-prog-res")
                            .selected_text(RichText::new(self.demo.program_res).size(11.0))
                            .width(44.0)
                            .show_ui(ui, |ui| {
                                for res in ["Full", "1/2", "1/4"] {
                                    ui.selectable_value(&mut self.demo.program_res, res, res);
                                }
                            });
                    });
                });
            },
        );

        // Row 2: Scrub bar with ticks, colored pentagon flags, blue playhead, and ring handles
        let bar = Rect::from_min_max(
            pos2(row2.min.x + 14.0, row2.center().y + 2.5),
            pos2(row2.max.x - 14.0, row2.center().y + 8.0),
        );
        ui.painter().rect_filled(
            bar,
            CornerRadius::same(2),
            if dark {
                Color32::from_rgb(0x52, 0x52, 0x56)
            } else {
                Color32::from_rgb(0xa8, 0xa8, 0xae)
            },
        );
        ui.painter().rect_stroke(
            bar,
            CornerRadius::same(2),
            Stroke::new(0.8, pane_border(dark)),
            StrokeKind::Inside,
        );
        let tick_count = 48;
        for ti in 0..=tick_count {
            let tx = bar.min.x + (ti as f32 / tick_count as f32) * bar.width();
            let th = if ti % 6 == 0 { 5.0 } else { 2.5 };
            ui.painter().line_segment(
                [pos2(tx, bar.min.y - 2.0 - th), pos2(tx, bar.min.y - 2.0)],
                Stroke::new(0.8, t.text_faint),
            );
        }
        for m in DEMO_MARKERS {
            let mx = bar.min.x + (m.time_s / DEMO_SEQ_DURATION_S).clamp(0.0, 1.0) * bar.width();
            paint_pentagon_marker(ui.painter(), mx, bar.min.y - 11.0, m.color);
            let mr = Rect::from_center_size(pos2(mx, bar.min.y - 6.5), Vec2::new(9.0, 10.0));
            let _ = ui
                .interact(mr, ui.scope_id().with(("prog-mk", m.label)), Sense::hover())
                .on_hover_text(m.label);
        }
        let frac = (self.dock.playhead_frame as f32 / (DEMO_SEQ_DURATION_S * DEMO_FPS as f32))
            .clamp(0.0, 1.0);
        let px = bar.min.x + frac * bar.width();
        ui.painter().line_segment(
            [pos2(px, bar.min.y - 10.0), pos2(px, bar.max.y + 2.0)],
            Stroke::new(1.5, ACCENT_TEXT),
        );
        paint_ring_handle(
            ui.painter(),
            pos2(bar.min.x, bar.center().y),
            panel_bg(dark),
            if dark {
                Color32::from_rgb(0xa8, 0xa8, 0xae)
            } else {
                t.text_dim
            },
        );
        paint_ring_handle(
            ui.painter(),
            pos2(bar.max.x, bar.center().y),
            panel_bg(dark),
            if dark {
                Color32::from_rgb(0xa8, 0xa8, 0xae)
            } else {
                t.text_dim
            },
        );
        let scrub_resp = ui
            .interact(
                row2.shrink2(Vec2::new(12.0, 0.0)),
                ui.scope_id().with("nw-prog-scrub"),
                Sense::click_and_drag(),
            )
            .on_hover_cursor(CursorIcon::ResizeHorizontal);
        if (scrub_resp.clicked() || scrub_resp.dragged())
            && let Some(pos) = scrub_resp.interact_pointer_pos()
        {
            let f = ((pos.x - bar.min.x) / bar.width().max(1.0)).clamp(0.0, 1.0);
            self.dock.playhead_frame = (f * DEMO_SEQ_DURATION_S * DEMO_FPS as f32).round() as i64;
        }

        // Row 3: Exact 12 centered Phosphor SVG transport buttons + far-right Plus button
        let buttons = [
            (UiIcon::Marker, "Add Marker (M)"),
            (UiIcon::MarkInBrace, "Mark In (I)"),
            (UiIcon::MarkOutBrace, "Mark Out (O)"),
            (UiIcon::GoToIn, "Go to In"),
            (UiIcon::SkipBack, "Step Back"),
            (
                if self.dock.playing {
                    UiIcon::Pause
                } else {
                    UiIcon::Play
                },
                "Play / Pause (Space)",
            ),
            (UiIcon::SkipForward, "Step Forward"),
            (UiIcon::GoToOut, "Go to Out"),
            (UiIcon::LiftClip, "Lift / Split at Playhead"),
            (UiIcon::ExtractClip, "Extract / Ripple Split"),
            (UiIcon::Camera, "Export Frame"),
            (UiIcon::Repeat, "Loop Playback"),
        ];
        let btn_w = 26.0;
        let start_x = row3.center().x - (buttons.len() as f32 * btn_w) * 0.5;
        for (i, (icon, label)) in buttons.iter().enumerate() {
            let br = Rect::from_min_size(
                pos2(start_x + i as f32 * btn_w, row3.center().y - 11.0),
                Vec2::splat(22.0),
            );
            let resp = ui
                .interact(br, ui.scope_id().with(("nw-prog-tp", i)), Sense::click())
                .on_hover_cursor(CursorIcon::PointingHand)
                .on_hover_text(*label);
            if resp.hovered() {
                ui.painter()
                    .rect_filled(br, CornerRadius::same(3), t.row_selected);
            }
            let active = (i == 5 && self.dock.playing) || (i == 11 && self.demo.loop_playback);
            let col = if active {
                ACCENT_TEXT
            } else if resp.hovered() {
                t.text
            } else {
                t.text_dim
            };
            paint_svg_icon(ctx, ui.painter(), br.shrink(3.5), *icon, col);
            if resp.clicked() {
                match i {
                    0 => {
                        self.dock.markers.push((
                            self.dock.playhead_frame,
                            format!("Marker {}", self.dock.markers.len() + 1),
                        ));
                        self.project_dirty = true;
                    }
                    1 => self.dock.mark_in = Some(self.dock.playhead_frame),
                    2 => self.dock.mark_out = Some(self.dock.playhead_frame),
                    3 => self.dock.playhead_frame = self.dock.mark_in.unwrap_or(0),
                    4 => self.dock.playhead_frame = (self.dock.playhead_frame - 1).max(0),
                    5 => self.dock.playing = !self.dock.playing,
                    6 => self.dock.playhead_frame += 1,
                    7 => {
                        let end = (DEMO_SEQ_DURATION_S * DEMO_FPS as f32) as i64;
                        self.dock.playhead_frame = self.dock.mark_out.unwrap_or(end);
                    }
                    8 | 9 => {
                        if self.demo.split_at_playhead(self.dock.playhead_frame) {
                            self.project_dirty = true;
                        }
                    }
                    10 => self.status = "Frame export queued from Program monitor.".into(),
                    _ => self.demo.loop_playback = !self.demo.loop_playback,
                }
            }
        }
        // Far-right '+' button editor trigger
        let plus_r =
            Rect::from_center_size(pos2(row3.max.x - 16.0, row3.center().y), Vec2::splat(20.0));
        let plus_resp = ui
            .interact(plus_r, ui.scope_id().with("nw-prog-plus"), Sense::click())
            .on_hover_cursor(CursorIcon::PointingHand)
            .on_hover_text("Button Editor");
        if plus_resp.hovered() {
            ui.painter()
                .rect_filled(plus_r, CornerRadius::same(3), t.row_selected);
        }
        paint_svg_icon(
            ctx,
            ui.painter(),
            plus_r.shrink(4.0),
            UiIcon::Plus,
            t.text_dim,
        );
    }

    pub(super) fn render_ref_properties_panel(
        &mut self,
        ui: &mut egui::Ui,
        t: Tokens,
        active: CenterRightTab,
    ) {
        let full = ui.available_rect_before_wrap();
        ui.scope_builder(
            egui::UiBuilder::new().max_rect(full.shrink(10.0)),
            |ui| match active {
                CenterRightTab::Properties => self.render_ext_properties(ui, t),
                CenterRightTab::EssentialGraphics => self.render_ext_essential_graphics(ui, t),
                CenterRightTab::Text => self.render_ext_text_panel(ui, t),
            },
        );
    }
}
