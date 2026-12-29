//! Live 6-accordion Color Grading panel (with gradient sliders) and ITU-R BT.709 Video Scopes.

use crate::{
    WizApp,
    studio_engine::{ColorGrade, ScopeMode, ScopesSnapshot},
    theme::Tokens,
};
use eframe::egui::{self, Color32, CornerRadius, Rect, RichText, Sense, Stroke, pos2, vec2};

fn toggle_pill(ui: &mut egui::Ui, on: &mut bool) -> bool {
    let (r, resp) = ui.allocate_exact_size(vec2(28.0, 14.0), Sense::click());
    if resp.clicked() {
        *on = !*on;
    }
    let fill = if *on {
        Color32::from_rgb(0x2f, 0x6b, 0xdf)
    } else {
        Color32::from_rgb(0x46, 0x46, 0x49)
    };
    ui.painter().rect_filled(r, CornerRadius::same(7), fill);
    let kx = if *on { r.max.x - 7.0 } else { r.min.x + 7.0 };
    ui.painter()
        .circle_filled(pos2(kx, r.center().y), 5.0, Color32::WHITE);
    resp.clicked()
}

fn gradient_slider(
    ui: &mut egui::Ui,
    label: &str,
    val: &mut f32,
    range: std::ops::RangeInclusive<f32>,
    c_left: Color32,
    c_right: Color32,
) -> bool {
    let mut changed = false;
    ui.horizontal(|ui| {
        ui.allocate_ui_with_layout(
            vec2(88.0, 18.0),
            egui::Layout::left_to_right(egui::Align::Center),
            |ui| {
                ui.label(RichText::new(label).size(11.5));
            },
        );
        let avail = (ui.available_width() - 48.0).max(60.0);
        let (r, resp) = ui.allocate_exact_size(vec2(avail, 16.0), Sense::click_and_drag());
        let lo = *range.start();
        let hi = *range.end();
        let track = Rect::from_min_max(
            pos2(r.min.x, r.center().y - 1.5),
            pos2(r.max.x, r.center().y + 1.5),
        );
        let steps = 16;
        for i in 0..steps {
            let t0 = i as f32 / steps as f32;
            let t1 = (i + 1) as f32 / steps as f32;
            let seg = Rect::from_min_max(
                pos2(egui::lerp(track.min.x..=track.max.x, t0), track.min.y),
                pos2(egui::lerp(track.min.x..=track.max.x, t1), track.max.y),
            );
            let c = Color32::from_rgb(
                egui::lerp(f32::from(c_left.r())..=f32::from(c_right.r()), t0) as u8,
                egui::lerp(f32::from(c_left.g())..=f32::from(c_right.g()), t0) as u8,
                egui::lerp(f32::from(c_left.b())..=f32::from(c_right.b()), t0) as u8,
            );
            ui.painter().rect_filled(seg, CornerRadius::ZERO, c);
        }
        if (resp.dragged() || resp.clicked())
            && let Some(p) = resp.interact_pointer_pos()
        {
            let frac = ((p.x - track.min.x) / track.width().max(1.0)).clamp(0.0, 1.0);
            *val = lo + frac * (hi - lo);
            changed = true;
        }
        let frac = ((*val - lo) / (hi - lo).max(0.001)).clamp(0.0, 1.0);
        let kx = egui::lerp(track.min.x..=track.max.x, frac);
        ui.painter().circle_filled(
            pos2(kx, r.center().y),
            5.5,
            Color32::from_rgb(0x1e, 0x1e, 0x20),
        );
        ui.painter().circle_stroke(
            pos2(kx, r.center().y),
            5.5,
            Stroke::new(1.2, Color32::from_gray(215)),
        );
        ui.allocate_ui_with_layout(
            vec2(40.0, 18.0),
            egui::Layout::right_to_left(egui::Align::Center),
            |ui| {
                ui.label(
                    RichText::new(format!("{val:.1}"))
                        .size(11.0)
                        .color(Color32::from_rgb(0x40, 0x96, 0xf3)),
                );
            },
        );
    });
    changed
}

impl WizApp {
    pub(crate) fn render_ext_color_grading(&mut self, ui: &mut egui::Ui, t: Tokens) {
        let Some(clip_id) = self.studio.primary_selected() else {
            ui.centered_and_justified(|ui| {
                ui.label(RichText::new("(no clip selected)").color(t.text_dim));
            });
            return;
        };
        let clip_name = self
            .demo
            .clips
            .iter()
            .find(|c| c.id == clip_id)
            .map(|c| c.name)
            .unwrap_or("Clip");
        let attached = self.studio.props_of(clip_id).color_grade_attached;
        ui.horizontal(|ui| {
            ui.label(
                RichText::new(format!("Master · {clip_name}"))
                    .strong()
                    .size(12.0),
            );
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if attached && ui.small_button("Reset").clicked() {
                    let p = self.studio.props_mut(clip_id);
                    p.grade = ColorGrade::default();
                    self.studio.record("Reset Color Grading");
                    self.project_dirty = true;
                }
            });
        });
        ui.separator();
        if !attached {
            if ui
                .add(
                    egui::Button::new("Add Color Grading to clip")
                        .fill(Color32::from_rgb(0x2a, 0x2a, 0x2d)),
                )
                .clicked()
            {
                self.studio.apply_color_grade_to_selected();
                self.project_dirty = true;
            }
            return;
        }
        let mut g = self.studio.props_of(clip_id).grade;
        let mut dirty = false;
        let neutral_l = Color32::from_gray(85);
        let neutral_r = Color32::from_gray(145);

        egui::ScrollArea::vertical().show(ui, |ui| {
            let mut h_basic = g.basic_on;
            ui.horizontal(|ui| {
                ui.label(RichText::new("Basic Correction").strong());
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    dirty |= toggle_pill(ui, &mut h_basic);
                });
            });
            g.basic_on = h_basic;
            ui.horizontal(|ui| {
                ui.label(RichText::new("Input LUT").size(11.0).color(t.text_dim));
                egui::ComboBox::from_id_salt("nw-cg-lut")
                    .selected_text(g.input_lut.as_str())
                    .show_ui(ui, |ui| {
                        for lut in [
                            "None",
                            "Rec.709 Film Print",
                            "Warm Sunset",
                            "Cool Cinema",
                            "High Contrast B&W",
                        ] {
                            if ui
                                .selectable_value(&mut g.input_lut, lut.into(), lut)
                                .clicked()
                            {
                                dirty = true;
                            }
                        }
                    });
            });
            dirty |= gradient_slider(
                ui,
                "Temperature",
                &mut g.temperature,
                -100.0..=100.0,
                Color32::from_rgb(66, 148, 240),
                Color32::from_rgb(245, 166, 35),
            );
            dirty |= gradient_slider(
                ui,
                "Tint",
                &mut g.tint,
                -100.0..=100.0,
                Color32::from_rgb(76, 195, 110),
                Color32::from_rgb(225, 86, 195),
            );
            dirty |= gradient_slider(
                ui,
                "Saturation",
                &mut g.saturation,
                0.0..=200.0,
                Color32::from_gray(110),
                Color32::from_rgb(240, 100, 120),
            );
            dirty |= gradient_slider(
                ui,
                "Exposure",
                &mut g.exposure,
                -4.0..=4.0,
                neutral_l,
                neutral_r,
            );
            dirty |= gradient_slider(
                ui,
                "Contrast",
                &mut g.contrast,
                -100.0..=100.0,
                neutral_l,
                neutral_r,
            );
            dirty |= gradient_slider(
                ui,
                "Highlights",
                &mut g.highlights,
                -100.0..=100.0,
                neutral_l,
                neutral_r,
            );
            dirty |= gradient_slider(
                ui,
                "Shadows",
                &mut g.shadows,
                -100.0..=100.0,
                neutral_l,
                neutral_r,
            );
            dirty |= gradient_slider(
                ui,
                "Whites",
                &mut g.whites,
                -100.0..=100.0,
                neutral_l,
                neutral_r,
            );
            dirty |= gradient_slider(
                ui,
                "Blacks",
                &mut g.blacks,
                -100.0..=100.0,
                neutral_l,
                neutral_r,
            );
            ui.separator();

            egui::CollapsingHeader::new("Creative")
                .default_open(false)
                .show(ui, |ui| {
                    dirty |= toggle_pill(ui, &mut g.creative_on);
                    dirty |= gradient_slider(
                        ui,
                        "Faded Film",
                        &mut g.faded_film,
                        0.0..=100.0,
                        neutral_l,
                        neutral_r,
                    );
                    dirty |= gradient_slider(
                        ui,
                        "Sharpen",
                        &mut g.sharpen,
                        -50.0..=100.0,
                        neutral_l,
                        neutral_r,
                    );
                    dirty |= gradient_slider(
                        ui,
                        "Vibrance",
                        &mut g.vibrance,
                        -100.0..=100.0,
                        neutral_l,
                        neutral_r,
                    );
                });
            egui::CollapsingHeader::new("Curves")
                .default_open(false)
                .show(ui, |ui| {
                    dirty |= toggle_pill(ui, &mut g.curves_on);
                    dirty |= gradient_slider(
                        ui,
                        "Midtone Gamma",
                        &mut g.gamma,
                        0.4..=2.4,
                        neutral_l,
                        neutral_r,
                    );
                });
            egui::CollapsingHeader::new("Color Wheels & Match")
                .default_open(false)
                .show(ui, |ui| {
                    dirty |= toggle_pill(ui, &mut g.wheels_on);
                    dirty |= gradient_slider(
                        ui,
                        "Shadows R",
                        &mut g.shadows_tint[0],
                        -0.4..=0.4,
                        Color32::from_rgb(40, 110, 140),
                        Color32::from_rgb(220, 90, 70),
                    );
                    dirty |= gradient_slider(
                        ui,
                        "Midtones R",
                        &mut g.midtones_tint[0],
                        -0.4..=0.4,
                        Color32::from_rgb(40, 110, 140),
                        Color32::from_rgb(220, 90, 70),
                    );
                    dirty |= gradient_slider(
                        ui,
                        "Highlights R",
                        &mut g.highlights_tint[0],
                        -0.4..=0.4,
                        Color32::from_rgb(40, 110, 140),
                        Color32::from_rgb(220, 90, 70),
                    );
                });
            egui::CollapsingHeader::new("HSL Secondary")
                .default_open(false)
                .show(ui, |ui| {
                    dirty |= toggle_pill(ui, &mut g.hsl_on);
                    dirty |= gradient_slider(
                        ui,
                        "Hue Center",
                        &mut g.hsl_hue_center,
                        0.0..=360.0,
                        Color32::from_rgb(240, 80, 80),
                        Color32::from_rgb(80, 80, 240),
                    );
                });
            egui::CollapsingHeader::new("Vignette")
                .default_open(false)
                .show(ui, |ui| {
                    dirty |= toggle_pill(ui, &mut g.vignette_on);
                    dirty |= gradient_slider(
                        ui,
                        "Amount",
                        &mut g.vignette_amount,
                        -5.0..=5.0,
                        Color32::from_gray(40),
                        Color32::from_gray(215),
                    );
                    dirty |= gradient_slider(
                        ui,
                        "Feather",
                        &mut g.vignette_feather,
                        0.0..=100.0,
                        neutral_l,
                        neutral_r,
                    );
                });
            let chain = g.to_ffmpeg_filters();
            if !chain.is_empty() {
                ui.add_space(6.0);
                ui.label(
                    RichText::new(format!("FFmpeg: {}", chain.join(",")))
                        .size(10.0)
                        .color(t.text_dim),
                );
            }
        });
        if dirty {
            self.studio.props_mut(clip_id).grade = g;
            self.studio.scopes_cache = None;
            self.demo.program_tex = None;
            self.project_dirty = true;
        }
    }

    pub(crate) fn render_ext_video_scopes(&mut self, ui: &mut egui::Ui, _t: Tokens) {
        let time_s = (self.dock.playhead_frame as f32 / 24.0)
            .clamp(0.0, crate::demo_project::DEMO_SEQ_DURATION_S);
        let (scene, local_t) = self.demo.active_scene_at(time_s);
        let grade = self
            .studio
            .primary_selected()
            .map(|id| self.studio.props_of(id))
            .filter(|p| p.color_grade_attached)
            .map(|p| p.grade)
            .unwrap_or_default();
        let key =
            grade.hash_key() ^ ((local_t * 12.0).round() as u64).wrapping_mul(31) ^ (scene as u64);
        let snap = if let Some((cached_k, s)) = &self.studio.scopes_cache {
            if *cached_k == key {
                s.clone()
            } else {
                let mut img = crate::demo_video::render_scene_image(scene, 160, 90, local_t);
                grade.apply_to_image(&mut img);
                let s = ScopesSnapshot::from_image(&img);
                self.studio.scopes_cache = Some((key, s.clone()));
                s
            }
        } else {
            let mut img = crate::demo_video::render_scene_image(scene, 160, 90, local_t);
            grade.apply_to_image(&mut img);
            let s = ScopesSnapshot::from_image(&img);
            self.studio.scopes_cache = Some((key, s.clone()));
            s
        };

        let avail = ui.available_size();
        let plot_h = (avail.y - 26.0).max(80.0);
        let (r, _) = ui.allocate_exact_size(vec2(avail.x, plot_h), Sense::hover());
        let p = ui.painter();
        p.rect_filled(r, CornerRadius::ZERO, Color32::from_rgb(0x0a, 0x0a, 0x0c));
        for pct in [0.0, 0.25, 0.5, 0.75, 1.0] {
            let y = egui::lerp(r.max.y - 6.0..=r.min.y + 6.0, pct);
            p.line_segment(
                [pos2(r.min.x + 22.0, y), pos2(r.max.x - 22.0, y)],
                Stroke::new(0.6, Color32::from_gray(42)),
            );
            p.text(
                pos2(r.min.x + 4.0, y),
                egui::Align2::LEFT_CENTER,
                format!("{}", (pct * 100.0) as u32),
                egui::FontId::proportional(9.0),
                Color32::from_gray(130),
            );
        }
        let inner = Rect::from_min_max(
            pos2(r.min.x + 24.0, r.min.y + 8.0),
            pos2(r.max.x - 24.0, r.max.y - 8.0),
        );
        match self.studio.scope_mode {
            ScopeMode::RgbParade => {
                let third = inner.width() / 3.0;
                for (ch, data, col) in [
                    (0, &snap.r_parade, Color32::from_rgb(235, 65, 65)),
                    (1, &snap.g_parade, Color32::from_rgb(70, 215, 85)),
                    (2, &snap.b_parade, Color32::from_rgb(70, 145, 250)),
                ] {
                    let x0 = inner.min.x + ch as f32 * third + 4.0;
                    let w = (third - 8.0).max(1.0);
                    for (i, [lo, hi]) in data.iter().enumerate() {
                        let x = x0 + (i as f32 / snap.cols.max(1) as f32) * w;
                        let y_lo = egui::lerp(inner.max.y..=inner.min.y, f32::from(*lo) / 255.0);
                        let y_hi = egui::lerp(inner.max.y..=inner.min.y, f32::from(*hi) / 255.0);
                        p.line_segment([pos2(x, y_lo), pos2(x, y_hi)], Stroke::new(1.2, col));
                    }
                }
            }
            ScopeMode::Waveform => {
                for (i, [lo, hi]) in snap.luma_min_max.iter().enumerate() {
                    let x = inner.min.x + (i as f32 / snap.cols.max(1) as f32) * inner.width();
                    let y_lo = egui::lerp(inner.max.y..=inner.min.y, f32::from(*lo) / 255.0);
                    let y_hi = egui::lerp(inner.max.y..=inner.min.y, f32::from(*hi) / 255.0);
                    p.line_segment(
                        [pos2(x, y_lo), pos2(x, y_hi)],
                        Stroke::new(1.3, Color32::from_rgb(130, 225, 190)),
                    );
                }
            }
            ScopeMode::Histogram => {
                let max_c = snap
                    .hist_r
                    .iter()
                    .chain(&snap.hist_g)
                    .chain(&snap.hist_b)
                    .copied()
                    .max()
                    .unwrap_or(1)
                    .max(1) as f32;
                let bw = inner.width() / 64.0;
                for i in 0..64 {
                    for (hist, col) in [
                        (
                            &snap.hist_r,
                            Color32::from_rgba_unmultiplied(235, 65, 65, 140),
                        ),
                        (
                            &snap.hist_g,
                            Color32::from_rgba_unmultiplied(70, 215, 85, 140),
                        ),
                        (
                            &snap.hist_b,
                            Color32::from_rgba_unmultiplied(70, 145, 250, 140),
                        ),
                    ] {
                        let h = (hist[i] as f32 / max_c) * inner.height();
                        let x = inner.min.x + i as f32 * bw;
                        p.rect_filled(
                            Rect::from_min_max(pos2(x, inner.max.y - h), pos2(x + bw, inner.max.y)),
                            CornerRadius::ZERO,
                            col,
                        );
                    }
                }
            }
            ScopeMode::Vectorscope => {
                let rad = inner.width().min(inner.height()) * 0.45;
                let c = inner.center();
                p.circle_stroke(c, rad, Stroke::new(0.9, Color32::from_gray(75)));
                p.circle_stroke(c, rad * 0.5, Stroke::new(0.6, Color32::from_gray(50)));
                for (u, v) in &snap.uv_points {
                    let px = c.x + (f32::from(*u) / 100.0) * rad;
                    let py = c.y - (f32::from(*v) / 100.0) * rad;
                    p.circle_filled(pos2(px, py), 1.4, Color32::from_rgb(130, 230, 180));
                }
            }
        }
        ui.horizontal(|ui| {
            ui.label(
                RichText::new("Rec. 709")
                    .size(10.5)
                    .color(Color32::from_gray(170)),
            );
            ui.checkbox(&mut self.studio.scope_clamp, "Clamp Signal");
            egui::ComboBox::from_id_salt("nw-scope-mode")
                .selected_text(self.studio.scope_mode.label())
                .show_ui(ui, |ui| {
                    for m in ScopeMode::ALL {
                        ui.selectable_value(&mut self.studio.scope_mode, m, m.label());
                    }
                });
        });
    }
}
