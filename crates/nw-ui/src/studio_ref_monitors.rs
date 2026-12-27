//! Top-row panels for the reference Editing workspace: Source monitor, Program monitor
//! (with 3-row vector transport/scrub controls), and Properties / Essential Graphics / Text inspector.

use super::{
    WizApp,
    demo_project::{DEMO_FPS, DEMO_MARKERS, DEMO_SEQ_DURATION_S, SourceItem, format_timecode_24},
    icons::{self, TransportIcon},
    icons_tools,
    studio_ref_edit::{CenterRightTab, panel_bg, well_bg},
    theme::Tokens,
};
use eframe::egui::{
    self, Color32, CornerRadius, CursorIcon, FontFamily, FontId, Rect, RichText, Sense, Stroke,
    StrokeKind, Vec2, pos2,
};

impl WizApp {
    pub(super) fn render_ref_source_panel(&mut self, ui: &mut egui::Ui, t: Tokens, dark: bool) {
        let full = ui.available_rect_before_wrap();
        ui.painter()
            .rect_filled(full, CornerRadius::ZERO, well_bg(dark));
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
        let ctrl_h = 74.0;
        let canvas = Rect::from_min_max(
            full.min,
            pos2(full.max.x, (full.max.y - ctrl_h).max(full.min.y + 80.0)),
        );
        ui.painter()
            .rect_filled(canvas, CornerRadius::ZERO, panel_bg(dark));

        let pad = canvas.shrink2(Vec2::new(8.0, 8.0));
        let fw = pad.width().min(pad.height() * 16.0 / 9.0).max(60.0);
        let fh = fw * 9.0 / 16.0;
        let frame_rect = Rect::from_center_size(pad.center(), Vec2::new(fw, fh));
        let tex = self
            .demo
            .ensure_program_texture(ctx, self.dock.playhead_frame);
        ui.painter().image(
            tex.id(),
            frame_rect,
            Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)),
            Color32::WHITE,
        );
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

        let row1 = Rect::from_min_size(ctrl_rect.min, Vec2::new(ctrl_rect.width(), 24.0));
        let row2 = Rect::from_min_size(
            pos2(ctrl_rect.min.x, row1.max.y),
            Vec2::new(ctrl_rect.width(), 20.0),
        );
        let row3 = Rect::from_min_size(
            pos2(ctrl_rect.min.x, row2.max.y),
            Vec2::new(ctrl_rect.width(), 30.0),
        );

        ui.scope_builder(
            egui::UiBuilder::new().max_rect(row1.shrink2(Vec2::new(10.0, 2.0))),
            |ui| {
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new(format_timecode_24(self.dock.playhead_frame))
                            .size(13.5)
                            .family(FontFamily::Monospace)
                            .color(Color32::from_rgb(63, 148, 240)),
                    );
                    egui::ComboBox::from_id_salt("nw-prog-zoom")
                        .selected_text(RichText::new(self.demo.program_zoom).size(11.5))
                        .width(56.0)
                        .show_ui(ui, |ui| {
                            for z in ["Fit", "25%", "50%", "100%", "200%"] {
                                ui.selectable_value(&mut self.demo.program_zoom, z, z);
                            }
                        });
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        let dur_frames = (DEMO_SEQ_DURATION_S * DEMO_FPS as f32) as i64;
                        ui.label(
                            RichText::new(format_timecode_24(dur_frames))
                                .size(12.0)
                                .family(FontFamily::Monospace)
                                .color(t.text),
                        );
                        egui::ComboBox::from_id_salt("nw-prog-res")
                            .selected_text(RichText::new(self.demo.program_res).size(11.5))
                            .width(52.0)
                            .show_ui(ui, |ui| {
                                for res in ["Full", "1/2", "1/4"] {
                                    ui.selectable_value(&mut self.demo.program_res, res, res);
                                }
                            });
                    });
                });
            },
        );

        // Row 2: Scrub ruler with colored markers
        let bar = Rect::from_min_max(
            pos2(row2.min.x + 12.0, row2.center().y - 3.0),
            pos2(row2.max.x - 26.0, row2.center().y + 3.0),
        );
        ui.painter()
            .rect_filled(bar, CornerRadius::same(2), Color32::from_rgb(56, 56, 62));
        for m in DEMO_MARKERS {
            let mx = bar.min.x + (m.time_s / DEMO_SEQ_DURATION_S).clamp(0.0, 1.0) * bar.width();
            let mr = Rect::from_center_size(pos2(mx, bar.min.y - 4.0), Vec2::new(5.0, 7.0));
            ui.painter().rect_filled(mr, CornerRadius::same(1), m.color);
            let _ = ui
                .interact(
                    mr.expand(2.0),
                    ui.scope_id().with(("prog-mk", m.label)),
                    Sense::hover(),
                )
                .on_hover_text(m.label);
        }
        let frac = (self.dock.playhead_frame as f32 / (DEMO_SEQ_DURATION_S * DEMO_FPS as f32))
            .clamp(0.0, 1.0);
        let px = bar.min.x + frac * bar.width();
        ui.painter().line_segment(
            [pos2(px, bar.min.y - 5.0), pos2(px, bar.max.y + 5.0)],
            Stroke::new(1.5, Color32::from_rgb(63, 148, 240)),
        );
        ui.painter().circle_stroke(
            pos2(bar.min.x, bar.center().y),
            4.0,
            Stroke::new(1.2, t.text_dim),
        );
        ui.painter().circle_stroke(
            pos2(bar.max.x, bar.center().y),
            4.0,
            Stroke::new(1.2, t.text_dim),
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

        // Row 3: Centered crisp vector transport strip (zero tofu boxes)
        let labels = [
            "Safe Margins",
            "Mark In",
            "Mark Out",
            "Go to In",
            "Step Back",
            "Play / Pause",
            "Step Forward",
            "Split",
            "Export Frame",
            "Loop Playback",
        ];
        let btn_w = 26.0;
        let start_x = row3.center().x - (labels.len() as f32 * btn_w) * 0.5;
        for (i, label) in labels.iter().enumerate() {
            let br = Rect::from_min_size(
                pos2(start_x + i as f32 * btn_w, row3.min.y + 3.0),
                Vec2::new(22.0, 22.0),
            );
            let resp = ui
                .interact(br, ui.scope_id().with(("nw-prog-tp", i)), Sense::click())
                .on_hover_cursor(CursorIcon::PointingHand)
                .on_hover_text(*label);
            if resp.hovered() {
                ui.painter()
                    .rect_filled(br, CornerRadius::same(3), t.row_selected);
            }
            let active = (i == 0 && self.demo.safe_margins)
                || (i == 5 && self.dock.playing)
                || (i == 9 && self.demo.loop_playback);
            let col = if active {
                Color32::from_rgb(63, 148, 240)
            } else {
                t.text_dim
            };
            match i {
                0 => icons::paint_transport_icon(ui.painter(), br, TransportIcon::SafeMargins, col),
                1 => icons::paint_transport_icon(ui.painter(), br, TransportIcon::MarkIn, col),
                2 => icons::paint_transport_icon(ui.painter(), br, TransportIcon::MarkOut, col),
                3 => icons::paint_transport_icon(ui.painter(), br, TransportIcon::First, col),
                4 => icons::paint_transport_icon(ui.painter(), br, TransportIcon::StepBack, col),
                5 => icons::paint_transport_icon(
                    ui.painter(),
                    br,
                    if self.dock.playing {
                        TransportIcon::Pause
                    } else {
                        TransportIcon::Play
                    },
                    col,
                ),
                6 => icons::paint_transport_icon(ui.painter(), br, TransportIcon::StepForward, col),
                7 => icons_tools::paint_tool_glyph(
                    ui.painter(),
                    br.shrink(3.0),
                    icons_tools::ToolId::Razor,
                    col,
                    false,
                ),
                8 => icons_tools::paint_camera_icon(ui.painter(), br, col),
                _ => icons_tools::paint_loop_icon(ui.painter(), br, col),
            }
            if resp.clicked() {
                match i {
                    0 => self.demo.safe_margins = !self.demo.safe_margins,
                    1 => self.dock.mark_in = Some(self.dock.playhead_frame),
                    2 => self.dock.mark_out = Some(self.dock.playhead_frame),
                    3 => self.dock.playhead_frame = self.dock.mark_in.unwrap_or(0),
                    4 => self.dock.playhead_frame = (self.dock.playhead_frame - 1).max(0),
                    5 => self.dock.playing = !self.dock.playing,
                    6 => self.dock.playhead_frame += 1,
                    7 => {
                        if self.demo.split_at_playhead(self.dock.playhead_frame) {
                            self.project_dirty = true;
                        }
                    }
                    8 => self.status = "Frame export queued from Program monitor.".into(),
                    _ => self.demo.loop_playback = !self.demo.loop_playback,
                }
            }
        }
    }

    pub(super) fn render_ref_properties_panel(
        &mut self,
        ui: &mut egui::Ui,
        t: Tokens,
        active: CenterRightTab,
    ) {
        let full = ui.available_rect_before_wrap();
        if active != CenterRightTab::Properties {
            ui.scope_builder(egui::UiBuilder::new().max_rect(full.shrink(12.0)), |ui| {
                ui.label(
                    RichText::new(match active {
                        CenterRightTab::EssentialGraphics => {
                            "Essential Graphics — Title & Shape Layers"
                        }
                        CenterRightTab::Text => "Text — Captions & Transcript",
                        CenterRightTab::Properties => "",
                    })
                    .size(12.0)
                    .color(t.text_dim),
                );
            });
            return;
        }
        if let Some(clip) = self.demo.selected_clip().copied() {
            ui.scope_builder(egui::UiBuilder::new().max_rect(full.shrink(12.0)), |ui| {
                ui.label(
                    RichText::new(clip.name)
                        .size(12.5)
                        .family(FontFamily::Name("SemiBold".into()))
                        .color(t.text),
                );
                ui.add_space(6.0);
                ui.label(
                    RichText::new(format!("Start: {:.2} s", clip.start_s))
                        .size(12.0)
                        .color(t.text_dim),
                );
                ui.label(
                    RichText::new(format!("Duration: {:.2} s", clip.duration_s))
                        .size(12.0)
                        .color(t.text_dim),
                );
                ui.label(
                    RichText::new(format!("Source In: {:.2} s", clip.source_in_s))
                        .size(12.0)
                        .color(t.text_dim),
                );
                ui.add_space(8.0);
                if ui
                    .button("Clear Selection")
                    .on_hover_cursor(CursorIcon::PointingHand)
                    .clicked()
                {
                    self.demo.selected_clip_id = None;
                }
            });
        } else {
            ui.painter().text(
                full.center(),
                egui::Align2::CENTER_CENTER,
                "Select a clip to see its properties",
                FontId::new(12.0, FontFamily::Proportional),
                t.text_faint,
            );
        }
    }
}
