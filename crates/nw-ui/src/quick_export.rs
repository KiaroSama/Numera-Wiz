//! Header Quick Export popover offering GPU-accelerated delivery presets.

use super::{
    Action, WizApp,
    filmcraft_dock::StudioMode,
    studio_shell::MediaToolTab,
    theme::{self, Tone},
};
use eframe::egui::{self, CornerRadius, FontFamily, Margin, RichText, Stroke};
use serde_json::json;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) enum QuickPreset {
    #[default]
    H264Gpu,
    HevcGpu,
    Av1Gpu,
    WebMp4,
    LosslessFfv1,
}

impl QuickPreset {
    pub(super) const ALL: [Self; 5] = [
        Self::H264Gpu,
        Self::HevcGpu,
        Self::Av1Gpu,
        Self::WebMp4,
        Self::LosslessFfv1,
    ];

    fn label(self) -> &'static str {
        match self {
            Self::H264Gpu => "H.264 GPU Fast (NVENC / AMF / QSV / VAAPI)",
            Self::HevcGpu => "HEVC 10-bit GPU (High Efficiency)",
            Self::Av1Gpu => "AV1 GPU Delivery",
            Self::WebMp4 => "Web MP4 1080p (Faststart)",
            Self::LosslessFfv1 => "Lossless Copy / FFV1 Archival",
        }
    }

    fn badge(self) -> &'static str {
        match self {
            Self::H264Gpu | Self::HevcGpu | Self::Av1Gpu => "GPU",
            Self::WebMp4 => "Web",
            Self::LosslessFfv1 => "Lossless",
        }
    }
}

#[derive(Default)]
pub(super) struct QuickExportState {
    pub(super) open: bool,
    pub(super) preset: QuickPreset,
    pub(super) destination: String,
}

impl WizApp {
    pub(super) fn present_quick_export(&mut self, ctx: &egui::Context) {
        if !self.quick_export.open {
            return;
        }
        let t = self.current_tokens();
        let mut open = self.quick_export.open;
        let idle = self.request_idle();
        let has_asset = self.selected_asset().is_some();

        egui::Window::new("Quick Export")
            .open(&mut open)
            .collapsible(false)
            .resizable(false)
            .anchor(
                egui::Align2::RIGHT_TOP,
                egui::vec2(-12.0, t.menu_h + t.header_h + 6.0),
            )
            .frame(
                egui::Frame::NONE
                    .fill(t.card_bg)
                    .stroke(Stroke::new(1.0, t.border))
                    .corner_radius(CornerRadius::same(t.radius_md))
                    .inner_margin(Margin::same(12)),
            )
            .show(ctx, |ui| {
                ui.set_width(340.0);
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new("Delivery Preset")
                            .size(12.5)
                            .family(FontFamily::Name("SemiBold".into()))
                            .color(t.text),
                    );
                    theme::status_pill(
                        ui,
                        t,
                        self.quick_export.preset.badge(),
                        if matches!(self.quick_export.preset, QuickPreset::LosslessFfv1) {
                            Tone::Success
                        } else {
                            Tone::Info
                        },
                    );
                });
                ui.add_space(6.0);
                for preset in QuickPreset::ALL {
                    ui.selectable_value(&mut self.quick_export.preset, preset, preset.label());
                }
                ui.add_space(8.0);
                ui.label(
                    RichText::new("Output path (optional for plan preview)")
                        .size(11.0)
                        .color(t.text_dim),
                );
                ui.add(
                    egui::TextEdit::singleline(&mut self.quick_export.destination)
                        .hint_text("e.g. D:\\Renders\\output.mp4")
                        .desired_width(320.0),
                );
                ui.add_space(8.0);
                ui.horizontal(|ui| {
                    let can_route = idle;
                    if theme::primary_button(ui, t, can_route, "Open Export Queue").clicked() {
                        self.quick_export.open = false;
                        self.studio_mode = StudioMode::Export;
                        self.effects_ui.open = false;
                        self.projects.active = false;
                    }
                    if ui
                        .add_enabled(can_route, egui::Button::new("Configure Encode"))
                        .clicked()
                    {
                        self.quick_export.open = false;
                        self.studio_mode = StudioMode::ImportTools;
                        self.studio_tool = match self.quick_export.preset {
                            QuickPreset::LosslessFfv1 => MediaToolTab::StreamCleanup,
                            _ => MediaToolTab::VideoAndEncode,
                        };
                        self.effects_ui.open = false;
                        self.projects.active = false;
                        if has_asset {
                            self.query(
                                nw_domain::gpu_accel::STATUS_COMMAND,
                                json!({"probe": false}),
                                Action::GpuStatus,
                                ctx,
                            );
                        }
                    }
                });
                if !has_asset {
                    ui.add_space(4.0);
                    ui.label(
                        RichText::new(
                            "Select or import a media file to review a concrete encode plan.",
                        )
                        .size(10.5)
                        .color(t.text_faint),
                    );
                }
            });
        self.quick_export.open = open;
    }
}
