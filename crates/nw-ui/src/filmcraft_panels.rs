//! Panel renderers for the FilmCraft 4-quadrant docked NLE workspace.

use super::{
    Action, WizApp,
    filmcraft_dock::{BottomLeftTab, FocusZone, StudioMode, TimelineTool, TopLeftTab, TopRightTab},
    studio_shell::MediaToolTab,
    theme::{self, Tokens, Tone},
};
use eframe::egui::{
    self, Color32, CornerRadius, FontFamily, FontId, Margin, Rect, RichText, Sense, Stroke, Vec2,
    pos2,
};
use nw_domain::{
    effect_catalog::{self, EffectSummary},
    gpu_accel::STATUS_COMMAND,
};
use serde_json::json;
use std::sync::OnceLock;

fn cached_effects() -> &'static [EffectSummary] {
    static EFFECTS: OnceLock<Vec<EffectSummary>> = OnceLock::new();
    EFFECTS.get_or_init(|| {
        effect_catalog::list(&effect_catalog::ListInput::default())
            .map(|res| res.items)
            .unwrap_or_default()
    })
}

fn timecode_from_frame(frame: i64, fps: i64) -> String {
    let f = frame.max(0);
    let ff = f % fps;
    let total_s = f / fps;
    let ss = total_s % 60;
    let mm = (total_s / 60) % 60;
    let hh = total_s / 3600;
    format!("{hh:02}:{mm:02}:{ss:02}:{ff:02}")
}

impl WizApp {
    pub(super) fn render_top_left_panel(&mut self, ui: &mut egui::Ui, t: Tokens) {
        let pad = egui::Frame::NONE.inner_margin(Margin::same(8));
        pad.show(ui, |ui| match self.dock.top_left {
            TopLeftTab::Source => self.render_source_monitor(ui, t),
            TopLeftTab::EffectControls => self.render_effect_controls_compact(ui, t),
            TopLeftTab::AudioClipMixer => self.render_audio_clip_mixer(ui, t),
            TopLeftTab::Metadata => self.render_metadata_panel(ui, t),
        });
    }

    pub(super) fn render_top_right_panel(&mut self, ui: &mut egui::Ui, t: Tokens) {
        let pad = egui::Frame::NONE.inner_margin(Margin::same(8));
        pad.show(ui, |ui| match self.dock.top_right {
            TopRightTab::Program => self.render_program_monitor(ui, t),
            TopRightTab::Scopes => self.render_scopes_panel(ui, t),
            TopRightTab::Color => self.render_color_grading_panel(ui, t),
            TopRightTab::Reference => self.render_reference_monitor(ui, t),
        });
    }

    pub(super) fn render_bottom_left_panel(&mut self, ui: &mut egui::Ui, t: Tokens) {
        let pad = egui::Frame::NONE.inner_margin(Margin::same(8));
        pad.show(ui, |ui| {
            egui::ScrollArea::vertical()
                .id_salt("fc-bottom-left-scroll")
                .auto_shrink([false, false])
                .show(ui, |ui| match self.dock.bottom_left {
                    BottomLeftTab::Project => self.render_project_bin_panel(ui, t),
                    BottomLeftTab::MediaBrowser => self.render_media_browser_compact(ui, t),
                    BottomLeftTab::Effects => self.render_effects_quick_browser(ui, t),
                    BottomLeftTab::Markers => self.render_markers_compact(ui, t),
                    BottomLeftTab::History => self.render_history_compact(ui, t),
                    BottomLeftTab::Info => self.render_info_panel(ui, t),
                    BottomLeftTab::MediaTools => self.render_media_tools_launcher(ui, t),
                });
        });
    }

    fn render_source_monitor(&mut self, ui: &mut egui::Ui, t: Tokens) {
        let selected_name = self
            .selected_asset()
            .map(|a| a.display_name.clone())
            .unwrap_or_else(|| "No source clip loaded".into());
        let avail_h = (ui.available_height() - 40.0).max(90.0);
        let (rect, _) = ui.allocate_exact_size(
            Vec2::new(ui.available_width().max(120.0), avail_h),
            Sense::hover(),
        );
        ui.painter()
            .rect_filled(rect, CornerRadius::ZERO, t.field_bg);
        ui.painter().rect_stroke(
            rect,
            CornerRadius::ZERO,
            Stroke::new(1.0, t.border_subtle),
            egui::StrokeKind::Inside,
        );
        ui.painter().text(
            rect.center() - Vec2::new(0.0, 8.0),
            egui::Align2::CENTER_CENTER,
            &selected_name,
            FontId::new(12.5, FontFamily::Name("Medium".into())),
            t.text_dim,
        );
        ui.painter().text(
            rect.center() + Vec2::new(0.0, 12.0),
            egui::Align2::CENTER_CENTER,
            "Drop media here or click Import Media… (Ctrl+I)",
            FontId::new(10.5, FontFamily::Proportional),
            t.text_faint,
        );
        ui.add_space(4.0);
        ui.horizontal_wrapped(|ui| {
            theme::numeric_chip(ui, t, "00:00:00:00", 104.0, "Source playhead timecode");
            if ui.small_button("Mark In (I)").clicked() {
                self.status = "Source In point marked.".into();
            }
            if ui.small_button("Mark Out (O)").clicked() {
                self.status = "Source Out point marked.".into();
            }
            if ui
                .add_enabled(
                    self.intake_allowed(ui.ctx()),
                    egui::Button::new("Import…").small(),
                )
                .clicked()
            {
                self.choose_media(ui.ctx());
            }
        });
    }

    fn render_program_monitor(&mut self, ui: &mut egui::Ui, t: Tokens) {
        let avail_h = (ui.available_height() - 40.0).max(90.0);
        let (rect, _) = ui.allocate_exact_size(
            Vec2::new(ui.available_width().max(120.0), avail_h),
            Sense::hover(),
        );
        ui.painter().rect_filled(
            rect,
            CornerRadius::ZERO,
            Color32::from_rgb(0x09, 0x09, 0x0B),
        );
        // Centered 16:9 picture frame inside the Program monitor.
        let inner_w = (rect.width() - 16.0)
            .min((rect.height() - 12.0) * 16.0 / 9.0)
            .max(80.0);
        let inner_h = inner_w * 9.0 / 16.0;
        let frame_rect = Rect::from_center_size(rect.center(), Vec2::new(inner_w, inner_h));
        ui.painter()
            .rect_filled(frame_rect, CornerRadius::ZERO, Color32::BLACK);
        ui.painter().rect_stroke(
            frame_rect,
            CornerRadius::ZERO,
            Stroke::new(1.0, t.border),
            egui::StrokeKind::Inside,
        );
        if self.dock.safe_margins {
            let action = frame_rect.shrink2(frame_rect.size() * 0.05);
            let title = frame_rect.shrink2(frame_rect.size() * 0.10);
            ui.painter().rect_stroke(
                action,
                CornerRadius::ZERO,
                Stroke::new(1.0, t.focus.gamma_multiply(0.55)),
                egui::StrokeKind::Inside,
            );
            ui.painter().rect_stroke(
                title,
                CornerRadius::ZERO,
                Stroke::new(1.0, t.warning.gamma_multiply(0.55)),
                egui::StrokeKind::Inside,
            );
        }
        let proj_title = self.projects.active_project_name().unwrap_or("Sequence 01");
        ui.painter().text(
            frame_rect.center() - Vec2::new(0.0, 8.0),
            egui::Align2::CENTER_CENTER,
            proj_title,
            FontId::new(13.0, FontFamily::Name("SemiBold".into())),
            Color32::from_rgb(0xD1, 0xD1, 0xD1),
        );
        ui.painter().text(
            frame_rect.center() + Vec2::new(0.0, 12.0),
            egui::Align2::CENTER_CENTER,
            "1920×1080 · 30 fps · Program Ready",
            FontId::new(10.5, FontFamily::Monospace),
            Color32::from_rgb(0x88, 0x92, 0xA4),
        );
        ui.add_space(4.0);
        ui.horizontal_wrapped(|ui| {
            let tc = timecode_from_frame(self.dock.playhead_frame, 30);
            theme::numeric_chip(ui, t, &tc, 104.0, "Program timecode (30 fps)");
            if ui
                .small_button("|<")
                .on_hover_text("Step back 1 frame")
                .clicked()
            {
                self.dock.playhead_frame = (self.dock.playhead_frame - 1).max(0);
            }
            let play_lbl = if self.dock.playing { "Pause" } else { "Play" };
            if ui.small_button(play_lbl).clicked() {
                self.dock.playing = !self.dock.playing;
            }
            if ui
                .small_button(">|")
                .on_hover_text("Step forward 1 frame")
                .clicked()
            {
                self.dock.playhead_frame += 1;
            }
            ui.checkbox(&mut self.dock.safe_margins, "Safe");
            let (gpu_lbl, tone) = self.gpu_ui.header_badge();
            theme::status_pill(ui, t, gpu_lbl, tone);
        });
    }

    fn render_effect_controls_compact(&mut self, ui: &mut egui::Ui, t: Tokens) {
        ui.label(
            RichText::new("Motion · Opacity · Time Remapping · Clip FX")
                .size(11.5)
                .color(t.text_dim),
        );
        ui.add_space(4.0);
        ui.horizontal_wrapped(|ui| {
            theme::status_pill(ui, t, "481 FX Ready", Tone::Info);
            if ui.small_button("Browse Effects (Shift+7)").clicked() {
                self.dock.focus_bottom_left(BottomLeftTab::Effects);
            }
            if ui.small_button("Open Legacy Project FX").clicked() {
                self.projects.active = true;
            }
        });
        ui.add_space(6.0);
        egui::Grid::new("fc-ec-grid")
            .num_columns(2)
            .spacing([10.0, 4.0])
            .show(ui, |ui| {
                ui.label(RichText::new("Position").size(11.0).color(t.text_faint));
                theme::numeric_chip(ui, t, "960.0  540.0", 140.0, "Frame center");
                ui.end_row();
                ui.label(RichText::new("Scale").size(11.0).color(t.text_faint));
                theme::numeric_chip(ui, t, "100.0 %", 100.0, "Uniform scale");
                ui.end_row();
                ui.label(RichText::new("Opacity").size(11.0).color(t.text_faint));
                theme::numeric_chip(ui, t, "100.0 %", 100.0, "Layer opacity");
                ui.end_row();
                ui.label(RichText::new("Blend Mode").size(11.0).color(t.text_faint));
                theme::numeric_chip(ui, t, "Normal", 100.0, "Compositing mode");
                ui.end_row();
            });
    }

    fn render_audio_clip_mixer(&mut self, ui: &mut egui::Ui, t: Tokens) {
        ui.label(
            RichText::new("Audio Clip Mixer · EBU R128 Loudness")
                .size(11.5)
                .color(t.text_dim),
        );
        ui.add_space(4.0);
        ui.horizontal_wrapped(|ui| {
            ui.checkbox(&mut self.dock.a1_muted, "Mute A1");
            ui.checkbox(&mut self.dock.a1_solo, "Solo A1");
            if ui.small_button("Open Audio & LUFS Tools").clicked() {
                self.studio_mode = StudioMode::ImportTools;
                self.studio_tool = MediaToolTab::Audio;
                self.projects.active = false;
                self.effects_ui.open = false;
            }
        });
        ui.add_space(6.0);
        theme::numeric_chip(
            ui,
            t,
            "Master: -14.0 LUFS target · Peak -1.0 dBTP",
            280.0,
            "Loudness target",
        );
    }

    fn render_metadata_panel(&mut self, ui: &mut egui::Ui, t: Tokens) {
        ui.label(
            RichText::new("Selected Asset Metadata & Signaling")
                .size(11.5)
                .color(t.text_dim),
        );
        ui.add_space(4.0);
        if let Some(asset) = self.selected_asset() {
            ui.label(RichText::new(&asset.display_name).size(12.0).color(t.text));
            theme::numeric_chip(
                ui,
                t,
                &format!("Size: {} B", asset.identity.bytes),
                220.0,
                "Asset byte size",
            );
            theme::numeric_chip(
                ui,
                t,
                &format!("Streams: {}", asset.probe.streams.len()),
                180.0,
                "Stream count",
            );
        } else {
            ui.label(
                RichText::new("Select an asset in Project or Media Browser to inspect metadata.")
                    .size(11.0)
                    .color(t.text_faint),
            );
        }
    }

    fn render_scopes_panel(&mut self, ui: &mut egui::Ui, t: Tokens) {
        ui.label(
            RichText::new("Video Scopes (Waveform · Vectorscope · Histogram)")
                .size(11.5)
                .color(t.text_dim),
        );
        let (rect, _) = ui.allocate_exact_size(
            Vec2::new(
                ui.available_width().max(120.0),
                (ui.available_height() - 10.0).max(80.0),
            ),
            Sense::hover(),
        );
        ui.painter()
            .rect_filled(rect, CornerRadius::ZERO, t.field_bg);
        // Clean graticule grid matching FilmCraft Lumetri Scopes.
        for step in 1..=4 {
            let y = rect.min.y + rect.height() * (step as f32 / 5.0);
            ui.painter().line_segment(
                [pos2(rect.min.x, y), pos2(rect.max.x, y)],
                Stroke::new(1.0, t.border_subtle),
            );
        }
        ui.painter().text(
            rect.center(),
            egui::Align2::CENTER_CENTER,
            "FFmpeg scopes ready · Load sequence media to sample IRE",
            FontId::new(11.0, FontFamily::Monospace),
            t.text_faint,
        );
    }

    fn render_color_grading_panel(&mut self, ui: &mut egui::Ui, t: Tokens) {
        ui.label(
            RichText::new("Color Grading · LUTs · Curves · Signaling")
                .size(11.5)
                .color(t.text_dim),
        );
        ui.add_space(4.0);
        ui.horizontal_wrapped(|ui| {
            if ui.small_button("Open Curves & Color FX").clicked() {
                self.dock.focus_bottom_left(BottomLeftTab::Effects);
                self.effects_ui.query = "color".into();
            }
            if ui.small_button("Color/SAR Signaling").clicked() {
                self.studio_mode = StudioMode::ImportTools;
                self.studio_tool = MediaToolTab::StreamCleanup;
                self.projects.active = false;
                self.effects_ui.open = false;
            }
        });
    }

    fn render_reference_monitor(&mut self, ui: &mut egui::Ui, t: Tokens) {
        ui.label(
            RichText::new("Reference Monitor · Side-by-Side Comparison")
                .size(11.5)
                .color(t.text_dim),
        );
        let (rect, _) = ui.allocate_exact_size(
            Vec2::new(
                ui.available_width().max(120.0),
                (ui.available_height() - 10.0).max(80.0),
            ),
            Sense::hover(),
        );
        ui.painter()
            .rect_filled(rect, CornerRadius::ZERO, t.field_bg);
        ui.painter().text(
            rect.center(),
            egui::Align2::CENTER_CENTER,
            "Use Probe & Reports to run PSNR / SSIM / VMAF comparisons",
            FontId::new(11.0, FontFamily::Proportional),
            t.text_faint,
        );
    }

    fn render_project_bin_panel(&mut self, ui: &mut egui::Ui, t: Tokens) {
        ui.horizontal_wrapped(|ui| {
            let idle = self.request_idle();
            if theme::primary_button(ui, t, idle, "Import…").clicked() {
                self.choose_media(ui.ctx());
            }
            if ui
                .add_enabled(idle, egui::Button::new("Projects Manager").small())
                .clicked()
            {
                self.projects.active = true;
                self.effects_ui.open = false;
            }
            theme::status_pill(
                ui,
                t,
                &format!("{} assets", self.assets.len()),
                Tone::Neutral,
            );
        });
        ui.add_space(4.0);
        if self.assets.is_empty() {
            ui.label(
                RichText::new(
                    "Project Bin is ready. Import video/audio files or drop them onto the window.",
                )
                .size(11.0)
                .color(t.text_faint),
            );
            return;
        }
        let mut clicked = None;
        for asset in &self.assets {
            let sel = self.selected.as_deref() == Some(asset.id.as_str());
            if ui
                .selectable_label(sel, format!("{}  ({} B)", asset.display_name, asset.bytes))
                .clicked()
            {
                clicked = Some(asset.id.clone());
            }
        }
        if let Some(id) = clicked {
            self.selected = Some(id);
        }
    }

    fn render_media_browser_compact(&mut self, ui: &mut egui::Ui, t: Tokens) {
        ui.label(
            RichText::new("Local Intake & Batch Folders")
                .size(11.5)
                .color(t.text_dim),
        );
        ui.add_space(4.0);
        self.folder_controls(ui);
    }

    fn render_effects_quick_browser(&mut self, ui: &mut egui::Ui, t: Tokens) {
        let total = effect_catalog::counts().total;
        ui.horizontal(|ui| {
            ui.label(
                RichText::new(format!("Effects ({total})"))
                    .size(11.5)
                    .color(t.text_dim),
            );
            let w = (ui.available_width() - 12.0).max(100.0);
            ui.add(
                egui::TextEdit::singleline(&mut self.effects_ui.query)
                    .hint_text("Search effects…")
                    .desired_width(w),
            );
        });
        ui.add_space(4.0);
        if ui.small_button("Open Full 481 Effect Catalog").clicked() {
            self.effects_ui.open = true;
            self.projects.active = false;
        }
        ui.add_space(4.0);
        let needle = self.effects_ui.query.trim().to_ascii_lowercase();
        let all = cached_effects();
        let mut shown = 0usize;
        for fx in all.iter() {
            if !needle.is_empty()
                && !fx.label.to_ascii_lowercase().contains(&needle)
                && !fx.ffmpeg_filters.to_ascii_lowercase().contains(&needle)
                && !fx.category.to_ascii_lowercase().contains(&needle)
            {
                continue;
            }
            ui.horizontal(|ui| {
                theme::status_pill(ui, t, fx.domain.as_str(), Tone::Info);
                ui.label(RichText::new(&fx.label).size(11.5).color(t.text));
            });
            shown += 1;
            if shown >= 18 {
                break;
            }
        }
    }

    fn render_markers_compact(&mut self, ui: &mut egui::Ui, t: Tokens) {
        ui.label(
            RichText::new("Sequence & Clip Markers")
                .size(11.5)
                .color(t.text_dim),
        );
        ui.label(
            RichText::new("Press M to add markers or open Projects Manager to export CSV.")
                .size(11.0)
                .color(t.text_faint),
        );
    }

    fn render_history_compact(&mut self, ui: &mut egui::Ui, t: Tokens) {
        ui.label(
            RichText::new("Edit History & Undo Stack")
                .size(11.5)
                .color(t.text_dim),
        );
        ui.label(
            RichText::new(format!(
                "{} job(s) recorded in current session.",
                self.jobs.len()
            ))
            .size(11.0)
            .color(t.text_faint),
        );
    }

    fn render_info_panel(&mut self, ui: &mut egui::Ui, t: Tokens) {
        ui.label(
            RichText::new("System & Engine Info")
                .size(11.5)
                .color(t.text_dim),
        );
        theme::numeric_chip(
            ui,
            t,
            concat!("Numera Wiz v", env!("CARGO_PKG_VERSION")),
            220.0,
            "Application version",
        );
        theme::numeric_chip(
            ui,
            t,
            "FFmpeg 9.1 · 559 cmds · 481 fx",
            240.0,
            "Engine surface",
        );
        if ui.small_button("Probe GPUs").clicked() {
            self.query(
                STATUS_COMMAND,
                json!({"probe": true}),
                Action::GpuStatus,
                ui.ctx(),
            );
        }
    }

    fn render_media_tools_launcher(&mut self, ui: &mut egui::Ui, t: Tokens) {
        ui.label(
            RichText::new("FFmWiz F01–F15 & MuxCls Direct Tools")
                .size(11.5)
                .color(t.text_dim),
        );
        ui.add_space(4.0);
        for tab in MediaToolTab::ALL {
            if ui
                .small_button(tab.title())
                .on_hover_text(tab.summary())
                .clicked()
            {
                self.studio_mode = StudioMode::ImportTools;
                self.studio_tool = tab;
                self.projects.active = false;
                self.effects_ui.open = false;
            }
        }
    }

    pub(super) fn render_timeline_zone(&mut self, ui: &mut egui::Ui, t: Tokens) {
        // Timeline top toolbar strip.
        egui::Frame::NONE
            .fill(t.header_bg)
            .stroke(Stroke::new(1.0, t.border_subtle))
            .inner_margin(Margin::symmetric(8, 3))
            .show(ui, |ui| {
                ui.horizontal_wrapped(|ui| {
                    ui.label(
                        RichText::new("Timeline · Sequence 01")
                            .size(11.5)
                            .family(FontFamily::Name("SemiBold".into()))
                            .color(t.text),
                    );
                    ui.separator();
                    ui.checkbox(&mut self.dock.snap_enabled, "Snap");
                    ui.checkbox(&mut self.dock.linked_av, "Link A/V");
                    ui.separator();
                    ui.label(RichText::new("Zoom").size(10.5).color(t.text_faint));
                    ui.add(
                        egui::Slider::new(&mut self.dock.timeline_zoom, 0.25..=4.0)
                            .show_value(false),
                    );
                    theme::numeric_chip(
                        ui,
                        t,
                        &format!("{:.0}%", self.dock.timeline_zoom * 100.0),
                        56.0,
                        "Timeline zoom",
                    );
                });
            });

        let body_rect = ui.available_rect_before_wrap();
        let tool_w = 34.0;
        let meter_w = 30.0;
        let main_w = (body_rect.width() - tool_w - meter_w - 4.0).max(160.0);

        // Vertical FilmCraft Tool Strip.
        let tool_rect = Rect::from_min_size(body_rect.min, Vec2::new(tool_w, body_rect.height()));
        let mut tool_ui = ui.new_child(egui::UiBuilder::new().max_rect(tool_rect));
        egui::Frame::NONE
            .fill(t.header_bg)
            .stroke(Stroke::new(1.0, t.border_subtle))
            .inner_margin(Margin::same(3))
            .show(&mut tool_ui, |ui| {
                for tool in TimelineTool::ALL {
                    let active = self.dock.tool == tool;
                    let resp = ui.add_sized(
                        Vec2::new(26.0, 22.0),
                        egui::Button::new(
                            RichText::new(tool.glyph()).size(10.5).color(if active {
                                t.on_accent
                            } else {
                                t.text_dim
                            }),
                        )
                        .fill(if active {
                            t.accent
                        } else {
                            Color32::TRANSPARENT
                        })
                        .corner_radius(CornerRadius::same(2)),
                    );
                    if resp.on_hover_text(tool.label()).clicked() {
                        self.dock.tool = tool;
                        self.dock.focused = FocusZone::Timeline;
                    }
                }
            });

        // Multi-Track Ruler + V1/V2/A1/A2 Lanes.
        let tracks_rect = Rect::from_min_size(
            pos2(tool_rect.max.x + 2.0, body_rect.min.y),
            Vec2::new(main_w, body_rect.height()),
        );
        let tr_ui = ui.new_child(egui::UiBuilder::new().max_rect(tracks_rect));
        let p = tr_ui.painter();
        p.rect_filled(tracks_rect, CornerRadius::ZERO, t.field_bg);
        let header_w = 96.0;
        let ruler_h = 22.0;
        p.rect_filled(
            Rect::from_min_size(tracks_rect.min, Vec2::new(tracks_rect.width(), ruler_h)),
            CornerRadius::ZERO,
            t.header_bg,
        );
        for sec in 0..=16 {
            let x = tracks_rect.min.x + header_w + (sec as f32) * 44.0 * self.dock.timeline_zoom;
            if x > tracks_rect.max.x - 4.0 {
                break;
            }
            p.line_segment(
                [
                    pos2(x, tracks_rect.min.y + 12.0),
                    pos2(x, tracks_rect.min.y + ruler_h),
                ],
                Stroke::new(1.0, t.control_edge),
            );
            p.text(
                pos2(x + 3.0, tracks_rect.min.y + 10.0),
                egui::Align2::LEFT_CENTER,
                format!("00:{sec:02}"),
                FontId::new(9.5, FontFamily::Monospace),
                t.text_faint,
            );
        }
        let lanes = [
            ("V2", t.row_alt),
            ("V1", t.panel_bg),
            ("A1", t.panel_bg),
            ("A2", t.row_alt),
        ];
        let lane_h = ((tracks_rect.height() - ruler_h) / lanes.len() as f32).max(26.0);
        for (idx, (name, bg)) in lanes.iter().enumerate() {
            let y = tracks_rect.min.y + ruler_h + idx as f32 * lane_h;
            let lane_rect = Rect::from_min_size(
                pos2(tracks_rect.min.x + header_w, y),
                Vec2::new((tracks_rect.width() - header_w).max(40.0), lane_h),
            );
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
            p.text(
                pos2(hdr_rect.min.x + 10.0, hdr_rect.center().y),
                egui::Align2::LEFT_CENTER,
                *name,
                FontId::new(11.0, FontFamily::Name("SemiBold".into())),
                t.text_dim,
            );
            if idx == 1 && !self.assets.is_empty() {
                let clip_w = (220.0 * self.dock.timeline_zoom)
                    .min(lane_rect.width() - 8.0)
                    .max(40.0);
                let clip_rect = Rect::from_min_size(
                    pos2(lane_rect.min.x + 4.0, lane_rect.min.y + 3.0),
                    Vec2::new(clip_w, lane_h - 6.0),
                );
                p.rect_filled(clip_rect, CornerRadius::same(2), t.accent_soft);
                p.rect_stroke(
                    clip_rect,
                    CornerRadius::same(2),
                    Stroke::new(1.0, t.accent),
                    egui::StrokeKind::Inside,
                );
                p.text(
                    pos2(clip_rect.min.x + 6.0, clip_rect.center().y),
                    egui::Align2::LEFT_CENTER,
                    &self.assets[0].display_name,
                    FontId::new(10.5, FontFamily::Proportional),
                    t.text,
                );
            }
        }
        // Playhead line + interactive scrub (click or drag across ruler/lanes).
        let scrub_rect = Rect::from_min_max(
            pos2(tracks_rect.min.x + header_w, tracks_rect.min.y),
            tracks_rect.max,
        );
        let scrub_resp = ui.interact(
            scrub_rect,
            egui::Id::unique("fc-timeline-scrub"),
            Sense::click_and_drag(),
        );
        if (scrub_resp.clicked() || scrub_resp.dragged())
            && let Some(pos) = scrub_resp.interact_pointer_pos()
        {
            let px = (pos.x - (tracks_rect.min.x + header_w)).max(0.0);
            let secs = px / (44.0 * self.dock.timeline_zoom).max(1.0);
            self.dock.playhead_frame = (secs * 30.0).round() as i64;
            self.dock.focused = FocusZone::Timeline;
        }
        if self.dock.playing {
            self.dock.playhead_frame = (self.dock.playhead_frame + 1) % (30 * 16);
            ui.ctx()
                .request_repaint_after(std::time::Duration::from_millis(33));
        }
        let ph_x = (tracks_rect.min.x
            + header_w
            + (self.dock.playhead_frame as f32 / 30.0) * 44.0 * self.dock.timeline_zoom)
            .clamp(tracks_rect.min.x + header_w, tracks_rect.max.x - 2.0);
        ui.painter().line_segment(
            [pos2(ph_x, tracks_rect.min.y), pos2(ph_x, tracks_rect.max.y)],
            Stroke::new(1.5, t.accent_hover),
        );

        // Stereo Audio Meters (right edge).
        let meter_rect = Rect::from_min_size(
            pos2(tracks_rect.max.x + 2.0, body_rect.min.y),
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
        for ch in 0..2 {
            let bx = meter_rect.min.x + 6.0 + ch as f32 * 10.0;
            let bar_bg = Rect::from_min_size(
                pos2(bx, meter_rect.min.y + 8.0),
                Vec2::new(6.0, (meter_rect.height() - 16.0).max(20.0)),
            );
            mp.rect_filled(bar_bg, CornerRadius::ZERO, t.header_bg);
        }
    }
}
