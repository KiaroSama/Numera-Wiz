//! Studio GPU Acceleration panel controlling multi-vendor hwaccel across all surfaces.
use super::{
    Action, WizApp,
    theme::{self, Tone},
};
use eframe::egui::{self, FontFamily};
use nw_domain::gpu_accel::{
    BENCHMARK_COMMAND, CONFIGURE_COMMAND, GpuBackend, GpuBenchmarkCodec, GpuBenchmarkReport,
    GpuConfigureInput, GpuPolicy, GpuStatusReport, GpuTuningMode, STATUS_COMMAND,
};
use serde_json::json;

pub(super) struct GpuUi {
    pub(super) draft: GpuPolicy,
    pub(super) status: Option<GpuStatusReport>,
    pub(super) benchmark: Option<GpuBenchmarkReport>,
    pub(super) benchmark_codec: GpuBenchmarkCodec,
    pub(super) benchmark_frames: u16,
}

impl Default for GpuUi {
    fn default() -> Self {
        Self {
            draft: GpuPolicy::default(),
            status: None,
            benchmark: None,
            benchmark_codec: GpuBenchmarkCodec::H264,
            benchmark_frames: 60,
        }
    }
}

impl GpuUi {
    pub(super) fn accept_status(&mut self, report: GpuStatusReport) {
        self.draft = report.policy.clone();
        self.status = Some(report);
    }

    pub(super) fn header_badge(&self) -> (&'static str, Tone) {
        match self.status.as_ref().map(|r| r.active_backend) {
            Some(GpuBackend::Cuda) => ("GPU: CUDA", Tone::Success),
            Some(GpuBackend::Vulkan) => ("GPU: Vulkan", Tone::Success),
            Some(GpuBackend::Amf) => ("GPU: AMF", Tone::Success),
            Some(GpuBackend::Qsv) => ("GPU: QSV", Tone::Success),
            Some(GpuBackend::Vaapi) => ("GPU: VAAPI", Tone::Success),
            Some(GpuBackend::D3d11va) => ("GPU: D3D11", Tone::Success),
            Some(GpuBackend::CpuFallback) => ("GPU: CPU", Tone::Warning),
            Some(GpuBackend::Auto) | None => ("GPU: Auto", Tone::Info),
        }
    }
}

impl WizApp {
    pub(super) fn gpu_panel(&mut self, ui: &mut egui::Ui) {
        let t = self.current_tokens();
        let idle = self.request_idle();
        theme::card_frame(t).show(ui, |ui| {
            ui.horizontal_wrapped(|ui| {
                ui.label(
                    egui::RichText::new("GPU Acceleration")
                        .size(14.5)
                        .family(FontFamily::Name("Bold".into()))
                        .color(t.text),
                );
                let (badge, tone) = self.gpu_ui.header_badge();
                theme::status_pill(ui, t, badge, tone);
                if let Some(status) = &self.gpu_ui.status {
                    if status.zero_copy_active {
                        theme::status_pill(ui, t, "Zero-Copy VRAM", Tone::Success);
                    }
                    theme::numeric_chip(ui, t, &status.ui_renderer, 260.0, "UI Renderer");
                }
            });
            ui.add_space(4.0);
            ui.label(
                egui::RichText::new(
                    "Use verified hardware GPU acceleration across playback, decode, filters, render, and encode with automatic CPU fallback.",
                )
                .size(12.0)
                .color(t.text_dim),
            );
            ui.add_space(6.0);

            if let Some(status) = &self.gpu_ui.status {
                if let Some(reason) = &status.fallback_reason {
                    theme::status_pill(ui, t, reason, Tone::Warning);
                    ui.add_space(4.0);
                }
                if !status.hardware_accelerators.is_empty() {
                    let list = status.hardware_accelerators.join(", ");
                    theme::numeric_chip(
                        ui,
                        t,
                        &format!("hwaccels: {list}"),
                        460.0,
                        "Advertised FFmpeg hardware accelerators",
                    );
                    ui.add_space(4.0);
                }
            }

            ui.add_space(6.0);
            egui::Grid::new("gpu-controls-grid")
                .num_columns(2)
                .spacing([12.0, 6.0])
                .show(ui, |ui| {
                    let mode_label = ui.label("Tuning mode");
                    egui::ComboBox::from_id_salt("gpu-tuning-mode")
                        .width(180.0)
                        .selected_text(self.gpu_ui.draft.mode.label())
                        .show_ui(ui, |ui| {
                            for mode in GpuTuningMode::ALL {
                                ui.selectable_value(
                                    &mut self.gpu_ui.draft.mode,
                                    mode,
                                    mode.label(),
                                );
                            }
                        })
                        .response
                        .labelled_by(mode_label.id);
                    ui.end_row();

                    let backend_label = ui.label("Preferred backend");
                    egui::ComboBox::from_id_salt("gpu-preferred-backend")
                        .width(180.0)
                        .selected_text(self.gpu_ui.draft.preferred_backend.label())
                        .show_ui(ui, |ui| {
                            for backend in [
                                GpuBackend::Auto,
                                GpuBackend::Cuda,
                                GpuBackend::Vulkan,
                                GpuBackend::Amf,
                                GpuBackend::Qsv,
                                GpuBackend::Vaapi,
                                GpuBackend::D3d11va,
                                GpuBackend::CpuFallback,
                            ] {
                                ui.selectable_value(
                                    &mut self.gpu_ui.draft.preferred_backend,
                                    backend,
                                    backend.label(),
                                );
                            }
                        })
                        .response
                        .labelled_by(backend_label.id);
                    ui.end_row();

                    let frames_label = ui.label("Extra HW frames");
                    let slider_w = (ui.available_width() - 72.0).clamp(72.0, 140.0);
                    ui.horizontal(|ui| {
                        ui.spacing_mut().slider_width = slider_w;
                        ui.add(egui::Slider::new(
                            &mut self.gpu_ui.draft.extra_hw_frames,
                            4..=64,
                        ))
                        .labelled_by(frames_label.id);
                    });
                    ui.end_row();
                });

            ui.add_space(4.0);
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = egui::vec2(14.0, 6.0);
                ui.checkbox(&mut self.gpu_ui.draft.zero_copy, "Zero-Copy VRAM")
                    .on_hover_cursor(egui::CursorIcon::PointingHand);
                ui.checkbox(&mut self.gpu_ui.draft.playback_hwaccel, "Playback")
                    .on_hover_cursor(egui::CursorIcon::PointingHand);
                ui.checkbox(&mut self.gpu_ui.draft.decode_hwaccel, "Decode")
                    .on_hover_cursor(egui::CursorIcon::PointingHand);
                ui.checkbox(&mut self.gpu_ui.draft.filter_offload, "GPU Filters")
                    .on_hover_cursor(egui::CursorIcon::PointingHand);
                ui.checkbox(&mut self.gpu_ui.draft.encode_hwaccel, "Encode")
                    .on_hover_cursor(egui::CursorIcon::PointingHand);
                ui.checkbox(&mut self.gpu_ui.draft.render_hwaccel, "Render")
                    .on_hover_cursor(egui::CursorIcon::PointingHand);
                ui.checkbox(&mut self.gpu_ui.draft.allow_cpu_fallback, "CPU Fallback")
                    .on_hover_cursor(egui::CursorIcon::PointingHand);
            });

            ui.add_space(6.0);
            ui.horizontal_wrapped(|ui| {
                if theme::primary_button(ui, t, idle, "Probe GPUs").clicked() {
                    self.query(
                        STATUS_COMMAND,
                        json!({"probe": true}),
                        Action::GpuStatus,
                        ui.ctx(),
                    );
                }
                if ui
                    .add_enabled(idle, egui::Button::new("Apply GPU Settings"))
                    .on_hover_cursor(egui::CursorIcon::PointingHand)
                    .clicked()
                {
                    let d = &self.gpu_ui.draft;
                    let input = GpuConfigureInput {
                        mode: Some(d.mode),
                        preferred_backend: Some(d.preferred_backend),
                        zero_copy: Some(d.zero_copy),
                        playback_hwaccel: Some(d.playback_hwaccel),
                        decode_hwaccel: Some(d.decode_hwaccel),
                        filter_offload: Some(d.filter_offload),
                        encode_hwaccel: Some(d.encode_hwaccel),
                        render_hwaccel: Some(d.render_hwaccel),
                        allow_cpu_fallback: Some(d.allow_cpu_fallback),
                        extra_hw_frames: Some(d.extra_hw_frames),
                        reset: None,
                    };
                    if let Ok(params) = serde_json::to_value(input) {
                        self.query(CONFIGURE_COMMAND, params, Action::GpuStatus, ui.ctx());
                    }
                }
                if ui
                    .add_enabled(idle, egui::Button::new("Reset Defaults"))
                    .on_hover_cursor(egui::CursorIcon::PointingHand)
                    .clicked()
                {
                    self.query(
                        CONFIGURE_COMMAND,
                        json!({"reset": true}),
                        Action::GpuStatus,
                        ui.ctx(),
                    );
                }
                if ui
                    .add_enabled(idle, egui::Button::new("Benchmark GPU vs CPU"))
                    .on_hover_cursor(egui::CursorIcon::PointingHand)
                    .clicked()
                {
                    self.query(
                        BENCHMARK_COMMAND,
                        json!({
                            "codec": self.gpu_ui.benchmark_codec,
                            "frames": self.gpu_ui.benchmark_frames,
                        }),
                        Action::GpuBenchmark,
                        ui.ctx(),
                    );
                }
            });

            if let Some(bench) = &self.gpu_ui.benchmark {
                ui.add_space(6.0);
                ui.horizontal_wrapped(|ui| {
                    theme::numeric_chip(
                        ui,
                        t,
                        &format!("CPU {} ({:.1} fps)", bench.cpu.encoder, bench.cpu.fps),
                        220.0,
                        "CPU benchmark throughput",
                    );
                    if let Some(gpu) = &bench.gpu {
                        theme::numeric_chip(
                            ui,
                            t,
                            &format!("GPU {} ({:.1} fps)", gpu.encoder, gpu.fps),
                            220.0,
                            "GPU benchmark throughput",
                        );
                    }
                    if let Some(speedup) = bench.speedup_factor {
                        theme::status_pill(ui, t, &format!("{speedup:.2}x speedup"), Tone::Success);
                    }
                });
            }
        });
        ui.add_space(8.0);
    }
}
