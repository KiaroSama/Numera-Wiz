//! Numera Wiz Studio navigation chrome, workspace tabs, and tool rail.

use super::{
    Action, WizApp,
    icons::{self, ChromeIcon},
    studio_dock::{StudioMode, WorkspacePreset},
    theme::{self, ThemeKind, Tokens, Tone},
};
use eframe::egui::{
    self, Color32, CornerRadius, CursorIcon, FontFamily, FontId, Role, Sense, Stroke, Vec2,
    WidgetInfo,
};
use serde_json::json;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) enum MediaToolTab {
    #[default]
    StreamCleanup,
    QuickTools,
    ProbeAndReports,
    CutAndJoin,
    Audio,
    VideoAndEncode,
    SubtitlesAndCovers,
    System,
}

impl MediaToolTab {
    pub(super) const ALL: [Self; 8] = [
        Self::StreamCleanup,
        Self::QuickTools,
        Self::ProbeAndReports,
        Self::CutAndJoin,
        Self::Audio,
        Self::VideoAndEncode,
        Self::SubtitlesAndCovers,
        Self::System,
    ];

    pub(super) fn title(self) -> &'static str {
        match self {
            Self::StreamCleanup => "Stream Cleanup",
            Self::QuickTools => "Quick Tools",
            Self::ProbeAndReports => "Probe & Reports",
            Self::CutAndJoin => "Cut & Join",
            Self::Audio => "Audio & Loudness",
            Self::VideoAndEncode => "Encode & Retime",
            Self::SubtitlesAndCovers => "Subtitles & Covers",
            Self::System => "Engine & Import",
        }
    }

    pub(super) fn summary(self) -> &'static str {
        match self {
            Self::StreamCleanup => "Track rules, tags, dispositions & chapters",
            Self::QuickTools => "GIF/Boomerang, PiP/Grid, Split, Look & Smart Remux",
            Self::ProbeAndReports => "Inventory, ALE, metrics & stream checks",
            Self::CutAndJoin => "Packet cut, join & track append",
            Self::Audio => "Volume, LUFS loudness & audio edits",
            Self::VideoAndEncode => "H.264/HEVC/AV1/VP9, retime & scenes",
            Self::SubtitlesAndCovers => "Burn captions, cover art & contact sheets",
            Self::System => "Hardware probe, codecs & config import",
        }
    }

    #[cfg(test)]
    pub(super) fn requires_asset(self) -> bool {
        !matches!(
            self,
            Self::System | Self::ProbeAndReports | Self::QuickTools
        )
    }
}

impl WizApp {
    pub(super) fn current_tokens(&self) -> Tokens {
        self.cached_tokens
    }

    pub(super) fn sync_native_window_chrome(&mut self, ctx: &egui::Context) {
        let is_dark = self.prefs.palette.is_dark();
        let tokens = self.cached_tokens;
        if self.last_viewport_dark != Some(is_dark) {
            ctx.send_viewport_cmd(egui::ViewportCommand::SetTheme(if is_dark {
                egui::SystemTheme::Dark
            } else {
                egui::SystemTheme::Light
            }));
            self.last_viewport_dark = Some(is_dark);
        }
        if let Some(cb) = &self.titlebar_cb {
            cb(
                is_dark,
                [
                    tokens.header_bg.r(),
                    tokens.header_bg.g(),
                    tokens.header_bg.b(),
                ],
                [tokens.text.r(), tokens.text.g(), tokens.text.b()],
            );
        }
    }

    pub(super) fn apply_preferences_visuals_only(&mut self, ctx: &egui::Context) {
        self.prefs.clamp();
        let prev_kind = self.theme_kind;
        let tokens = theme::apply_preferences(ctx, &self.prefs);
        self.theme_kind = tokens.kind;
        self.cached_tokens = tokens;
        self.theme_sweep.reduced_motion = self.prefs.reduced_motion || !self.prefs.glimm_sweep;
        if ctx.cumulative_pass_nr() >= 2 {
            self.sync_native_window_chrome(ctx);
        } else {
            self.titlebar_sync_pending = true;
        }
        if prev_kind != tokens.kind {
            self.theme_sweep.trigger(prev_kind, tokens.kind);
        }
        ctx.request_repaint();
    }

    pub(super) fn apply_preferences(&mut self, ctx: &egui::Context) {
        self.apply_preferences_visuals_only(ctx);
        self.prefs_save_pending = true;
    }

    pub(super) fn switch_theme(&mut self, kind: ThemeKind, ctx: &egui::Context) {
        let palette = match kind {
            ThemeKind::Dark => nw_domain::preferences::StudioPalette::Obsidian,
            ThemeKind::Medium => nw_domain::preferences::StudioPalette::Graphite,
            ThemeKind::Light => nw_domain::preferences::StudioPalette::Daylight,
        };
        if self.prefs.palette == palette && self.theme_kind == kind {
            return;
        }
        self.prefs.palette = palette;
        self.apply_preferences(ctx);
    }

    pub(super) fn toggle_theme(&mut self, ctx: &egui::Context) {
        let next = if self.prefs.palette.is_dark() {
            ThemeKind::Light
        } else {
            ThemeKind::Dark
        };
        self.switch_theme(next, ctx);
    }

    pub(super) fn open_edit_mode(&mut self, _ctx: &egui::Context) {
        self.studio_mode = StudioMode::Edit;
        self.command_workspace.open = false;
        self.projects.active = false;
        self.effects_ui.open = false;
    }

    pub(super) fn apply_workspace(&mut self, preset: WorkspacePreset, ctx: &egui::Context) {
        self.open_edit_mode(ctx);
        self.dock.apply_preset(preset);
        self.status = format!("Workspace: {}", preset.label());
    }

    pub(super) fn studio_logo_handle(&mut self, ctx: &egui::Context) -> egui::TextureHandle {
        if let Some(handle) = &self.logo_texture {
            return handle.clone();
        }
        let png = include_bytes!("../../../assets/branding/numera-wiz-256.png");
        let image = decode_logo_rgba(png).unwrap_or_else(|| {
            egui::ColorImage::filled([32, 32], Color32::from_rgb(0x2F, 0x6B, 0xDF))
        });
        let handle = ctx.load_texture("numera-wiz-logo", image, egui::TextureOptions::LINEAR);
        self.logo_texture = Some(handle.clone());
        handle
    }

    pub(super) fn studio_header(&mut self, ui: &mut egui::Ui) {
        let t = self.current_tokens();
        let _ = self.studio_logo_handle(ui.ctx());
        self.menu_bar(ui);
        egui::Panel::top("navigation")
            .exact_size(t.header_h)
            .frame(theme::toolbar_frame(t))
            .show(ui, |ui| {
                ui.horizontal_centered(|ui| {
                    let switch_ok = self.workspace_switch_allowed();
                    let cmd_open = self.command_workspace.open;
                    let import_active = !cmd_open
                        && self.studio_mode == StudioMode::ImportTools
                        && !self.projects.active
                        && !self.effects_ui.open;
                    let edit_active = !cmd_open
                        && self.studio_mode == StudioMode::Edit
                        && !self.effects_ui.open;
                    let export_active = !cmd_open
                        && self.studio_mode == StudioMode::Export
                        && !self.projects.active
                        && !self.effects_ui.open;
                    let effects_active = !cmd_open && self.effects_ui.open;

                    if theme::nav_pill(
                        ui,
                        t,
                        import_active,
                        switch_ok || import_active || cmd_open,
                        "Import & Tools",
                    ) {
                        if cmd_open && self.can_close_commands() {
                            self.close_commands(ui.ctx());
                        }
                        if self.projects.active && self.request_idle() {
                            self.leave_projects(ui.ctx());
                        }
                        self.studio_mode = StudioMode::ImportTools;
                        self.effects_ui.open = false;
                    }
                    if theme::nav_pill(
                        ui,
                        t,
                        edit_active,
                        switch_ok || edit_active || cmd_open,
                        "Edit",
                    ) {
                        if cmd_open && self.can_close_commands() {
                            self.close_commands(ui.ctx());
                        }
                        self.open_edit_mode(ui.ctx());
                    }
                    if theme::nav_pill(
                        ui,
                        t,
                        export_active,
                        switch_ok || export_active || cmd_open,
                        "Export",
                    ) {
                        if cmd_open && self.can_close_commands() {
                            self.close_commands(ui.ctx());
                        }
                        if self.projects.active && self.request_idle() {
                            self.leave_projects(ui.ctx());
                        }
                        self.studio_mode = StudioMode::Export;
                        self.effects_ui.open = false;
                    }
                    if theme::nav_pill(
                        ui,
                        t,
                        effects_active,
                        switch_ok || effects_active || cmd_open,
                        "Effects",
                    ) {
                        if cmd_open && self.can_close_commands() {
                            self.close_commands(ui.ctx());
                        }
                        self.effects_ui.open = true;
                        self.projects.active = false;
                    }
                    if theme::nav_pill(ui, t, cmd_open, switch_ok || cmd_open, "Commands") {
                        if cmd_open {
                            if self.can_close_commands() {
                                self.close_commands(ui.ctx());
                            }
                        } else {
                            self.open_commands(ui.ctx());
                        }
                    }

                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        let cmd_count = nw_domain::commands::active_registry().len();
                        let fx_count = nw_domain::effect_catalog::counts().total;

                        let chrome_btn = |ui: &mut egui::Ui, icon: ChromeIcon, label: &str, tip: &str| {
                            let (rect, resp) = ui.allocate_exact_size(Vec2::splat(28.0), Sense::click());
                            let resp = resp.on_hover_cursor(CursorIcon::PointingHand);
                            let bg = if resp.hovered() {
                                t.row_selected
                            } else {
                                Color32::TRANSPARENT
                            };
                            ui.painter().rect(
                                rect,
                                CornerRadius::same(t.radius_sm),
                                bg,
                                if resp.hovered() {
                                    Stroke::new(1.0, t.border)
                                } else {
                                    Stroke::NONE
                                },
                                egui::StrokeKind::Inside,
                            );
                            icons::paint_chrome_icon(ui.painter(), rect, icon, t.text);
                            resp.widget_info(|| WidgetInfo::labeled(Role::Button, true, label));
                            resp.on_hover_text(tip)
                        };

                        if chrome_btn(
                            ui,
                            ChromeIcon::Help,
                            "Help",
                            "About, Donate & GitHub repository",
                        )
                        .clicked()
                        {
                            self.close_transient_overlays();
                            self.about_open = true;
                        }
                        if chrome_btn(
                            ui,
                            ChromeIcon::Gear,
                            "Preferences",
                            "Studio Preferences — palettes, brightness, font size, storage, FFmpeg (Ctrl+,)",
                        )
                        .clicked()
                        {
                            let next = !self.prefs_open;
                            self.close_transient_overlays();
                            self.prefs_open = next;
                        }
                        let theme_icon = if self.prefs.palette.is_dark() {
                            ChromeIcon::Sun
                        } else {
                            ChromeIcon::Moon
                        };
                        let theme_resp = chrome_btn(
                            ui,
                            theme_icon,
                            "Toggle theme",
                            "Switch Dark / Light (right-click for all 14 palettes)",
                        );
                        if theme_resp.clicked() {
                            self.toggle_theme(ui.ctx());
                        }
                        theme_resp.context_menu(|ui| {
                            for p in nw_domain::preferences::StudioPalette::ALL {
                                if ui
                                    .selectable_label(self.prefs.palette == p, p.label())
                                    .on_hover_cursor(CursorIcon::PointingHand)
                                    .clicked()
                                {
                                    self.prefs.palette = p;
                                    self.apply_preferences(ui.ctx());
                                    ui.close();
                                }
                            }
                            ui.separator();
                            if ui
                                .button("More Preferences…")
                                .on_hover_cursor(CursorIcon::PointingHand)
                                .clicked()
                            {
                                self.close_transient_overlays();
                                self.prefs_open = true;
                                ui.close();
                            }
                        });

                        let qe = ui
                            .small_button("Quick Export")
                            .on_hover_cursor(CursorIcon::PointingHand)
                            .on_hover_text("GPU export presets");
                        qe.widget_info(|| WidgetInfo::labeled(Role::Button, true, "Quick Export"));
                        if qe.clicked() {
                            let next = !self.quick_export.open;
                            self.close_transient_overlays();
                            self.quick_export.open = next;
                        }
                        let search = ui
                            .small_button("Ctrl+K")
                            .on_hover_cursor(CursorIcon::PointingHand)
                            .on_hover_text(format!(
                                "Command Palette ({cmd_count} commands, {fx_count} effects)"
                            ));
                        search.widget_info(|| {
                            WidgetInfo::labeled(Role::Button, true, "Command Palette")
                        });
                        if search.clicked() {
                            self.close_transient_overlays();
                            self.palette.open_palette();
                        }
                        egui::ComboBox::from_id_salt("header-workspace-switcher")
                            .width(134.0)
                            .selected_text(self.dock.workspace.label())
                            .show_ui(ui, |ui| {
                                for ws in WorkspacePreset::ALL {
                                    if ui
                                        .selectable_label(self.dock.workspace == ws, ws.label())
                                        .on_hover_cursor(CursorIcon::PointingHand)
                                        .clicked()
                                    {
                                        self.apply_workspace(ws, ui.ctx());
                                    }
                                }
                            })
                            .response
                            .on_hover_cursor(CursorIcon::PointingHand)
                            .on_hover_text("Switch Numera Wiz workspace layout");
                    });
                });
            });
    }

    pub(super) fn status_bar(&mut self, ui: &mut egui::Ui) {
        let t = self.current_tokens();
        let dt = ui.ctx().input(|i| i.predicted_dt).max(0.0001);
        let frame_ms = dt * 1000.0;
        let fps = (1.0 / dt).clamp(1.0, 240.0);
        egui::Panel::bottom("nw-status-bar")
            .exact_size(t.status_h)
            .frame(theme::status_bar_frame(t))
            .show(ui, |ui| {
                ui.horizontal_centered(|ui| {
                    let (badge, tone) = if self.waiting {
                        ("Working", Tone::Info)
                    } else if self.pending.is_some() {
                        ("Retry needed", Tone::Warning)
                    } else if self.error.is_some() {
                        ("Attention", Tone::Danger)
                    } else {
                        ("Ready", Tone::Success)
                    };
                    theme::status_pill(ui, t, badge, tone);
                    if self.has_unsaved_changes() {
                        theme::status_pill(ui, t, "● Unsaved", Tone::Warning);
                    }
                    ui.add(
                        egui::Label::new(
                            egui::RichText::new(format!(
                                "{} · {} · {}",
                                self.dock.workspace.label(),
                                super::studio_dock::StudioDockState::focus_label(self.dock.focused),
                                self.status
                            ))
                            .size((t.font_size - 2.0).max(11.0))
                            .color(t.text_dim),
                        )
                        .wrap_mode(egui::TextWrapMode::Truncate),
                    );
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        let (gpu_label, _gpu_tone) = self.gpu_ui.header_badge();
                        if ui
                            .add(
                                egui::Button::new(egui::RichText::new(gpu_label).size(10.5))
                                    .frame(false),
                            )
                            .on_hover_text("Open GPU Acceleration settings")
                            .clicked()
                        {
                            self.studio_mode = StudioMode::ImportTools;
                            self.studio_tool = MediaToolTab::System;
                            self.effects_ui.open = false;
                            self.projects.active = false;
                        }
                        ui.separator();
                        theme::numeric_chip(
                            ui,
                            t,
                            &format!("{fps:.0} fps · {frame_ms:.1} ms"),
                            142.0,
                            "Live UI frame rate",
                        );
                        theme::numeric_chip(
                            ui,
                            t,
                            &format!("{} assets · {} jobs", self.assets.len(), self.jobs.len()),
                            132.0,
                            "Session assets and jobs",
                        );
                    });
                });
            });
    }

    pub(super) fn media_tool_rail(&mut self, ui: &mut egui::Ui) {
        let t = self.current_tokens();
        ui.label(
            egui::RichText::new("WORKBENCH")
                .size(10.5)
                .family(FontFamily::Name("Bold".into()))
                .color(t.text_faint),
        );
        ui.add_space(4.0);
        ui.horizontal_wrapped(|ui| {
            for tab in MediaToolTab::ALL {
                let active = self.studio_tool == tab;
                let fill = if active { t.accent_soft } else { t.elevated_bg };
                let stroke = Stroke::new(1.0, if active { t.focus } else { t.border_subtle });
                let fg = if active { t.focus } else { t.text_dim };
                let label = tab.title();
                let (rect, resp) = ui.allocate_exact_size(
                    Vec2::new((label.chars().count() as f32 * 7.2 + 22.0).max(90.0), 28.0),
                    Sense::click(),
                );
                let bg = if resp.hovered() && !active {
                    t.row_selected
                } else {
                    fill
                };
                ui.painter().rect(
                    rect,
                    CornerRadius::same(t.radius_sm),
                    bg,
                    stroke,
                    egui::StrokeKind::Inside,
                );
                if active {
                    let bar = egui::Rect::from_min_max(
                        egui::pos2(rect.min.x + 2.0, rect.min.y + 5.0),
                        egui::pos2(rect.min.x + 4.5, rect.max.y - 5.0),
                    );
                    ui.painter()
                        .rect_filled(bar, CornerRadius::same(2), t.focus);
                }
                ui.painter().text(
                    rect.center(),
                    egui::Align2::CENTER_CENTER,
                    label,
                    FontId::new(
                        12.0,
                        if active {
                            FontFamily::Name("Bold".into())
                        } else {
                            FontFamily::Name("Medium".into())
                        },
                    ),
                    fg,
                );
                resp.widget_info(|| WidgetInfo::labeled(Role::Button, true, label));
                if resp.on_hover_text(tab.summary()).clicked() {
                    self.studio_tool = tab;
                }
            }
        });
    }

    pub(super) fn source_intake_card(&mut self, ui: &mut egui::Ui, t: Tokens) {
        theme::card_frame(t).show(ui, |ui| {
            ui.horizontal(|ui| {
                let intake_ok = self.intake_allowed(ui.ctx());
                if theme::primary_button(ui, t, intake_ok, "Choose media…").clicked() {
                    self.choose_media(ui.ctx());
                }
                let input_label = ui.label(egui::RichText::new("Input").color(t.text_dim));
                let input_w = (ui.available_width() - 190.0).max(120.0);
                ui.add(
                    egui::TextEdit::singleline(&mut self.source)
                        .hint_text("Absolute path granted to this session")
                        .desired_width(input_w),
                )
                .labelled_by(input_label.id);
                let path_ready = self.request_idle() && !self.source.trim().is_empty();
                if ui
                    .add_enabled(path_ready, egui::Button::new("Add"))
                    .clicked()
                {
                    self.mutate(
                        "assets.register",
                        json!({"path": self.source}),
                        Action::Register,
                        ui.ctx(),
                    );
                }
                if ui
                    .add_enabled(path_ready, egui::Button::new("Probe"))
                    .clicked()
                {
                    self.source_probe = None;
                    self.query(
                        "media.probe",
                        json!({"path": self.source}),
                        Action::ProbePath,
                        ui.ctx(),
                    );
                }
            });
            if let Some(probe) = &self.source_probe {
                ui.add_space(6.0);
                ui.collapsing("Probe report", |ui| {
                    ui.add(
                        egui::Label::new(egui::RichText::new(&probe.path).color(t.text_dim))
                            .wrap_mode(egui::TextWrapMode::Truncate),
                    );
                    egui::ScrollArea::both()
                        .id_salt("source-probe")
                        .max_height(220.0)
                        .show(ui, |ui| {
                            ui.add(
                                egui::Label::new(egui::RichText::new(&probe.report).monospace())
                                    .selectable(true),
                            );
                        });
                });
            }
        });
    }

    pub(super) fn empty_media_card(&mut self, ui: &mut egui::Ui, t: Tokens) {
        theme::card_frame(t).show(ui, |ui| {
            ui.add_space(14.0);
            ui.vertical_centered(|ui| {
                ui.label(
                    egui::RichText::new("Drop a video or audio file to begin")
                        .size(15.5)
                        .family(FontFamily::Name("Bold".into()))
                        .color(t.text),
                );
                ui.add_space(4.0);
                ui.label(
                    egui::RichText::new(
                        "Inspect streams, clean tracks with MuxCls rules, apply FFmpeg effects, or review a plan before running it.",
                    )
                    .size(12.5)
                    .color(t.text_dim),
                );
                ui.add_space(12.0);
                if theme::primary_button(ui, t, self.intake_allowed(ui.ctx()), "Choose media…")
                    .clicked()
                {
                    self.choose_media(ui.ctx());
                }
                ui.add_space(10.0);
                ui.horizontal_wrapped(|ui| {
                    theme::status_pill(ui, t, "Lossless stream copy", Tone::Info);
                    theme::status_pill(ui, t, "Hardware auto + CPU fallback", Tone::Success);
                    theme::status_pill(ui, t, "Exact command review", Tone::Neutral);
                });
            });
            ui.add_space(14.0);
        });
    }
}

fn decode_logo_rgba(png_bytes: &[u8]) -> Option<egui::ColorImage> {
    let mut decoder = png::Decoder::new(std::io::Cursor::new(png_bytes));
    decoder.set_transformations(
        png::Transformations::EXPAND | png::Transformations::STRIP_16 | png::Transformations::ALPHA,
    );
    let mut reader = decoder.read_info().ok()?;
    let size = reader.output_buffer_size()?;
    // Guard against unexpectedly large embedded buffers.
    if size == 0 || size > 4 * 1024 * 1024 {
        return fallback_logo_monogram();
    }
    let mut buf = vec![0u8; size];
    let info = reader.next_frame(&mut buf).ok()?;
    let frame = &buf[..info.buffer_size()];
    let (w, h) = (info.width as usize, info.height as usize);
    let rgba = match info.color_type {
        png::ColorType::Rgba => frame.to_vec(),
        png::ColorType::Rgb => frame
            .as_chunks::<3>()
            .0
            .iter()
            .flat_map(|rgb| [rgb[0], rgb[1], rgb[2], 255])
            .collect(),
        png::ColorType::GrayscaleAlpha => frame
            .as_chunks::<2>()
            .0
            .iter()
            .flat_map(|ga| [ga[0], ga[0], ga[0], ga[1]])
            .collect(),
        png::ColorType::Grayscale => frame.iter().flat_map(|&g| [g, g, g, 255]).collect(),
        png::ColorType::Indexed => return fallback_logo_monogram(),
    };
    if w == 0 || h == 0 || rgba.len() != w * h * 4 {
        return fallback_logo_monogram();
    }
    Some(egui::ColorImage::from_rgba_unmultiplied([w, h], &rgba))
}

fn fallback_logo_monogram() -> Option<egui::ColorImage> {
    let size = 32usize;
    let mut pixels = vec![Color32::TRANSPARENT; size * size];
    let center = (size as f32 - 1.0) * 0.5;
    for y in 0..size {
        for x in 0..size {
            let dx = x as f32 - center;
            let dy = y as f32 - center;
            let dist = (dx * dx + dy * dy).sqrt();
            if dist <= 15.0 {
                let t = (y as f32 / (size - 1) as f32).clamp(0.0, 1.0);
                let r = (0x02 as f32 * (1.0 - t) + 0x0E as f32 * t) as u8;
                let g = (0x54 as f32 * (1.0 - t) + 0xA5 as f32 * t) as u8;
                let b = (0xA8 as f32 * (1.0 - t) + 0xE9 as f32 * t) as u8;
                pixels[y * size + x] = Color32::from_rgb(r, g, b);
            }
            let nx = (x as i32) - 9;
            let ny = (y as i32) - 8;
            if (0..=15).contains(&ny) {
                let left = (0..=2).contains(&nx);
                let right = (11..=13).contains(&nx);
                let diag = ((nx as f32 - (ny as f32 * 11.0 / 15.0)).abs()) <= 1.55;
                if (left || right || diag) && (0..=13).contains(&nx) {
                    pixels[y * size + x] = Color32::from_rgb(0xEC, 0xF7, 0xFF);
                }
            }
        }
    }
    Some(egui::ColorImage::new([size, size], pixels))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn media_tool_tabs_cover_all_workflows() {
        assert_eq!(MediaToolTab::ALL.len(), 8);
        assert!(!MediaToolTab::System.requires_asset());
        assert!(!MediaToolTab::QuickTools.requires_asset());
        assert!(MediaToolTab::StreamCleanup.requires_asset());
    }

    #[test]
    fn decodes_embedded_studio_logo_png() {
        let png = include_bytes!("../../../assets/branding/numera-wiz-256.png");
        let image = decode_logo_rgba(png).expect("embedded PNG logo must decode");
        assert_eq!(image.resolution(), [256, 256]);
    }
}
