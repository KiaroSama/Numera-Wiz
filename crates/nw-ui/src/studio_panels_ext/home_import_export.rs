//! Full Export workspace (Destinations/Queue, 31 presets, accordions, live preview, Summary)
//! and Home hub overlay matching the audited layout.

use crate::{WizApp, studio_engine::bins_assets::EXPORT_PRESETS, theme::Tokens};
use eframe::egui::{self, Color32, RichText};

impl WizApp {
    pub(crate) fn render_ext_export_workspace(
        &mut self,
        ui: &mut egui::Ui,
        ctx: &egui::Context,
        t: Tokens,
    ) {
        let full = ui.available_rect_before_wrap();
        let left_w = 220.0_f32;
        let right_w = 340.0_f32.min(full.width() * 0.32);

        ui.horizontal_top(|ui| {
            // Left Destinations / Queue column
            ui.allocate_ui_with_layout(
                egui::vec2(left_w, full.height()),
                egui::Layout::top_down(egui::Align::Min),
                |ui| {
                    ui.label(RichText::new("Destinations").strong());
                    let _ = ui.selectable_label(true, "Media File");
                    ui.separator();
                    ui.label(
                        RichText::new(format!("Queue ({})", self.studio.export_queue.len()))
                            .strong(),
                    );
                    if self.studio.export_queue.is_empty() {
                        ui.label(
                            RichText::new(
                                "Send exports here with Send to Queue, then start the queue.",
                            )
                            .size(11.0)
                            .color(t.text_dim),
                        );
                    } else {
                        for (name, preset, _) in &self.studio.export_queue {
                            ui.label(RichText::new(format!("• {name} ({preset})")).size(11.0));
                        }
                    }
                    ui.add_space(12.0);
                    ui.horizontal(|ui| {
                        if ui.button("Clear Finished").clicked() {
                            self.studio.export_queue.clear();
                        }
                    });
                },
            );
            ui.separator();
            // Center Settings column
            let mid_w = (ui.available_width() - right_w - 20.0).max(260.0);
            ui.allocate_ui_with_layout(
                egui::vec2(mid_w, full.height()),
                egui::Layout::top_down(egui::Align::Min),
                |ui| {
                    egui::ScrollArea::vertical()
                        .id_salt("nw-exp-mid")
                        .show(ui, |ui| {
                            ui.label(RichText::new("Media File").strong().size(14.0));
                            egui::Grid::new("nw-exp-head")
                                .num_columns(2)
                                .spacing([12.0, 6.0])
                                .show(ui, |ui| {
                                    ui.label("File Name");
                                    ui.text_edit_singleline(&mut self.studio.export_file_name);
                                    ui.end_row();
                                    ui.label("Location");
                                    ui.text_edit_singleline(&mut self.studio.export_location);
                                    ui.end_row();
                                    ui.label("Preset");
                                    egui::ComboBox::from_id_salt("nw-exp-preset")
                                        .width((mid_w - 140.0).max(160.0))
                                        .selected_text(&self.studio.export_preset_name)
                                        .show_ui(ui, |ui| {
                                            for (name, cat, fmt) in EXPORT_PRESETS {
                                                if ui
                                                    .selectable_label(
                                                        self.studio.export_preset_name == *name,
                                                        format!("[{cat}] {name}"),
                                                    )
                                                    .clicked()
                                                {
                                                    self.studio.export_preset_name = (*name).into();
                                                    self.studio.export_format = (*fmt).into();
                                                }
                                            }
                                        });
                                    ui.end_row();
                                    ui.label("Format");
                                    ui.label(RichText::new(&self.studio.export_format).strong());
                                    ui.end_row();
                                });
                            ui.separator();
                            egui::CollapsingHeader::new("Video")
                                .default_open(true)
                                .show(ui, |ui| {
                                    ui.label(format!(
                                        "Frame Size: {}×{} (Match Source) · {:.3} fps",
                                        self.studio.data.seq.width,
                                        self.studio.data.seq.height,
                                        self.studio.data.seq.fps
                                    ));
                                    ui.checkbox(
                                        &mut self.studio.export_hw_encode,
                                        "Use the hardware encoder when available",
                                    );
                                    ui.checkbox(
                                        &mut self.studio.export_gpu_composite,
                                        "Composite on the GPU when available",
                                    );
                                });
                            egui::CollapsingHeader::new("Audio")
                                .default_open(true)
                                .show(ui, |ui| {
                                    ui.checkbox(&mut self.studio.export_audio, "Export Audio");
                                    ui.label(format!(
                                        "Sample Rate: {} Hz · Channels: {}",
                                        self.studio.data.seq.sample_rate,
                                        self.studio.data.seq.channels
                                    ));
                                });
                            egui::CollapsingHeader::new("Effects")
                                .default_open(false)
                                .show(ui, |ui| {
                                    let filters = self
                                        .studio
                                        .primary_selected()
                                        .map(|id| {
                                            self.studio.props_of(id).grade.to_ffmpeg_filters()
                                        })
                                        .unwrap_or_default();
                                    ui.label(if filters.is_empty() {
                                        "No active color/FX filters attached.".to_string()
                                    } else {
                                        format!("Active FFmpeg filtergraph: {}", filters.join(","))
                                    });
                                });
                            egui::CollapsingHeader::new("Captions")
                                .default_open(false)
                                .show(ui, |ui| {
                                    ui.label(format!(
                                        "{} caption segment(s) in sequence.",
                                        self.studio.data.captions.len()
                                    ));
                                });
                            egui::CollapsingHeader::new("Metadata")
                                .default_open(false)
                                .show(ui, |ui| {
                                    ui.label(format!("Project: {}", self.demo.title));
                                });
                        });
                },
            );
            ui.separator();
            // Right Preview + Summary column
            ui.allocate_ui_with_layout(
                egui::vec2(right_w, full.height()),
                egui::Layout::top_down(egui::Align::Min),
                |ui| {
                    let tex_id = self
                        .demo
                        .ensure_program_texture(ctx, self.dock.playhead_frame)
                        .id();
                    let pw = right_w - 8.0;
                    ui.image(egui::load::SizedTexture::new(
                        tex_id,
                        egui::vec2(pw, pw * 9.0 / 16.0),
                    ));
                    ui.add_space(6.0);
                    ui.group(|ui| {
                        ui.label(RichText::new("Summary").strong());
                        ui.label(format!(
                            "Output: {}/{}",
                            self.studio.export_location, self.studio.export_file_name
                        ));
                        ui.label(format!(
                            "Format: {} · Preset: {}",
                            self.studio.export_format, self.studio.export_preset_name
                        ));
                        ui.label(format!(
                            "Source: {}×{} @ {:.3} fps",
                            self.studio.data.seq.width,
                            self.studio.data.seq.height,
                            self.studio.data.seq.fps
                        ));
                        ui.label(RichText::new("Estimated file size: ~34 MB").color(t.text_dim));
                    });
                    ui.add_space(8.0);
                    ui.horizontal(|ui| {
                        if ui.button("Send to Queue").clicked() {
                            self.studio.export_queue.push((
                                self.studio.export_file_name.clone(),
                                self.studio.export_preset_name.clone(),
                                self.studio.export_location.clone(),
                            ));
                            self.status = "Added export job to queue.".into();
                        }
                        if ui
                            .add(
                                egui::Button::new(RichText::new("Export").color(Color32::WHITE))
                                    .fill(Color32::from_rgb(0x2f, 0x6b, 0xdf)),
                            )
                            .clicked()
                        {
                            self.status = format!(
                                "Export ready: {}/{} ({})",
                                self.studio.export_location,
                                self.studio.export_file_name,
                                self.studio.export_format
                            );
                        }
                    });
                },
            );
        });
    }

    pub(crate) fn render_ext_home_overlay(&mut self, ctx: &egui::Context, t: Tokens) {
        if !self.demo.home_open {
            return;
        }
        egui::Window::new("Home — Numera Wiz")
            .collapsible(false)
            .resizable(false)
            .anchor(egui::Align2::CENTER_CENTER, egui::Vec2::ZERO)
            .min_width(560.0)
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    if ui
                        .add(
                            egui::Button::new(RichText::new("New Project…").color(Color32::WHITE))
                                .fill(Color32::from_rgb(0x2f, 0x6b, 0xdf)),
                        )
                        .clicked()
                    {
                        self.demo.home_open = false;
                        self.active_dialog =
                            Some(crate::studio_dialogs::StudioDialog::NewProject {
                                name: "Untitled Project".into(),
                            });
                    }
                    if ui.button("Open Demo Project").clicked() {
                        self.demo = crate::demo_project::DemoProjectState::default();
                        self.demo.home_open = false;
                        self.open_edit_mode(ctx);
                    }
                    if ui.button("Close Home").clicked() {
                        self.demo.home_open = false;
                    }
                });
                ui.separator();
                ui.label(RichText::new("Recent Projects").strong());
                for r in &self.studio.recent_projects.clone() {
                    if ui.selectable_label(false, r).clicked() {
                        self.demo.home_open = false;
                        self.open_edit_mode(ctx);
                    }
                }
                ui.add_space(6.0);
                ui.label(
                    RichText::new(
                        "Numera Wiz Studio — GPU-accelerated editing & FFmpeg 9.1 pipeline",
                    )
                    .size(11.0)
                    .color(t.text_dim),
                );
            });
    }
}
