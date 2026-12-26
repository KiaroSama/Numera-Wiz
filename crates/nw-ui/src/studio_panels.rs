//! Panel renderers for the Numera Wiz 4-quadrant docked NLE workspace.

use super::{
    Action, WizApp,
    icons::{self, TransportIcon},
    studio_dock::{BottomLeftTab, StudioMode, TopLeftTab, TopRightTab},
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
                .id_salt("nw-bottom-left-scroll")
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
        self.guides.paint_and_interact(
            ui,
            rect,
            t,
            self.prefs.show_rulers,
            self.prefs.snap_to_guides,
            "source-monitor",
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
            if ui
                .add_enabled(
                    self.intake_allowed(ui.ctx()),
                    egui::Button::new("Import…").small(),
                )
                .clicked()
            {
                self.choose_media(ui.ctx());
            }
            if ui.small_button("Mark In (I)").clicked() {
                self.project_dirty = true;
                self.status = "Source In point marked.".into();
            }
            if ui.small_button("Mark Out (O)").clicked() {
                self.project_dirty = true;
                self.status = "Source Out point marked.".into();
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
        self.guides.paint_and_interact(
            ui,
            frame_rect,
            t,
            self.prefs.show_rulers,
            self.prefs.snap_to_guides,
            "program-monitor",
        );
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
            theme::numeric_chip(ui, t, &tc, 108.0, "Program timecode (30 fps)");
            let mut transport_btn = |icon: TransportIcon, tip: &str, active: bool| -> bool {
                let (btn_r, resp) = ui.allocate_exact_size(Vec2::new(26.0, 22.0), Sense::click());
                let fill = if active {
                    t.accent_soft
                } else if resp.hovered() {
                    t.row_selected
                } else {
                    t.elevated_bg
                };
                let stroke = if active { t.focus } else { t.border_subtle };
                let fg = if active { t.focus } else { t.text };
                ui.painter().rect(
                    btn_r,
                    CornerRadius::same(3),
                    fill,
                    Stroke::new(1.0, stroke),
                    egui::StrokeKind::Inside,
                );
                icons::paint_transport_icon(ui.painter(), btn_r, icon, fg);
                resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, tip));
                resp.on_hover_text(tip).clicked()
            };
            if transport_btn(TransportIcon::First, "Go to start (Home)", false) {
                self.dock.playhead_frame = 0;
            }
            if transport_btn(TransportIcon::StepBack, "Step back 1 frame (Left)", false) {
                self.dock.playhead_frame = (self.dock.playhead_frame - 1).max(0);
            }
            let play_icon = if self.dock.playing {
                TransportIcon::Pause
            } else {
                TransportIcon::Play
            };
            let play_tip = if self.dock.playing {
                "Pause playback (Space)"
            } else {
                "Play sequence (Space)"
            };
            if transport_btn(play_icon, play_tip, self.dock.playing) {
                self.dock.playing = !self.dock.playing;
            }
            if transport_btn(
                TransportIcon::StepForward,
                "Step forward 1 frame (Right)",
                false,
            ) {
                self.dock.playhead_frame += 1;
            }
            if transport_btn(TransportIcon::Last, "Go to end (End)", false) {
                self.dock.playhead_frame = 30 * 6;
            }
            if transport_btn(TransportIcon::MarkIn, "Mark In (I)", false) {
                self.project_dirty = true;
                self.status = format!("Sequence In marked at frame {}.", self.dock.playhead_frame);
            }
            if transport_btn(TransportIcon::MarkOut, "Mark Out (O)", false) {
                self.project_dirty = true;
                self.status = format!("Sequence Out marked at frame {}.", self.dock.playhead_frame);
            }
            if transport_btn(
                TransportIcon::SafeMargins,
                "Toggle safe margins overlay",
                self.dock.safe_margins,
            ) {
                self.dock.safe_margins = !self.dock.safe_margins;
            }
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
        egui::Grid::new("nw-ec-grid")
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
        // Clean graticule grid for Video Scopes.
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
            &format!(
                "FFmpeg 9.1 · {} cmds · {} fx",
                nw_domain::commands::active_registry().len(),
                nw_domain::effect_catalog::counts().total
            ),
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
}
