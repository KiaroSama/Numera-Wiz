//! Studio Preferences modal (`Edit -> Preferences…`, `Ctrl+,`).
use super::{Action, WizApp, theme};
use eframe::egui::{
    self, Color32, CornerRadius, CursorIcon, FontFamily, Margin, RichText, Sense, Stroke, Vec2,
};
use nw_domain::{
    donor_tools::{FFMPEG_SET_PATH_COMMAND, FFMPEG_STATUS_COMMAND, STORAGE_SET_COMMAND},
    formats::{FormatCategory, SUPPORTED_FORMATS},
    preferences::{
        AccentSwatch, StudioPalette, StudioPreferences, UiDensity, contrast_ratio, parse_hex_rgb,
    },
};
use serde_json::json;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) enum PrefSection {
    #[default]
    Appearance,
    General,
    MediaImport,
    PerformanceGpu,
    Timeline,
    Engine,
}

impl PrefSection {
    const ALL: [Self; 6] = [
        Self::Appearance,
        Self::General,
        Self::MediaImport,
        Self::PerformanceGpu,
        Self::Timeline,
        Self::Engine,
    ];

    fn label(self) -> &'static str {
        match self {
            Self::Appearance => "Appearance",
            Self::General => "General & Storage",
            Self::MediaImport => "Media & Import",
            Self::PerformanceGpu => "Performance & GPU",
            Self::Timeline => "Timeline & Guides",
            Self::Engine => "FFmpeg Engine",
        }
    }
}

impl WizApp {
    pub(super) fn present_preferences_dialog(&mut self, ctx: &egui::Context) {
        if !self.prefs_open {
            return;
        }
        if ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape)) {
            self.prefs_open = false;
            return;
        }
        let t = self.current_tokens();
        let mut open = self.prefs_open;
        let mut close_now = false;
        let mut style_dirty = false;
        let mut reset_now = false;
        let mut verify_ffmpeg = false;
        let mut check_ffmpeg = false;
        let mut apply_storage = false;

        let sidebar_w = 180.0_f32;
        let win_w = (ctx.content_rect().width() - 48.0).clamp(620.0, 860.0);
        let win_h = (ctx.content_rect().height() - 64.0).clamp(460.0, 620.0);
        let right_w = (win_w - sidebar_w - 42.0).max(360.0);

        egui::Window::new("Preferences")
            .open(&mut open)
            .collapsible(false)
            .resizable(false)
            .fixed_size(Vec2::new(win_w, win_h))
            .anchor(egui::Align2::CENTER_CENTER, egui::vec2(0.0, 0.0))
            .frame(
                egui::Frame::NONE
                    .fill(t.panel_bg)
                    .stroke(Stroke::new(1.0, t.border))
                    .corner_radius(CornerRadius::same(t.radius_md))
                    .inner_margin(Margin::same(0)),
            )
            .show(ctx, |ui| {
                ui.set_max_width(win_w);
                ui.horizontal(|ui| {
                    // Left category sidebar
                    egui::Frame::NONE
                        .fill(t.header_bg)
                        .inner_margin(Margin::same(10))
                        .show(ui, |ui| {
                            ui.vertical(|ui| {
                                ui.set_width(sidebar_w - 20.0);
                                ui.set_min_height(win_h - 108.0);
                                ui.label(
                                    RichText::new("PREFERENCES")
                                        .size((t.font_size - 2.5).max(10.0))
                                        .family(FontFamily::Name("Bold".into()))
                                        .color(t.text_faint),
                                );
                                ui.add_space(8.0);
                                for sec in PrefSection::ALL {
                                    let active = self.pref_section == sec;
                                    let (rect, resp) = ui.allocate_exact_size(
                                        Vec2::new(sidebar_w - 20.0, 34.0),
                                        Sense::click(),
                                    );
                                    let resp = resp.on_hover_cursor(CursorIcon::PointingHand);
                                    let fill = if active {
                                        t.accent_soft
                                    } else if resp.hovered() {
                                        t.row_selected
                                    } else {
                                        Color32::TRANSPARENT
                                    };
                                    ui.painter().rect_filled(rect, CornerRadius::same(4), fill);
                                    if active {
                                        let bar = egui::Rect::from_min_size(
                                            rect.min + egui::vec2(0.0, 6.0),
                                            Vec2::new(3.0, rect.height() - 12.0),
                                        );
                                        ui.painter().rect_filled(
                                            bar,
                                            CornerRadius::same(1),
                                            t.accent,
                                        );
                                    }
                                    ui.painter().text(
                                        egui::pos2(rect.min.x + 12.0, rect.center().y),
                                        egui::Align2::LEFT_CENTER,
                                        sec.label(),
                                        egui::FontId::new(
                                            (t.font_size - 0.5).max(12.0),
                                            if active {
                                                FontFamily::Name("SemiBold".into())
                                            } else {
                                                FontFamily::Proportional
                                            },
                                        ),
                                        if active { t.focus } else { t.text },
                                    );
                                    resp.widget_info(|| {
                                        egui::WidgetInfo::labeled(
                                            egui::Role::Button,
                                            true,
                                            sec.label(),
                                        )
                                    });
                                    if resp.clicked() {
                                        self.pref_section = sec;
                                    }
                                }
                            });
                        });

                    // Main settings content — strictly bounded width prevents DD-002 growth!
                    ui.vertical(|ui| {
                        ui.set_max_width(right_w + 36.0);
                        egui::Frame::NONE
                            .fill(t.card_bg)
                            .inner_margin(Margin::same(18))
                            .show(ui, |ui| {
                                ui.set_width(right_w);
                                ui.set_max_width(right_w);
                                ui.set_min_height(win_h - 108.0);
                                egui::ScrollArea::vertical()
                                    .id_salt("prefs-body-scroll")
                                    .auto_shrink([false, false])
                                    .max_width(right_w)
                                    .max_height(win_h - 130.0)
                                    .show(ui, |ui| {
                                        ui.set_max_width(right_w - 14.0);
                                        match self.pref_section {
                                            PrefSection::Appearance => {
                                                style_dirty |= self.draw_appearance_prefs(ui, t);
                                            }
                                            PrefSection::General => {
                                                apply_storage |=
                                                    self.draw_general_storage_prefs(ui, t);
                                            }
                                            PrefSection::MediaImport => {
                                                self.draw_media_formats_prefs(ui, t);
                                            }
                                            PrefSection::PerformanceGpu => {
                                                style_dirty |= self.draw_gpu_prefs(ui, t);
                                            }
                                            PrefSection::Timeline => {
                                                style_dirty |=
                                                    self.draw_timeline_guides_prefs(ui, t);
                                            }
                                            PrefSection::Engine => {
                                                let (chk, ver) = self.draw_engine_prefs(ui, t);
                                                check_ffmpeg |= chk;
                                                verify_ffmpeg |= ver;
                                            }
                                        }
                                    });
                            });
                    });
                });

                ui.separator();
                egui::Frame::NONE
                    .fill(t.header_bg)
                    .inner_margin(Margin::symmetric(16, 10))
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            if ui
                                .button("Reset defaults")
                                .on_hover_cursor(CursorIcon::PointingHand)
                                .clicked()
                            {
                                reset_now = true;
                            }
                            ui.with_layout(
                                egui::Layout::right_to_left(egui::Align::Center),
                                |ui| {
                                    if theme::primary_button(ui, t, true, "Done").clicked() {
                                        close_now = true;
                                    }
                                },
                            );
                        });
                    });
            });

        if reset_now {
            self.prefs = StudioPreferences::default();
            self.apply_preferences(ctx);
        } else if style_dirty {
            self.apply_preferences(ctx);
        }
        if check_ffmpeg {
            self.query(FFMPEG_STATUS_COMMAND, json!({}), Action::Inspect, ctx);
            self.ffmpeg_status_text = "Checked FFmpeg status via local owner.".into();
        }
        if verify_ffmpeg {
            self.query(
                FFMPEG_SET_PATH_COMMAND,
                json!({
                    "ffmpeg_path": self.prefs.ffmpeg_path,
                    "ffprobe_path": if self.prefs.ffprobe_path.trim().is_empty() {
                        serde_json::Value::Null
                    } else {
                        json!(self.prefs.ffprobe_path)
                    },
                }),
                Action::Inspect,
                ctx,
            );
            self.apply_preferences(ctx);
        }
        if apply_storage {
            self.query(
                STORAGE_SET_COMMAND,
                json!({
                    "cache_dir": if self.prefs.cache_dir.trim().is_empty() {
                        serde_json::Value::Null
                    } else {
                        json!(self.prefs.cache_dir)
                    },
                    "temp_dir": if self.prefs.temp_dir.trim().is_empty() {
                        serde_json::Value::Null
                    } else {
                        json!(self.prefs.temp_dir)
                    },
                }),
                Action::Inspect,
                ctx,
            );
            self.apply_preferences(ctx);
        }
        self.prefs_open = open && !close_now;
    }

    fn draw_general_storage_prefs(&mut self, ui: &mut egui::Ui, t: theme::Tokens) -> bool {
        let mut apply_storage = false;
        ui.heading("General & Storage Paths");
        ui.add_space(6.0);
        ui.checkbox(
            &mut self.prefs.confirm_unsaved_exit,
            "Prompt to save unsaved changes before closing",
        )
        .on_hover_cursor(CursorIcon::PointingHand);
        ui.checkbox(
            &mut self.prefs.auto_gpu_probe,
            "Probe hardware GPU backends automatically on startup",
        )
        .on_hover_cursor(CursorIcon::PointingHand);
        ui.add_space(12.0);
        ui.separator();
        ui.add_space(8.0);
        ui.label(
            RichText::new("Custom Cache & Temp Directories (no forced C: drive)")
                .size(t.font_size + 0.5)
                .family(FontFamily::Name("SemiBold".into()))
                .color(t.text),
        );
        ui.add_space(4.0);
        ui.label(
            RichText::new(
                "Leave blank to use your workspace data directory, or enter a custom drive path.",
            )
            .size(t.font_size - 1.5)
            .color(t.text_dim),
        );
        ui.add_space(6.0);
        ui.horizontal(|ui| {
            ui.label("Cache directory:");
            ui.add(
                egui::TextEdit::singleline(&mut self.prefs.cache_dir)
                    .hint_text(r"e.g. D:\NumeraWiz\cache")
                    .desired_width(360.0),
            );
        });
        ui.horizontal(|ui| {
            ui.label("Temp directory: ");
            ui.add(
                egui::TextEdit::singleline(&mut self.prefs.temp_dir)
                    .hint_text(r"e.g. D:\NumeraWiz\temp")
                    .desired_width(360.0),
            );
        });
        ui.add_space(6.0);
        if ui
            .button("Verify & Save Storage Paths")
            .on_hover_cursor(CursorIcon::PointingHand)
            .clicked()
        {
            apply_storage = true;
            self.prefs_save_pending = true;
        }
        apply_storage
    }

    fn draw_gpu_prefs(&mut self, ui: &mut egui::Ui, _t: theme::Tokens) -> bool {
        let mut changed = false;
        ui.heading("Performance & GPU");
        ui.add_space(6.0);
        ui.horizontal(|ui| {
            ui.label("Frame cache budget (MiB)");
            changed |= ui
                .add(egui::Slider::new(
                    &mut self.prefs.frame_cache_mib,
                    32..=2048,
                ))
                .changed();
        });
        ui.add_space(8.0);
        ui.label(
            "Hardware accelerators: CUDA, Vulkan, QSV, VAAPI, D3D11VA, D3D12VA, AMF, OpenCL with automatic CPU fallback.",
        );
        changed
    }

    fn draw_timeline_guides_prefs(&mut self, ui: &mut egui::Ui, _t: theme::Tokens) -> bool {
        let mut changed = false;
        ui.heading("Timeline, Zoom & Guides");
        ui.add_space(6.0);
        ui.horizontal(|ui| {
            ui.label("Zoom wheel step factor");
            changed |= ui
                .add(egui::Slider::new(&mut self.prefs.default_zoom_step, 1.05..=2.5).suffix("x"))
                .changed();
        });
        ui.add_space(6.0);
        changed |= ui
            .checkbox(&mut self.prefs.show_rulers, "Show monitor rulers")
            .on_hover_cursor(CursorIcon::PointingHand)
            .changed();
        changed |= ui
            .checkbox(
                &mut self.prefs.snap_to_guides,
                "Snap crop & overlays to guides (magnetic snap)",
            )
            .on_hover_cursor(CursorIcon::PointingHand)
            .changed();
        ui.add_space(6.0);
        ui.label("Hold Ctrl or Alt while scrolling to zoom at cursor. Press Shift while scrolling to pan.");
        ui.label("Single-key shortcuts (V, A, B, N, R, C, Y, U, H, Z, I, O, J, K, L, S, M) work on both English and Persian keyboards.");
        changed
    }

    fn draw_engine_prefs(&mut self, ui: &mut egui::Ui, t: theme::Tokens) -> (bool, bool) {
        let mut check_now = false;
        let mut verify_now = false;
        ui.heading("FFmpeg Engine");
        ui.add_space(6.0);
        ui.label(
            RichText::new(
                "Numera Wiz uses an existing system FFmpeg first and never bundles a duplicate copy.",
            )
            .color(t.text_dim),
        );
        ui.add_space(6.0);
        theme::status_pill(ui, t, &self.ffmpeg_status_text, theme::Tone::Info);
        ui.add_space(8.0);
        ui.horizontal(|ui| {
            ui.label("Custom ffmpeg path:");
            ui.add(
                egui::TextEdit::singleline(&mut self.prefs.ffmpeg_path)
                    .hint_text(r"Auto-detect or e.g. D:\ffmpeg\bin\ffmpeg.exe")
                    .desired_width(340.0),
            );
        });
        ui.horizontal(|ui| {
            ui.label("Custom ffprobe path:");
            ui.add(
                egui::TextEdit::singleline(&mut self.prefs.ffprobe_path)
                    .hint_text("Optional sibling ffprobe path")
                    .desired_width(340.0),
            );
        });
        ui.add_space(6.0);
        ui.horizontal(|ui| {
            if ui
                .button("Detect System FFmpeg")
                .on_hover_cursor(CursorIcon::PointingHand)
                .clicked()
            {
                check_now = true;
            }
            if ui
                .button("Verify & Apply Custom Path")
                .on_hover_cursor(CursorIcon::PointingHand)
                .clicked()
            {
                verify_now = true;
            }
        });
        ui.add_space(8.0);
        ui.label(
            RichText::new(
                "If FFmpeg is missing, Numera Wiz will ask before downloading a verified build.",
            )
            .size(t.font_size - 1.5)
            .color(t.text_faint),
        );
        (check_now, verify_now)
    }

    fn draw_appearance_prefs(&mut self, ui: &mut egui::Ui, t: theme::Tokens) -> bool {
        let mut changed = false;
        ui.label(
            RichText::new("Workspace brightness")
                .size(t.font_size + 0.5)
                .family(FontFamily::Name("SemiBold".into()))
                .color(t.text),
        );
        ui.horizontal(|ui| {
            ui.label("Brightness shift");
            changed |= ui
                .add(egui::Slider::new(&mut self.prefs.brightness, -0.20..=0.20))
                .changed();
        });
        ui.add_space(10.0);

        ui.label(
            RichText::new("Interface palette (14 presets + Custom)")
                .size(t.font_size + 1.5)
                .family(FontFamily::Name("Bold".into()))
                .color(t.text),
        );
        ui.add_space(6.0);
        ui.horizontal_wrapped(|ui| {
            for palette in StudioPalette::ALL {
                let mut tmp = self.prefs.clone();
                tmp.palette = palette;
                let sample = theme::Tokens::for_prefs(&tmp);
                let active = self.prefs.palette == palette;
                let (rect, resp) = ui.allocate_exact_size(Vec2::new(88.0, 52.0), Sense::click());
                let resp = resp.on_hover_cursor(CursorIcon::PointingHand);
                ui.painter().rect(
                    rect,
                    CornerRadius::same(6),
                    sample.panel_bg,
                    Stroke::new(
                        if active { 2.0 } else { 1.0 },
                        if active { t.accent } else { t.border },
                    ),
                    egui::StrokeKind::Inside,
                );
                let card = egui::Rect::from_min_size(
                    rect.min + Vec2::new(8.0, 7.0),
                    Vec2::new(rect.width() - 16.0, 18.0),
                );
                ui.painter()
                    .rect_filled(card, CornerRadius::same(3), sample.card_bg);
                ui.painter().text(
                    egui::pos2(rect.center().x, rect.max.y - 12.0),
                    egui::Align2::CENTER_CENTER,
                    palette.label(),
                    egui::FontId::new(11.0, FontFamily::Name("SemiBold".into())),
                    sample.text,
                );
                resp.widget_info(|| {
                    egui::WidgetInfo::labeled(
                        egui::Role::Button,
                        true,
                        format!("Palette: {}", palette.label()),
                    )
                });
                if resp
                    .on_hover_text(format!("Switch to {} palette", palette.label()))
                    .clicked()
                {
                    self.prefs.palette = palette;
                    changed = true;
                }
            }
        });

        if self.prefs.palette == StudioPalette::Custom {
            ui.add_space(8.0);
            ui.label(
                RichText::new("Custom Palette Hex Builder (#RRGGBB)")
                    .size(t.font_size - 0.5)
                    .family(FontFamily::Name("SemiBold".into()))
                    .color(t.focus),
            );
            ui.horizontal_wrapped(|ui| {
                ui.label("BG:");
                changed |= ui
                    .add(
                        egui::TextEdit::singleline(&mut self.prefs.custom_bg_hex)
                            .desired_width(82.0),
                    )
                    .changed();
                ui.label("Panel:");
                changed |= ui
                    .add(
                        egui::TextEdit::singleline(&mut self.prefs.custom_panel_hex)
                            .desired_width(82.0),
                    )
                    .changed();
                ui.label("Text:");
                changed |= ui
                    .add(
                        egui::TextEdit::singleline(&mut self.prefs.custom_text_hex)
                            .desired_width(82.0),
                    )
                    .changed();
                ui.label("Border:");
                changed |= ui
                    .add(
                        egui::TextEdit::singleline(&mut self.prefs.custom_border_hex)
                            .desired_width(82.0),
                    )
                    .changed();
            });
            if let (Some(bg), Some(txt)) = (
                parse_hex_rgb(&self.prefs.custom_panel_hex),
                parse_hex_rgb(&self.prefs.custom_text_hex),
            ) {
                let cr = contrast_ratio(bg, txt);
                let tone = if cr >= 4.5 {
                    theme::Tone::Success
                } else {
                    theme::Tone::Warning
                };
                theme::status_pill(ui, t, &format!("Contrast: {cr:.1}:1"), tone);
            }
        }

        ui.add_space(12.0);
        ui.label(
            RichText::new("Accent color")
                .size(t.font_size + 0.5)
                .family(FontFamily::Name("SemiBold".into()))
                .color(t.text),
        );
        ui.add_space(4.0);
        ui.horizontal_wrapped(|ui| {
            for swatch in AccentSwatch::ALL {
                let rgb = if swatch == AccentSwatch::Custom {
                    parse_hex_rgb(&self.prefs.custom_accent_hex).unwrap_or(swatch.rgb())
                } else {
                    swatch.rgb()
                };
                let color = Color32::from_rgb(rgb[0], rgb[1], rgb[2]);
                let active = self.prefs.accent == swatch;
                let (rect, resp) = ui.allocate_exact_size(Vec2::new(32.0, 26.0), Sense::click());
                let resp = resp.on_hover_cursor(CursorIcon::PointingHand);
                ui.painter().rect(
                    rect,
                    CornerRadius::same(5),
                    color,
                    Stroke::new(
                        if active { 2.5 } else { 1.0 },
                        if active { t.text } else { t.border },
                    ),
                    egui::StrokeKind::Inside,
                );
                if resp.on_hover_text(swatch.label()).clicked() {
                    self.prefs.accent = swatch;
                    changed = true;
                }
            }
        });
        if self.prefs.accent == AccentSwatch::Custom {
            ui.horizontal(|ui| {
                ui.label("Custom accent hex:");
                changed |= ui
                    .add(
                        egui::TextEdit::singleline(&mut self.prefs.custom_accent_hex)
                            .desired_width(90.0),
                    )
                    .changed();
            });
        }

        ui.add_space(12.0);
        ui.label(
            RichText::new("Typography & density")
                .size(t.font_size + 0.5)
                .family(FontFamily::Name("SemiBold".into()))
                .color(t.text),
        );
        ui.add_space(4.0);
        ui.horizontal(|ui| {
            ui.label("Base font size");
            changed |= ui
                .add(egui::Slider::new(&mut self.prefs.font_size, 11.0..=22.0).suffix(" px"))
                .changed();
        });
        ui.horizontal(|ui| {
            ui.label("UI density");
            for d in UiDensity::ALL {
                if ui
                    .selectable_label(self.prefs.density == d, d.label())
                    .on_hover_cursor(CursorIcon::PointingHand)
                    .clicked()
                {
                    self.prefs.density = d;
                    changed = true;
                }
            }
        });

        ui.add_space(10.0);
        changed |= ui
            .checkbox(
                &mut self.prefs.glimm_sweep,
                "Play silver sweep when switching Dark / Light",
            )
            .on_hover_cursor(CursorIcon::PointingHand)
            .changed();
        if ui
            .checkbox(&mut self.prefs.reduced_motion, "Reduce motion animations")
            .on_hover_cursor(CursorIcon::PointingHand)
            .changed()
        {
            self.theme_sweep.reduced_motion = self.prefs.reduced_motion;
            changed = true;
        }
        changed
    }

    fn draw_media_formats_prefs(&self, ui: &mut egui::Ui, t: theme::Tokens) {
        ui.label(
            RichText::new(format!(
                "Supported FFmpeg 9.1 import formats ({} families)",
                SUPPORTED_FORMATS.len()
            ))
            .size(t.font_size + 1.5)
            .family(FontFamily::Name("Bold".into()))
            .color(t.text),
        );
        ui.add_space(4.0);
        ui.label(
            RichText::new(
                "Playlist and external-reference files (.m3u, .m3u8, .ffconcat, .mpd) are rejected for safety.",
            )
            .size(t.font_size - 1.5)
            .color(t.text_dim),
        );
        ui.add_space(8.0);
        for (cat, title) in [
            (FormatCategory::Video, "Video containers"),
            (FormatCategory::Audio, "Audio formats"),
            (FormatCategory::Image, "Still images"),
            (FormatCategory::Subtitle, "Subtitles"),
        ] {
            ui.label(
                RichText::new(title)
                    .size(t.font_size - 0.5)
                    .family(FontFamily::Name("SemiBold".into()))
                    .color(t.focus),
            );
            ui.horizontal_wrapped(|ui| {
                for spec in SUPPORTED_FORMATS.iter().filter(|s| s.category == cat) {
                    let exts = spec.extensions.join(", ");
                    theme::status_pill(
                        ui,
                        t,
                        &format!("{} (.{})", spec.label, exts),
                        theme::Tone::Neutral,
                    );
                }
            });
            ui.add_space(8.0);
        }
    }
}
