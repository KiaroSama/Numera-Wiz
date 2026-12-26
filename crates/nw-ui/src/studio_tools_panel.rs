//! Studio workbench panel exposing all pure-Rust FFmWiz & MuxCls parity tools.
use super::{WizApp, theme};
use eframe::egui::{self, CursorIcon, FontFamily, RichText};
use nw_domain::donor_tools::{
    build_composite_filter_graph, estimate_output_bytes, is_safe_output_folder, parse_look_summary,
    parse_quick_mode, parse_volume, sanitize_filename_part, selection_suffix,
    split_ranges_from_points,
};

#[derive(Clone, Debug)]
pub(super) struct DonorToolsUi {
    pub(super) quick_spec: String,
    pub(super) quick_result: String,
    pub(super) comp_mode: String,
    pub(super) comp_corner: String,
    pub(super) comp_scale: f32,
    pub(super) comp_opacity: f32,
    pub(super) comp_audio_mix: bool,
    pub(super) comp_result: String,
    pub(super) split_duration: f64,
    pub(super) split_points: String,
    pub(super) est_video_kbps: f64,
    pub(super) est_audio_kbps: f64,
    pub(super) look_tokens: String,
    pub(super) volume_expr: String,
    pub(super) mux_stem: String,
    pub(super) mux_audio_mode: String,
    pub(super) mux_audio_label: String,
    pub(super) mux_sub_mode: String,
    pub(super) mux_sub_label: String,
    pub(super) mux_in_dir: String,
    pub(super) mux_out_dir: String,
}

impl Default for DonorToolsUi {
    fn default() -> Self {
        Self {
            quick_spec: "boomerang,loop=1".into(),
            quick_result: String::new(),
            comp_mode: "pip".into(),
            comp_corner: "br".into(),
            comp_scale: 0.25,
            comp_opacity: 1.0,
            comp_audio_mix: true,
            comp_result: String::new(),
            split_duration: 120.0,
            split_points: "30, 60, 90".into(),
            est_video_kbps: 5000.0,
            est_audio_kbps: 192.0,
            look_tokens: "90cw,denoise=light".into(),
            volume_expr: "+3dB".into(),
            mux_stem: "Series Ep01".into(),
            mux_audio_mode: "by_language".into(),
            mux_audio_label: "ja".into(),
            mux_sub_mode: "by_language".into(),
            mux_sub_label: "en".into(),
            mux_in_dir: String::new(),
            mux_out_dir: String::new(),
        }
    }
}

impl WizApp {
    pub(super) fn render_donor_tools_panel(&mut self, ui: &mut egui::Ui) {
        let t = self.current_tokens();
        theme::section_header(
            ui,
            t,
            "Quick Outputs, Compositing, Split & Stream Cleanup",
            "Pure-Rust workflows for GIF/Boomerang/Loop/Thumbnail, PiP & Grid Stacks, Multi-Part Split, Look & Volume, and Smart Remux Naming.",
        );
        ui.add_space(6.0);

        // 1. Quick Outputs
        theme::card_frame(t).show(ui, |ui| {
            ui.label(
                RichText::new("Quick Outputs (GIF / Boomerang / Loop / Thumbnail)")
                    .size(t.font_size)
                    .family(FontFamily::Name("SemiBold".into()))
                    .color(t.text),
            );
            ui.horizontal(|ui| {
                ui.add(
                    egui::TextEdit::singleline(&mut self.donor_tools.quick_spec)
                        .hint_text("gif=12:640 · boomerang,loop=2 · thumb=3.5")
                        .desired_width(320.0),
                );
                if ui
                    .button("Build Plan")
                    .on_hover_cursor(CursorIcon::PointingHand)
                    .clicked()
                {
                    self.donor_tools.quick_result =
                        match parse_quick_mode(&self.donor_tools.quick_spec) {
                            Ok(spec) => spec.ffmpeg_args.join(" "),
                            Err(e) => e.message,
                        };
                }
            });
            if !self.donor_tools.quick_result.is_empty() {
                ui.label(
                    RichText::new(&self.donor_tools.quick_result)
                        .family(FontFamily::Monospace)
                        .size(t.font_size - 2.0)
                        .color(t.text_dim),
                );
            }
        });
        ui.add_space(6.0);

        // 2. Compositing
        theme::card_frame(t).show(ui, |ui| {
            ui.label(
                RichText::new("Multi-Input Compositing (Overlay / PiP / Side-by-Side / 2x2 Grid)")
                    .size(t.font_size)
                    .family(FontFamily::Name("SemiBold".into()))
                    .color(t.text),
            );
            ui.horizontal_wrapped(|ui| {
                for m in ["pip", "overlay", "hstack", "vstack", "xstack"] {
                    if ui
                        .selectable_label(self.donor_tools.comp_mode == m, m)
                        .on_hover_cursor(CursorIcon::PointingHand)
                        .clicked()
                    {
                        self.donor_tools.comp_mode = m.into();
                    }
                }
                ui.separator();
                for c in ["tl", "tr", "bl", "br", "center"] {
                    if ui
                        .selectable_label(self.donor_tools.comp_corner == c, c)
                        .on_hover_cursor(CursorIcon::PointingHand)
                        .clicked()
                    {
                        self.donor_tools.comp_corner = c.into();
                    }
                }
                ui.checkbox(&mut self.donor_tools.comp_audio_mix, "Mix audio")
                    .on_hover_cursor(CursorIcon::PointingHand);
                if ui
                    .button("Preview Filtergraph")
                    .on_hover_cursor(CursorIcon::PointingHand)
                    .clicked()
                {
                    self.donor_tools.comp_result = build_composite_filter_graph(
                        &self.donor_tools.comp_mode,
                        &self.donor_tools.comp_corner,
                        24,
                        self.donor_tools.comp_scale,
                        self.donor_tools.comp_opacity,
                        self.donor_tools.comp_audio_mix,
                    )
                    .unwrap_or_else(|e| e.message);
                }
            });
            if !self.donor_tools.comp_result.is_empty() {
                ui.label(
                    RichText::new(&self.donor_tools.comp_result)
                        .family(FontFamily::Monospace)
                        .size(t.font_size - 2.0)
                        .color(t.text_dim),
                );
            }
        });
        ui.add_space(6.0);

        // 3. Multi-Part Split, Size Estimator, Look & Volume
        theme::card_frame(t).show(ui, |ui| {
            ui.label(
                RichText::new("Multi-Part Split, Output Size Estimator, Picture Look & Volume")
                    .size(t.font_size)
                    .family(FontFamily::Name("SemiBold".into()))
                    .color(t.text),
            );
            let pts: Vec<f64> = self
                .donor_tools
                .split_points
                .split(',')
                .filter_map(|s| s.trim().parse::<f64>().ok())
                .collect();
            let ranges = split_ranges_from_points(self.donor_tools.split_duration, &pts);
            let est = estimate_output_bytes(
                self.donor_tools.split_duration,
                self.donor_tools.est_video_kbps,
                self.donor_tools.est_audio_kbps,
            );
            let look_summary =
                parse_look_summary(&self.donor_tools.look_tokens).unwrap_or_else(|e| e.message);
            let vol_text = parse_volume(&self.donor_tools.volume_expr)
                .map(|v| format!("{v:.4}x"))
                .unwrap_or_else(|e| e.message);
            ui.horizontal(|ui| {
                ui.label("Duration (s):");
                ui.add(egui::DragValue::new(&mut self.donor_tools.split_duration).speed(1.0));
                ui.label("Splits:");
                ui.add(
                    egui::TextEdit::singleline(&mut self.donor_tools.split_points)
                        .desired_width(140.0),
                );
                ui.label(format!(
                    "{} parts · Est. {}",
                    ranges.len(),
                    theme::format_bytes(est)
                ));
            });
            ui.horizontal(|ui| {
                ui.label("Look:");
                ui.add(
                    egui::TextEdit::singleline(&mut self.donor_tools.look_tokens)
                        .desired_width(200.0),
                );
                ui.label("Volume:");
                ui.add(
                    egui::TextEdit::singleline(&mut self.donor_tools.volume_expr)
                        .desired_width(90.0),
                );
                ui.label(format!("→ {look_summary} · Gain: {vol_text}"));
            });
        });
        ui.add_space(6.0);

        // 4. Smart Cleanup Naming & Recursion Guard
        theme::card_frame(t).show(ui, |ui| {
            ui.label(
                RichText::new("Smart Remux Naming & Output-Folder Safety Guard")
                    .size(t.font_size)
                    .family(FontFamily::Name("SemiBold".into()))
                    .color(t.text),
            );
            let suffix = selection_suffix(
                &self.donor_tools.mux_audio_mode,
                &self.donor_tools.mux_audio_label,
                &self.donor_tools.mux_sub_mode,
                &self.donor_tools.mux_sub_label,
            );
            let clean = sanitize_filename_part(&self.donor_tools.mux_stem, "output");
            ui.horizontal(|ui| {
                ui.label("Stem:");
                ui.add(
                    egui::TextEdit::singleline(&mut self.donor_tools.mux_stem).desired_width(160.0),
                );
                ui.label("Audio lang:");
                ui.add(
                    egui::TextEdit::singleline(&mut self.donor_tools.mux_audio_label)
                        .desired_width(60.0),
                );
                ui.label("Sub lang:");
                ui.add(
                    egui::TextEdit::singleline(&mut self.donor_tools.mux_sub_label)
                        .desired_width(60.0),
                );
                ui.label(
                    RichText::new(format!("{clean} {suffix}.mkv"))
                        .family(FontFamily::Monospace)
                        .color(t.focus),
                );
            });
            if !self.donor_tools.mux_in_dir.is_empty() && !self.donor_tools.mux_out_dir.is_empty() {
                let safe = is_safe_output_folder(
                    &self.donor_tools.mux_in_dir,
                    &self.donor_tools.mux_out_dir,
                );
                theme::status_pill(
                    ui,
                    t,
                    if safe {
                        "Output folder safe"
                    } else {
                        "Unsafe: inside input folder"
                    },
                    if safe {
                        theme::Tone::Success
                    } else {
                        theme::Tone::Danger
                    },
                );
            }
        });
    }
}
