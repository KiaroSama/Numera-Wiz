//! Effect Controls (split inspector + mini keyframe timeline) and Properties panel.

use crate::{WizApp, studio_engine::BlendMode, theme::Tokens};
use eframe::egui::{self, Color32, RichText, Stroke, pos2, vec2};

impl WizApp {
    pub(crate) fn render_ext_effect_controls(&mut self, ui: &mut egui::Ui, t: Tokens) {
        let Some(clip_id) = self.studio.primary_selected() else {
            ui.centered_and_justified(|ui| {
                ui.label(RichText::new("Select a clip to edit effect controls.").color(t.text_dim));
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
        let mut p = self.studio.props_of(clip_id);
        let mut changed = false;
        let full = ui.available_rect_before_wrap();
        let left_w = (full.width() * 0.54).clamp(220.0, 560.0);

        ui.horizontal(|ui| {
            ui.allocate_ui_with_layout(
                vec2(left_w, full.height()),
                egui::Layout::top_down(egui::Align::Min),
                |ui| {
                    ui.label(
                        RichText::new(format!("Main Edit · {clip_name}"))
                            .strong()
                            .size(11.5),
                    );
                    ui.separator();
                    egui::ScrollArea::vertical()
                        .id_salt("nw-ec-scroll")
                        .show(ui, |ui| {
                            egui::CollapsingHeader::new("fx  Motion")
                                .default_open(true)
                                .show(ui, |ui| {
                                    ui.horizontal(|ui| {
                                        ui.label("Position");
                                        changed |= ui
                                            .add(egui::DragValue::new(&mut p.pos_x).speed(1.0))
                                            .changed();
                                        changed |= ui
                                            .add(egui::DragValue::new(&mut p.pos_y).speed(1.0))
                                            .changed();
                                    });
                                    ui.horizontal(|ui| {
                                        ui.label("Scale");
                                        changed |= ui
                                            .add(
                                                egui::DragValue::new(&mut p.scale)
                                                    .range(1.0..=800.0)
                                                    .suffix(" %"),
                                            )
                                            .changed();
                                        changed |=
                                            ui.checkbox(&mut p.uniform_scale, "Uniform").changed();
                                    });
                                    ui.horizontal(|ui| {
                                        ui.label("Rotation");
                                        changed |= ui
                                            .add(
                                                egui::DragValue::new(&mut p.rotation)
                                                    .range(-360.0..=360.0)
                                                    .suffix("°"),
                                            )
                                            .changed();
                                    });
                                });
                            egui::CollapsingHeader::new("fx  Opacity")
                                .default_open(true)
                                .show(ui, |ui| {
                                    ui.horizontal(|ui| {
                                        ui.label("Opacity");
                                        changed |= ui
                                            .add(
                                                egui::Slider::new(&mut p.opacity, 0.0..=100.0)
                                                    .suffix("%"),
                                            )
                                            .changed();
                                    });
                                    ui.horizontal(|ui| {
                                        ui.label("Blend Mode");
                                        egui::ComboBox::from_id_salt("nw-ec-blend")
                                            .selected_text(p.blend.label())
                                            .show_ui(ui, |ui| {
                                                for b in BlendMode::ALL {
                                                    if ui
                                                        .selectable_value(
                                                            &mut p.blend,
                                                            b,
                                                            b.label(),
                                                        )
                                                        .clicked()
                                                    {
                                                        changed = true;
                                                    }
                                                }
                                            });
                                    });
                                });
                            egui::CollapsingHeader::new("fx  Time Remapping")
                                .default_open(true)
                                .show(ui, |ui| {
                                    ui.horizontal(|ui| {
                                        ui.label("Speed");
                                        changed |= ui
                                            .add(
                                                egui::DragValue::new(&mut p.speed_pct)
                                                    .range(5.0..=1600.0)
                                                    .suffix(" %"),
                                            )
                                            .changed();
                                        changed |= ui.checkbox(&mut p.reverse, "Reverse").changed();
                                    });
                                });
                            egui::CollapsingHeader::new("fx  Audio Volume")
                                .default_open(true)
                                .show(ui, |ui| {
                                    ui.horizontal(|ui| {
                                        ui.label("Level");
                                        changed |= ui
                                            .add(
                                                egui::Slider::new(&mut p.gain_db, -60.0..=15.0)
                                                    .suffix(" dB"),
                                            )
                                            .changed();
                                    });
                                    ui.horizontal(|ui| {
                                        ui.label("Pan");
                                        changed |= ui
                                            .add(egui::Slider::new(&mut p.pan, -100.0..=100.0))
                                            .changed();
                                    });
                                });
                            let mut remove_idx = None;
                            for (i, fx) in p.effects.iter_mut().enumerate() {
                                ui.horizontal(|ui| {
                                    changed |= ui.checkbox(&mut fx.enabled, "").changed();
                                    ui.label(RichText::new(format!("fx  {}", fx.name)).strong());
                                    if ui.small_button("×").clicked() {
                                        remove_idx = Some(i);
                                    }
                                });
                                changed |= ui
                                    .add(
                                        egui::Slider::new(&mut fx.intensity, 0.0..=100.0)
                                            .text("Mix"),
                                    )
                                    .changed();
                            }
                            if let Some(i) = remove_idx {
                                p.effects.remove(i);
                                changed = true;
                            }
                        });
                },
            );
            ui.separator();
            let rest_w = (ui.available_width() - 4.0).max(80.0);
            let (kf_r, _) = ui
                .allocate_exact_size(vec2(rest_w, full.height().max(120.0)), egui::Sense::hover());
            let painter = ui.painter();
            painter.rect_filled(
                kf_r,
                egui::CornerRadius::ZERO,
                Color32::from_rgb(0x16, 0x16, 0x18),
            );
            for sec in 0..=4 {
                let x = egui::lerp(kf_r.min.x + 8.0..=kf_r.max.x - 8.0, sec as f32 / 4.0);
                painter.line_segment(
                    [pos2(x, kf_r.min.y), pos2(x, kf_r.min.y + 18.0)],
                    Stroke::new(1.0, Color32::from_gray(75)),
                );
                painter.text(
                    pos2(x + 2.0, kf_r.min.y + 3.0),
                    egui::Align2::LEFT_TOP,
                    format!("00:0{sec}:00"),
                    egui::FontId::proportional(9.5),
                    Color32::from_gray(150),
                );
            }
            let bar = egui::Rect::from_min_max(
                pos2(kf_r.min.x + 4.0, kf_r.min.y + 22.0),
                pos2(kf_r.max.x - 4.0, kf_r.min.y + 38.0),
            );
            painter.rect_filled(
                bar,
                egui::CornerRadius::same(2),
                Color32::from_rgb(0x1f, 0x4b, 0x6e),
            );
            let frac = (self.dock.playhead_frame as f32 / (24.0 * 26.75)).clamp(0.0, 1.0);
            let px = egui::lerp(kf_r.min.x + 8.0..=kf_r.max.x - 8.0, frac);
            painter.line_segment(
                [pos2(px, kf_r.min.y), pos2(px, kf_r.max.y)],
                Stroke::new(1.5, Color32::from_rgb(0x3a, 0x9b, 0xff)),
            );
        });
        if changed {
            self.studio.props_mut(clip_id).clone_from(&p);
            self.demo.program_tex = None;
            self.project_dirty = true;
        }
    }

    pub(crate) fn render_ext_properties(&mut self, ui: &mut egui::Ui, t: Tokens) {
        let Some(clip_id) = self.studio.primary_selected() else {
            ui.centered_and_justified(|ui| {
                ui.label(RichText::new("Select a clip to see its properties").color(t.text_dim));
            });
            return;
        };
        let clip = self.demo.clips.iter().find(|c| c.id == clip_id).copied();
        let Some(clip) = clip else {
            return;
        };
        let mut p = self.studio.props_of(clip_id);
        let mut dirty = false;
        egui::ScrollArea::vertical().show(ui, |ui| {
            ui.label(RichText::new(clip.name).strong().size(13.0));
            ui.label(
                RichText::new(format!(
                    "Start {:.2}s  ·  Duration {:.2}s",
                    clip.start_s, clip.duration_s
                ))
                .size(11.0)
                .color(t.text_dim),
            );
            ui.separator();
            ui.horizontal(|ui| {
                dirty |= ui.checkbox(&mut p.enabled, "Enabled").changed();
                dirty |= ui.checkbox(&mut p.linked, "Linked").changed();
                dirty |= ui.checkbox(&mut p.grouped, "Grouped").changed();
            });
            ui.add_space(4.0);
            ui.label(RichText::new("Transform").strong());
            ui.horizontal(|ui| {
                ui.label("Scale");
                dirty |= ui
                    .add(
                        egui::DragValue::new(&mut p.scale)
                            .range(1.0..=800.0)
                            .suffix("%"),
                    )
                    .changed();
                ui.label("Rot");
                dirty |= ui
                    .add(
                        egui::DragValue::new(&mut p.rotation)
                            .range(-360.0..=360.0)
                            .suffix("°"),
                    )
                    .changed();
            });
            ui.add(
                egui::Slider::new(&mut p.opacity, 0.0..=100.0)
                    .text("Opacity")
                    .suffix("%"),
            );
            ui.separator();
            ui.label(RichText::new("Audio").strong());
            dirty |= ui
                .add(
                    egui::Slider::new(&mut p.gain_db, -60.0..=15.0)
                        .text("Gain")
                        .suffix(" dB"),
                )
                .changed();
            ui.separator();
            ui.label(RichText::new(format!("Effects Applied: {}", p.effects.len())).strong());
            if ui.button("Add Color Grading").clicked() {
                p.color_grade_attached = true;
                dirty = true;
            }
        });
        if dirty {
            self.studio.props_mut(clip_id).clone_from(&p);
            self.demo.program_tex = None;
            self.project_dirty = true;
        }
    }
}
