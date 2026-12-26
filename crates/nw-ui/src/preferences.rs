//! ArtCraft-inspired Studio Preferences modal (`Edit -> Preferences…`, `Ctrl+,`).
use super::{WizApp, theme};
use eframe::egui::{
    self, Color32, CornerRadius, FontFamily, Margin, RichText, Sense, Stroke, Vec2,
};
use nw_domain::{
    formats::{FormatCategory, SUPPORTED_FORMATS},
    preferences::{AccentSwatch, StudioPalette, StudioPreferences, UiDensity},
};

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
            Self::General => "General & Project",
            Self::MediaImport => "Media & Import",
            Self::PerformanceGpu => "Performance & GPU",
            Self::Timeline => "Timeline & Zoom",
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

        egui::Window::new("Preferences")
            .open(&mut open)
            .collapsible(false)
            .resizable(true)
            .default_size(Vec2::new(780.0, 560.0))
            .min_size(Vec2::new(620.0, 440.0))
            .anchor(egui::Align2::CENTER_CENTER, egui::vec2(0.0, 0.0))
            .frame(
                egui::Frame::NONE
                    .fill(t.panel_bg)
                    .stroke(Stroke::new(1.0, t.border))
                    .corner_radius(CornerRadius::same(t.radius_md))
                    .inner_margin(Margin::same(0)),
            )
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    // Left category sidebar
                    egui::Frame::NONE
                        .fill(t.header_bg)
                        .inner_margin(Margin::same(10))
                        .show(ui, |ui| {
                            ui.vertical(|ui| {
                                ui.set_width(168.0);
                                ui.set_min_height(460.0);
                                ui.label(
                                    RichText::new("PREFERENCES")
                                        .size((t.font_size - 2.5).max(10.0))
                                        .family(FontFamily::Name("Bold".into()))
                                        .color(t.text_faint),
                                );
                                ui.add_space(6.0);
                                for sec in PrefSection::ALL {
                                    let active = self.pref_section == sec;
                                    let (rect, resp) = ui.allocate_exact_size(
                                        Vec2::new(168.0, 30.0),
                                        Sense::click(),
                                    );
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
                                            rect.min + egui::vec2(0.0, 5.0),
                                            Vec2::new(3.0, rect.height() - 10.0),
                                        );
                                        ui.painter().rect_filled(bar, CornerRadius::same(1), t.accent);
                                    }
                                    ui.painter().text(
                                        egui::pos2(rect.min.x + 12.0, rect.center().y),
                                        egui::Align2::LEFT_CENTER,
                                        sec.label(),
                                        egui::FontId::new(
                                            t.font_size - 0.5,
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

                    // Main settings content
                    ui.vertical(|ui| {
                        egui::Frame::NONE
                            .fill(t.card_bg)
                            .inner_margin(Margin::same(18))
                            .show(ui, |ui| {
                                ui.set_min_height(460.0);
                                egui::ScrollArea::vertical()
                                    .id_salt("prefs-body-scroll")
                                    .auto_shrink([false, false])
                                    .max_height(420.0)
                                    .show(ui, |ui| match self.pref_section {
                                        PrefSection::Appearance => {
                                            style_dirty |= self.draw_appearance_prefs(ui, t);
                                        }
                                        PrefSection::General => {
                                            ui.heading("General & Project");
                                            ui.add_space(6.0);
                                            ui.checkbox(
                                                &mut self.prefs.confirm_unsaved_exit,
                                                "Prompt to save unsaved changes before closing",
                                            );
                                            ui.checkbox(
                                                &mut self.prefs.auto_gpu_probe,
                                                "Probe hardware GPU backends automatically on startup",
                                            );
                                        }
                                        PrefSection::MediaImport => {
                                            self.draw_media_formats_prefs(ui, t);
                                        }
                                        PrefSection::PerformanceGpu => {
                                            ui.heading("Performance & GPU");
                                            ui.add_space(6.0);
                                            ui.horizontal(|ui| {
                                                ui.label("Frame cache budget (MiB)");
                                                ui.add(egui::Slider::new(
                                                    &mut self.prefs.frame_cache_mib,
                                                    32..=1024,
                                                ));
                                            });
                                            ui.add_space(8.0);
                                            self.gpu_panel(ui);
                                        }
                                        PrefSection::Timeline => {
                                            ui.heading("Timeline & Zoom");
                                            ui.add_space(6.0);
                                            ui.checkbox(&mut self.dock.snap_enabled, "Enable playhead snapping");
                                            ui.checkbox(&mut self.dock.linked_av, "Link video and audio track selection");
                                            ui.checkbox(&mut self.dock.safe_margins, "Show title and action safe margins");
                                            ui.add_space(6.0);
                                            ui.horizontal(|ui| {
                                                ui.label("Zoom step multiplier");
                                                ui.add(egui::Slider::new(
                                                    &mut self.prefs.default_zoom_step,
                                                    1.05..=2.5,
                                                ));
                                            });
                                            ui.label(
                                                RichText::new(
                                                    "Tip: Hold Ctrl or Alt + mouse wheel over the timeline for cursor-anchored zoom. Hold Alt with the Zoom tool (Z) to zoom out.",
                                                )
                                                .size(t.font_size - 1.5)
                                                .color(t.text_dim),
                                            );
                                        }
                                        PrefSection::Engine => {
                                            ui.heading("FFmpeg Engine");
                                            ui.add_space(6.0);
                                            ui.label("Target runtime: FFmpeg 9.1 (local subprocess execution, zero cloud upload).");
                                            ui.add_space(4.0);
                                            ui.label(
                                                RichText::new("Active hardware accelerators: CUDA, Vulkan, QSV, VAAPI, D3D11VA, D3D12VA, AMF, OpenCL with automatic CPU fallback.")
                                                    .color(t.text_dim),
                                            );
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
                            if ui.button("Reset defaults").clicked() {
                                reset_now = true;
                            }
                            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                if theme::primary_button(ui, t, true, "Done").clicked() {
                                    close_now = true;
                                }
                            });
                        });
                    });
            });

        if reset_now {
            self.prefs = StudioPreferences::default();
            self.apply_preferences(ctx);
        } else if style_dirty {
            self.apply_preferences(ctx);
        }
        self.prefs_open = open && !close_now;
    }

    fn draw_appearance_prefs(&mut self, ui: &mut egui::Ui, t: theme::Tokens) -> bool {
        let mut changed = false;
        ui.label(
            RichText::new("Interface palette")
                .size(t.font_size + 2.0)
                .family(FontFamily::Name("Bold".into()))
                .color(t.text),
        );
        ui.add_space(6.0);
        ui.horizontal_wrapped(|ui| {
            for palette in StudioPalette::ALL {
                let sample = theme::Tokens::for_palette(
                    palette,
                    self.prefs.accent,
                    self.prefs.font_size,
                    self.prefs.density,
                );
                let active = self.prefs.palette == palette;
                let (rect, resp) = ui.allocate_exact_size(Vec2::new(78.0, 54.0), Sense::click());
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
                    rect.min + Vec2::new(8.0, 8.0),
                    Vec2::new(rect.width() - 16.0, 20.0),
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
                    self.apply_preferences(ui.ctx());
                }
            }
        });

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
                let rgb = swatch.rgb();
                let color = Color32::from_rgb(rgb[0], rgb[1], rgb[2]);
                let active = self.prefs.accent == swatch;
                let (rect, resp) = ui.allocate_exact_size(Vec2::new(34.0, 28.0), Sense::click());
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
            if ui
                .add(egui::Slider::new(&mut self.prefs.font_size, 11.0..=20.0).suffix(" px"))
                .changed()
            {
                changed = true;
            }
        });
        ui.horizontal(|ui| {
            ui.label("UI density");
            for d in UiDensity::ALL {
                if ui
                    .selectable_label(self.prefs.density == d, d.label())
                    .clicked()
                {
                    self.prefs.density = d;
                    changed = true;
                }
            }
        });

        ui.add_space(10.0);
        if ui
            .checkbox(
                &mut self.prefs.glimm_sweep,
                "Play Glimm silver sweep when switching Dark / Light",
            )
            .changed()
        {
            changed = true;
        }
        if ui
            .checkbox(&mut self.prefs.reduced_motion, "Reduce motion animations")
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
            .size(t.font_size + 2.0)
            .family(FontFamily::Name("Bold".into()))
            .color(t.text),
        );
        ui.add_space(4.0);
        ui.label(
            RichText::new("Playlist and external-reference files (.m3u, .m3u8, .ffconcat, .mpd) are rejected for safety.")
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
            ui.add_space(6.0);
        }
    }
}
