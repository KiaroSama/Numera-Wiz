use super::{Action, WizApp};
use eframe::egui;
use nw_domain::capabilities::Observation;
use serde_json::json;

impl WizApp {
    pub(super) fn capability_panel(&mut self, ui: &mut egui::Ui) {
        egui::CollapsingHeader::new("Engine capabilities").show(ui, |ui| {
            let idle = self.request_idle();
            ui.horizontal(|ui| {
                if ui.add_enabled(idle, egui::Button::new("Inspect")).clicked() {
                    self.query(
                        "capabilities.inspect",
                        json!({}),
                        Action::Capabilities,
                        ui.ctx(),
                    );
                }
                if ui.add_enabled(idle, egui::Button::new("Refresh")).clicked() {
                    self.query(
                        "capabilities.refresh",
                        json!({"force":true}),
                        Action::Capabilities,
                        ui.ctx(),
                    );
                }
                #[cfg(not(target_arch = "wasm32"))]
                if ui
                    .add_enabled(idle, egui::Button::new("Probe NVENC"))
                    .clicked()
                {
                    self.query(
                        "capabilities.refresh",
                        json!({"components":false,"devices":true}),
                        Action::Capabilities,
                        ui.ctx(),
                    );
                }
            });
            #[cfg(all(windows, target_arch = "x86_64"))]
            ui.horizontal(|ui| {
                let label = ui.label("H.264 mirror job ID");
                ui.add(egui::TextEdit::singleline(&mut self.h264_mirror_job).char_limit(96))
                    .labelled_by(label.id);
                let job = self.h264_mirror_job.trim();
                if ui
                    .add_enabled(
                        idle && nw_domain::projects::validate_id(job).is_ok(),
                        egui::Button::new("Verify H.264 mirror"),
                    )
                    .clicked()
                {
                    let params = json!({"components":false,"h264_mirror_job":job});
                    if let Some(report) = &mut self.capability_report {
                        report.h264_mirror_receipt = None;
                    }
                    self.query(
                        "capabilities.refresh",
                        params,
                        Action::Capabilities,
                        ui.ctx(),
                    );
                }
            });
            let Some(report) = &self.capability_report else {
                return;
            };
            ui.label(format!(
                "CPU FFV1 round trip: {}",
                label(report.cpu_round_trip)
            ));
            ui.label(format!("Hardware: {}", label(report.hardware)));
            if let Some(nvenc) = &report.nvenc {
                ui.label(format!("H.264 NVENC: {}", label(nvenc.h264_nvenc)));
                ui.label(format!("HEVC NVENC: {}", label(nvenc.hevc_nvenc)));
            }
            if let Some(receipt) = &report.h264_mirror_receipt {
                ui.label(format!(
                    "Verified H.264 mirror · Job {} · NVIDIA driver {}",
                    receipt.closure.job_id, receipt.device.driver
                ));
                ui.label(format!(
                    "Worst plane MSE {:.3} · Maximum sample error {}",
                    receipt.measurement.worst_plane_mse_milli as f64 / 1000.0,
                    receipt.measurement.maximum_sample_error
                ));
            }
            ui.label(format!("Component fingerprint: {}", report.fingerprint));
            if let Some(advertised) = &report.advertised {
                egui::ScrollArea::vertical()
                    .max_height(180.0)
                    .show(ui, |ui| {
                        for (name, values) in [
                            ("Encoders", &advertised.encoders),
                            ("Decoders", &advertised.decoders),
                            ("Filters", &advertised.filters),
                            ("Demuxers", &advertised.demuxers),
                            ("Muxers", &advertised.muxers),
                            ("Pixel formats", &advertised.pixel_formats),
                            ("Sample formats", &advertised.sample_formats),
                            (
                                "Advertised hardware methods",
                                &advertised.hardware_accelerators,
                            ),
                        ] {
                            ui.collapsing(name, |ui| ui.label(values.join(", ")));
                        }
                    });
                if ui
                    .add_enabled(idle, egui::Button::new("Clear cache"))
                    .clicked()
                {
                    let params = json!({"namespace":"components","fingerprint":report.fingerprint});
                    self.query(
                        "capabilities.clear",
                        params,
                        Action::ClearCapabilities,
                        ui.ctx(),
                    );
                }
            }
        });
    }
}

fn label(observation: Observation) -> &'static str {
    match observation {
        Observation::Unknown => "Unknown",
        Observation::Unavailable => "Unavailable",
        Observation::Failed => "Failed",
        Observation::Exercised => "Exercised",
    }
}
