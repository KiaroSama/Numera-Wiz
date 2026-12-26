//! Three-column Export Studio with live FFmpeg CLI preview.
use super::{WizApp, theme};
use eframe::egui::{self, CornerRadius, FontFamily, Margin, RichText, Stroke};
use nw_domain::formats::{FormatCategory, SUPPORTED_FORMATS};

impl WizApp {
    pub(super) fn export_studio_ui(&mut self, ui: &mut egui::Ui) {
        let t = self.current_tokens();
        let gap = t.gap as i8;
        egui::Panel::bottom("export-job-queue")
            .default_size(176.0)
            .resizable(true)
            .frame(theme::panel_frame(t, false).outer_margin(egui::Margin::symmetric(gap, gap)))
            .show(ui, |ui| self.jobs(ui));

        egui::Panel::left("export-source-summary")
            .default_size(270.0)
            .min_size(220.0)
            .resizable(true)
            .frame(theme::panel_frame(t, false).outer_margin(egui::Margin {
                left: gap,
                right: 0,
                top: gap,
                bottom: 0,
            }))
            .show(ui, |ui| {
                egui::ScrollArea::vertical()
                    .id_salt("export-left-scroll")
                    .show(ui, |ui| {
                        ui.label(
                            RichText::new("SOURCE & FORMATS")
                                .size((t.font_size - 2.0).max(10.0))
                                .family(FontFamily::Name("Bold".into()))
                                .color(t.text_faint),
                        );
                        ui.add_space(6.0);
                        if let Some(asset) = self.selected_asset() {
                            ui.label(
                                RichText::new(&asset.display_name)
                                    .size(t.font_size)
                                    .family(FontFamily::Name("SemiBold".into()))
                                    .color(t.text),
                            );
                            let size_label = asset
                                .identity
                                .bytes
                                .parse::<u64>()
                                .map(theme::format_bytes)
                                .unwrap_or_else(|_| format!("{} B", asset.identity.bytes));
                            ui.label(
                                RichText::new(format!(
                                    "{} streams · {size_label}",
                                    asset.probe.streams.len(),
                                ))
                                .size((t.font_size - 1.5).max(10.5))
                                .color(t.text_dim),
                            );
                        } else {
                            ui.label(
                                RichText::new("No media loaded")
                                    .size(t.font_size)
                                    .family(FontFamily::Name("SemiBold".into()))
                                    .color(t.text),
                            );
                            ui.label(
                                RichText::new("Drop a file onto the window or choose media to configure export settings.")
                                    .size((t.font_size - 1.5).max(10.5))
                                    .color(t.text_dim),
                            );
                            ui.add_space(6.0);
                            if theme::primary_button(
                                ui,
                                t,
                                self.intake_allowed(ui.ctx()),
                                "Choose media…",
                            )
                            .clicked()
                            {
                                self.choose_media(ui.ctx());
                            }
                        }
                        ui.separator();
                        ui.label(
                            RichText::new("Supported FFmpeg 9.1 Families")
                                .size((t.font_size - 1.0).max(11.0))
                                .family(FontFamily::Name("SemiBold".into()))
                                .color(t.text),
                        );
                        for (cat, label) in [
                            (FormatCategory::Video, "Video containers"),
                            (FormatCategory::Audio, "Audio formats"),
                            (FormatCategory::Image, "Still images"),
                            (FormatCategory::Subtitle, "Subtitles"),
                        ] {
                            let count = SUPPORTED_FORMATS
                                .iter()
                                .filter(|f| f.category == cat)
                                .count();
                            ui.label(
                                RichText::new(format!("• {label} ({count} families)"))
                                    .size((t.font_size - 1.5).max(10.5))
                                    .color(t.text_dim),
                            );
                        }
                        ui.add_space(6.0);
                        if ui
                            .button("Browse Full Format List…")
                            .on_hover_cursor(egui::CursorIcon::PointingHand)
                            .clicked()
                        {
                            self.pref_section = super::preferences::PrefSection::MediaImport;
                            self.prefs_open = true;
                        }
                    });
            });

        egui::Panel::right("export-plan-panel")
            .default_size(340.0)
            .min_size(260.0)
            .resizable(true)
            .frame(
                theme::panel_frame(t, self.plan.is_some()).outer_margin(egui::Margin {
                    left: 0,
                    right: gap,
                    top: gap,
                    bottom: 0,
                }),
            )
            .show(ui, |ui| {
                self.plan_panel(ui);
                ui.separator();
                let preview_cmd = self.live_ffmpeg_command_preview();
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new("Live FFmpeg Command")
                            .size((t.font_size - 1.0).max(11.0))
                            .family(FontFamily::Name("SemiBold".into()))
                            .color(t.text),
                    );
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui
                            .small_button("Copy")
                            .on_hover_cursor(egui::CursorIcon::PointingHand)
                            .clicked()
                        {
                            ui.ctx().copy_text(preview_cmd.clone());
                            self.status = "Copied FFmpeg command".into();
                        }
                    });
                });
                egui::Frame::NONE
                    .fill(t.field_bg)
                    .stroke(Stroke::new(1.0, t.border_subtle))
                    .corner_radius(CornerRadius::same(t.radius_sm))
                    .inner_margin(Margin::same(8))
                    .show(ui, |ui| {
                        ui.add(
                            egui::Label::new(
                                RichText::new(&preview_cmd)
                                    .family(FontFamily::Monospace)
                                    .size((t.font_size - 2.0).max(10.5))
                                    .color(t.text_dim),
                            )
                            .wrap_mode(egui::TextWrapMode::Wrap),
                        );
                    });
            });

        egui::CentralPanel::default()
            .frame(theme::panel_frame(t, true).outer_margin(egui::Margin {
                left: gap,
                right: gap,
                top: gap,
                bottom: 0,
            }))
            .show(ui, |ui| {
                egui::ScrollArea::vertical()
                    .id_salt("export-studio-scroll")
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        theme::section_header(
                            ui,
                            t,
                            "Export Studio",
                            "GPU-accelerated encoding, lossless remuxing, and verified delivery queue.",
                        );
                        self.gpu_panel(ui);
                        ui.add_space(8.0);
                        if let Some(asset) = self.selected_asset() {
                            theme::card_frame(t).show(ui, |ui| {
                                self.avc_export_panel(ui, &asset);
                            });
                        } else {
                            self.empty_media_card(ui, t);
                        }
                    });
            });
    }

    fn live_ffmpeg_command_preview(&self) -> String {
        use nw_domain::gpu_accel::GpuBackend;
        let input = self
            .selected_asset()
            .map(|a| format!("\"{}\"", a.display_name))
            .unwrap_or_else(|| "\"input.mkv\"".to_owned());
        let output = if self.output.trim().is_empty() {
            "\"output.mp4\"".to_owned()
        } else {
            format!("\"{}\"", self.output.trim())
        };
        let active_backend = self
            .gpu_ui
            .status
            .as_ref()
            .map(|r| r.active_backend)
            .unwrap_or(self.gpu_ui.draft.preferred_backend);
        let decode_prefix = if self.gpu_ui.draft.decode_hwaccel {
            match active_backend {
                GpuBackend::Cuda => {
                    if self.gpu_ui.draft.zero_copy {
                        "-hwaccel cuda -hwaccel_output_format cuda "
                    } else {
                        "-hwaccel cuda "
                    }
                }
                GpuBackend::Vulkan => "-hwaccel vulkan ",
                GpuBackend::Qsv => "-hwaccel qsv ",
                GpuBackend::Vaapi => "-hwaccel vaapi ",
                GpuBackend::D3d11va => "-hwaccel d3d11va ",
                GpuBackend::Amf => "-hwaccel d3d11va ",
                GpuBackend::Auto => "-hwaccel auto ",
                GpuBackend::CpuFallback => "",
            }
        } else {
            ""
        };
        let video_codec = if !self.gpu_ui.draft.encode_hwaccel {
            "-c:v libx264 -crf 20"
        } else {
            match active_backend {
                GpuBackend::Cuda => "-c:v h264_nvenc -cq 20",
                GpuBackend::Vulkan => "-c:v h264_vulkan -qp 20",
                GpuBackend::Qsv => "-c:v h264_qsv -global_quality 20",
                GpuBackend::Vaapi => "-c:v h264_vaapi -qp 20",
                GpuBackend::Amf => "-c:v h264_amf -qp_i 20 -qp_p 20",
                GpuBackend::D3d11va => "-c:v h264_d3d12va",
                GpuBackend::Auto => "-c:v h264_nvenc -cq 20",
                GpuBackend::CpuFallback => "-c:v libx264 -crf 20",
            }
        };
        format!(
            "ffmpeg -hide_banner {decode_prefix}-i {input} -map 0 {video_codec} -c:a copy {output}"
        )
    }
}
