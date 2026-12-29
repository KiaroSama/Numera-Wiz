//! Audio Track Mixer and Audio Clip Mixer vertical channel strips with pan, M/S/R, and live VU.

use crate::{WizApp, theme::Tokens};
use eframe::egui::{self, Color32, CornerRadius, Rect, RichText, Sense, pos2, vec2};

impl WizApp {
    pub(crate) fn render_ext_audio_mixer(&mut self, ui: &mut egui::Ui, t: Tokens) {
        let playing = self.dock.playing;
        let phase = (self.dock.playhead_frame as f32 * 0.25).sin().abs();
        egui::ScrollArea::horizontal().show(ui, |ui| {
            ui.horizontal_top(|ui| {
                let count = self.studio.data.tracks_audio.len();
                for i in 0..count {
                    let tr = &mut self.studio.data.tracks_audio[i];
                    let is_muted = tr.muted_or_hidden;
                    ui.group(|ui| {
                        ui.set_min_width(74.0);
                        ui.vertical_centered(|ui| {
                            ui.label(RichText::new(&tr.name).strong().size(11.5));
                            ui.label(RichText::new("Stereo").size(10.0).color(t.text_dim));
                            // Compact pan slider
                            ui.add(
                                egui::Slider::new(&mut tr.pan, -100.0..=100.0).show_value(false),
                            );
                            ui.label(
                                RichText::new(format!("P {:.0}", tr.pan))
                                    .size(10.0)
                                    .color(Color32::from_rgb(0x40, 0x96, 0xf3)),
                            );
                            ui.horizontal(|ui| {
                                if ui.selectable_label(tr.muted_or_hidden, "M").clicked() {
                                    tr.muted_or_hidden = !tr.muted_or_hidden;
                                    if i == 0 {
                                        self.dock.a1_muted = tr.muted_or_hidden;
                                    }
                                }
                                if ui.selectable_label(tr.solo, "S").clicked() {
                                    tr.solo = !tr.solo;
                                    if i == 0 {
                                        self.dock.a1_solo = tr.solo;
                                    }
                                }
                            });
                            let (fader_r, _) =
                                ui.allocate_exact_size(vec2(18.0, 110.0), Sense::hover());
                            let level = if playing && !is_muted {
                                ((tr.gain_db + 60.0) / 75.0 * (0.45 + 0.5 * phase)).clamp(0.0, 1.0)
                            } else {
                                0.0
                            };
                            ui.painter().rect_filled(
                                fader_r,
                                CornerRadius::same(2),
                                Color32::from_rgb(0x11, 0x11, 0x13),
                            );
                            let fill_h = fader_r.height() * level;
                            if fill_h > 1.0 {
                                ui.painter().rect_filled(
                                    Rect::from_min_max(
                                        pos2(fader_r.min.x + 2.0, fader_r.max.y - fill_h),
                                        pos2(fader_r.max.x - 2.0, fader_r.max.y),
                                    ),
                                    CornerRadius::ZERO,
                                    if level > 0.85 {
                                        Color32::from_rgb(235, 75, 65)
                                    } else {
                                        Color32::from_rgb(68, 195, 92)
                                    },
                                );
                            }
                            ui.add(
                                egui::Slider::new(&mut tr.gain_db, -60.0..=15.0)
                                    .vertical()
                                    .show_value(false),
                            );
                            ui.label(
                                RichText::new(format!("{:.1} dB", tr.gain_db))
                                    .size(10.0)
                                    .color(Color32::from_rgb(0x40, 0x96, 0xf3)),
                            );
                        });
                    });
                }
                // Master Mix strip
                ui.group(|ui| {
                    ui.set_min_width(78.0);
                    ui.vertical_centered(|ui| {
                        ui.label(RichText::new("Mix").strong().size(11.5));
                        ui.label(RichText::new("Master").size(10.0).color(t.text_dim));
                        ui.add_space(40.0);
                        ui.add(
                            egui::Slider::new(&mut self.studio.master_gain_db, -60.0..=15.0)
                                .vertical()
                                .show_value(false),
                        );
                        ui.label(
                            RichText::new(format!("{:.1} dB", self.studio.master_gain_db))
                                .size(10.0)
                                .color(Color32::from_rgb(0x40, 0x96, 0xf3)),
                        );
                    });
                });
            });
        });
    }
}
