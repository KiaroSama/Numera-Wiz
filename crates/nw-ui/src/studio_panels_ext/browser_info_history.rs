//! Interactive Markers (CRUD + CSV export), History (click-to-jump), Info, Metadata,
//! Media Browser, Libraries, and Effects quick-apply panels.

use crate::{WizApp, theme::Tokens};
use eframe::egui::{self, Color32, RichText};

impl WizApp {
    pub(crate) fn render_ext_markers(&mut self, ui: &mut egui::Ui, t: Tokens) {
        ui.horizontal(|ui| {
            ui.text_edit_singleline(&mut self.studio.marker_filter);
            if ui.small_button("+ Add").clicked() {
                self.studio.add_marker(
                    self.dock.playhead_frame,
                    format!("Marker {}", self.studio.data.markers.len() + 1),
                    String::new(),
                    "Comment",
                    Color32::from_rgb(76, 175, 80),
                    0,
                );
                self.project_dirty = true;
            }
            if ui.small_button("Copy CSV").clicked() {
                let csv = self.studio.export_markers_csv(self.studio.data.seq.fps);
                ui.ctx().copy_text(csv);
                self.status = "Copied markers as CSV.".into();
            }
        });
        ui.separator();
        let q = self.studio.marker_filter.trim().to_ascii_lowercase();
        let mut del_idx = None;
        let mut jump_to = None;
        egui::ScrollArea::vertical().show(ui, |ui| {
            for (i, m) in self.studio.data.markers.iter().enumerate() {
                if !q.is_empty()
                    && !m.name.to_ascii_lowercase().contains(&q)
                    && !m.comment.to_ascii_lowercase().contains(&q)
                {
                    continue;
                }
                ui.horizontal(|ui| {
                    ui.colored_label(m.color, "●");
                    if ui
                        .small_button(crate::demo_project::format_timecode_24(m.frame))
                        .clicked()
                    {
                        jump_to = Some(m.frame);
                    }
                    ui.label(RichText::new(&m.name).strong().size(11.5));
                    ui.label(RichText::new(&m.comment).size(11.0).color(t.text_dim));
                    if ui.small_button("×").clicked() {
                        del_idx = Some(i);
                    }
                });
            }
        });
        if let Some(f) = jump_to {
            self.dock.playhead_frame = f;
        }
        if let Some(i) = del_idx {
            self.studio.data.markers.remove(i);
            self.studio.record("Delete Marker");
            self.project_dirty = true;
        }
    }

    pub(crate) fn render_ext_history(&mut self, ui: &mut egui::Ui, t: Tokens) {
        let cursor = self.studio.history.cursor();
        let labels: Vec<String> = self
            .studio
            .history
            .entries()
            .iter()
            .map(|e| e.label.clone())
            .collect();
        let mut jump = None;
        ui.horizontal(|ui| {
            if ui
                .add_enabled(self.studio.history.can_undo(), egui::Button::new("Undo"))
                .clicked()
                && let Some(lbl) = self.studio.undo()
            {
                self.status = format!("Undid: {lbl}");
            }
            if ui
                .add_enabled(self.studio.history.can_redo(), egui::Button::new("Redo"))
                .clicked()
                && let Some(lbl) = self.studio.redo()
            {
                self.status = format!("Redid: {lbl}");
            }
        });
        ui.separator();
        egui::ScrollArea::vertical().show(ui, |ui| {
            for (i, lbl) in labels.iter().enumerate() {
                let is_cur = i == cursor;
                let text = if i > cursor {
                    RichText::new(lbl).color(t.text_dim)
                } else {
                    RichText::new(lbl)
                };
                if ui.selectable_label(is_cur, text).clicked() {
                    jump = Some(i);
                }
            }
        });
        if let Some(idx) = jump
            && let Some(lbl) = self.studio.jump_history(idx)
        {
            self.status = format!("History restored: {lbl}");
        }
    }

    pub(crate) fn render_ext_effects_quick(&mut self, ui: &mut egui::Ui, t: Tokens) {
        ui.horizontal(|ui| {
            ui.label("Search:");
            ui.text_edit_singleline(&mut self.studio.effects_search);
        });
        ui.separator();
        let q = self.studio.effects_search.trim().to_ascii_lowercase();
        let target = self.studio.primary_selected();
        let catalog: &[(&str, bool, &[&str])] = &[
            (
                "Video Transitions",
                true,
                &[
                    "Cross Dissolve",
                    "Additive Dissolve",
                    "Dip to Black",
                    "Dip to White",
                    "Film Dissolve",
                    "Blur Dissolve",
                    "Luma Fade",
                    "Wipe",
                    "Slide",
                ],
            ),
            (
                "Video Effects",
                false,
                &[
                    "Gaussian Blur",
                    "Sharpen",
                    "Color Grading",
                    "Crop",
                    "Transform",
                    "Vignette",
                    "Invert",
                    "Denoise",
                    "Ultra Key",
                ],
            ),
            (
                "Audio Transitions",
                true,
                &["Constant Power", "Constant Gain", "Exponential Fade"],
            ),
            (
                "Audio Effects",
                false,
                &[
                    "Parametric Equalizer",
                    "Dynamics",
                    "DeNoise",
                    "Limiter",
                    "Highpass",
                    "Lowpass",
                    "Reverb",
                ],
            ),
        ];
        egui::ScrollArea::vertical().show(ui, |ui| {
            for (cat, is_trans, items) in catalog {
                egui::CollapsingHeader::new(*cat)
                    .default_open(true)
                    .show(ui, |ui| {
                        for fx in *items {
                            if !q.is_empty() && !fx.to_ascii_lowercase().contains(&q) {
                                continue;
                            }
                            ui.horizontal(|ui| {
                                ui.label(RichText::new(*fx).size(11.5));
                                ui.label(RichText::new("32").size(9.5).color(t.text_dim));
                                ui.with_layout(
                                    egui::Layout::right_to_left(egui::Align::Center),
                                    |ui| {
                                        if ui
                                            .add_enabled(
                                                target.is_some(),
                                                egui::Button::new("Apply").small(),
                                            )
                                            .clicked()
                                            && let Some(id) = target
                                        {
                                            self.studio.attach_effect(id, *fx, *is_trans);
                                            self.project_dirty = true;
                                            self.status =
                                                format!("Applied '{fx}' to selected clip.");
                                        }
                                    },
                                );
                            });
                        }
                    });
            }
        });
    }

    pub(crate) fn render_ext_metadata_info(&mut self, ui: &mut egui::Ui, t: Tokens) {
        let seq = self.studio.data.seq.clone();
        egui::ScrollArea::vertical().show(ui, |ui| {
            ui.label(
                RichText::new(format!(
                    "Sequence: {} ({}×{} @ {:.3} fps)",
                    seq.name, seq.width, seq.height, seq.fps
                ))
                .strong(),
            );
            ui.label(format!(
                "Color Space: {} · Audio: {} Hz / {} ch",
                seq.color_space, seq.sample_rate, seq.channels
            ));
            ui.label(format!(
                "Playhead: {}",
                crate::demo_project::format_timecode_24(self.dock.playhead_frame)
            ));
            ui.separator();
            if let Some(id) = self.studio.primary_selected() {
                let p = self.studio.props_of(id);
                ui.label(
                    RichText::new(format!("Selected Clip ID: {id} ({})", p.label.name())).strong(),
                );
                ui.label(format!(
                    "Speed: {:.0}% · Opacity: {:.0}% · Gain: {:.1} dB",
                    p.speed_pct, p.opacity, p.gain_db
                ));
                ui.label(format!("Effects: {}", p.effects.len()));
                ui.label("Notes:");
                let mut notes = p.notes;
                if ui.text_edit_singleline(&mut notes).changed() {
                    self.studio.props_mut(id).notes = notes;
                }
            } else {
                ui.label(RichText::new("No clip selected.").color(t.text_dim));
            }
        });
    }

    pub(crate) fn render_ext_media_browser(&mut self, ui: &mut egui::Ui, t: Tokens) {
        ui.horizontal(|ui| {
            ui.label("Path:");
            ui.text_edit_singleline(&mut self.studio.media_browser_dir);
        });
        ui.separator();
        self.folder_controls(ui);
        ui.separator();
        #[cfg(not(target_arch = "wasm32"))]
        {
            if let Ok(rd) = std::fs::read_dir(&self.studio.media_browser_dir) {
                egui::ScrollArea::vertical().show(ui, |ui| {
                    for entry in rd.flatten().take(40) {
                        let name = entry.file_name().to_string_lossy().to_string();
                        ui.label(RichText::new(name).size(11.5));
                    }
                });
            } else {
                ui.label(
                    RichText::new("Enter a readable folder path to browse media.")
                        .color(t.text_dim),
                );
            }
        }
        #[cfg(target_arch = "wasm32")]
        ui.label(RichText::new("Local folder browsing runs on desktop builds.").color(t.text_dim));
    }
}
