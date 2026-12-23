//! EffectCraft-inspired FFmpeg effects catalog and delivery preset browser.
//!
//! Every entry routes straight to real Numera Wiz FFmpeg-backed controls;
//! zero donor rendering or DSP code is included.

use super::{
    WizApp,
    studio_shell::MediaToolTab,
    theme::{self, Tone},
};
use eframe::egui::{self, FontFamily};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) enum EffectCategory {
    #[default]
    All,
    ColorAndGrade,
    VideoTools,
    AudioAndLoudness,
    CaptionsAndArt,
    DeliveryPresets,
}

impl EffectCategory {
    const ALL: [Self; 6] = [
        Self::All,
        Self::ColorAndGrade,
        Self::VideoTools,
        Self::AudioAndLoudness,
        Self::CaptionsAndArt,
        Self::DeliveryPresets,
    ];

    fn label(self) -> &'static str {
        match self {
            Self::All => "All",
            Self::ColorAndGrade => "Color & Grade",
            Self::VideoTools => "Video & Encode",
            Self::AudioAndLoudness => "Audio & LUFS",
            Self::CaptionsAndArt => "Captions & Art",
            Self::DeliveryPresets => "Delivery Presets",
        }
    }
}

struct CatalogEntry {
    name: &'static str,
    category: EffectCategory,
    ffmpeg_hint: &'static str,
    summary: &'static str,
    target_tab: Option<MediaToolTab>,
    open_projects: bool,
    preset_badge: &'static str,
}

const CATALOG: &[CatalogEntry] = &[
    CatalogEntry {
        name: "Color Grading & Curves",
        category: EffectCategory::ColorAndGrade,
        ffmpeg_hint: "eq · curves · colorbalance",
        summary: "Adjust exposure, contrast, saturation, and RGB/alpha curves inside the project timeline.",
        target_tab: None,
        open_projects: true,
        preset_badge: "Project FX",
    },
    CatalogEntry {
        name: "Signal & Color Metadata",
        category: EffectCategory::ColorAndGrade,
        ffmpeg_hint: "bsf:h264_metadata · hevc_metadata",
        summary: "Inspect and update declared color primaries, transfer, matrix, and SAR signaling.",
        target_tab: Some(MediaToolTab::StreamCleanup),
        open_projects: false,
        preset_badge: "Bitstream",
    },
    CatalogEntry {
        name: "Hardware Video Encode",
        category: EffectCategory::VideoTools,
        ffmpeg_hint: "H.264 · HEVC · AV1 · VP9 · NVENC",
        summary: "Encode with CRF, quantizer, or capped bitrate, auto GPU detection, and explicit CPU fallback.",
        target_tab: Some(MediaToolTab::VideoAndEncode),
        open_projects: false,
        preset_badge: "Auto GPU",
    },
    CatalogEntry {
        name: "Retime & Reverse",
        category: EffectCategory::VideoTools,
        ffmpeg_hint: "setpts · reverse",
        summary: "Adjust playback tempo by percentage or reverse frames while preserving exact clocks.",
        target_tab: Some(MediaToolTab::VideoAndEncode),
        open_projects: false,
        preset_badge: "Timing",
    },
    CatalogEntry {
        name: "Packet Cut & Stream Join",
        category: EffectCategory::VideoTools,
        ffmpeg_hint: "stream copy · concat",
        summary: "Trim packet ranges losslessly or join matching segments without re-encoding.",
        target_tab: Some(MediaToolTab::CutAndJoin),
        open_projects: false,
        preset_badge: "Lossless",
    },
    CatalogEntry {
        name: "Scene Change Detection",
        category: EffectCategory::VideoTools,
        ffmpeg_hint: "select='gt(scene,t)'",
        summary: "Find cut points and candidate chapters directly from frame similarity scores.",
        target_tab: Some(MediaToolTab::VideoAndEncode),
        open_projects: false,
        preset_badge: "Analysis",
    },
    CatalogEntry {
        name: "Loudness Normalization",
        category: EffectCategory::AudioAndLoudness,
        ffmpeg_hint: "loudnorm (EBU R128)",
        summary: "Measure integrated LUFS, true peak dBTP, and range, then normalize to target loudness.",
        target_tab: Some(MediaToolTab::Audio),
        open_projects: false,
        preset_badge: "-14 / -16 LUFS",
    },
    CatalogEntry {
        name: "Volume & Track Mixing",
        category: EffectCategory::AudioAndLoudness,
        ffmpeg_hint: "volumedetect · pan · volume",
        summary: "Measure Peak/RMS levels, compare multiple audio tracks, and apply safe gain edits.",
        target_tab: Some(MediaToolTab::Audio),
        open_projects: false,
        preset_badge: "Audio",
    },
    CatalogEntry {
        name: "Subtitle Burn-In",
        category: EffectCategory::CaptionsAndArt,
        ffmpeg_hint: "subtitles · ass",
        summary: "Render SRT/ASS subtitles onto video frames with verified preview before export.",
        target_tab: Some(MediaToolTab::SubtitlesAndCovers),
        open_projects: false,
        preset_badge: "Captions",
    },
    CatalogEntry {
        name: "Cover Art & Contact Sheet",
        category: EffectCategory::CaptionsAndArt,
        ffmpeg_hint: "attached_pic · tile",
        summary: "Extract or replace embedded cover pictures and generate tiled thumbnail contact sheets.",
        target_tab: Some(MediaToolTab::SubtitlesAndCovers),
        open_projects: false,
        preset_badge: "Images",
    },
    CatalogEntry {
        name: "YouTube 1080p / 4K",
        category: EffectCategory::DeliveryPresets,
        ffmpeg_hint: "16:9 · H.264 · AAC · -14 LUFS",
        summary: "Standard landscape delivery target adapted from kajisho5/ffmpeg-skill templates (MIT).",
        target_tab: Some(MediaToolTab::VideoAndEncode),
        open_projects: false,
        preset_badge: "16:9",
    },
    CatalogEntry {
        name: "Shorts / Reels / TikTok",
        category: EffectCategory::DeliveryPresets,
        ffmpeg_hint: "9:16 · 1080x1920 · -14 LUFS",
        summary: "Vertical short-form delivery target with capped bitrate and loudnorm audio leveling.",
        target_tab: Some(MediaToolTab::VideoAndEncode),
        open_projects: false,
        preset_badge: "9:16",
    },
    CatalogEntry {
        name: "Podcast / Audiogram",
        category: EffectCategory::DeliveryPresets,
        ffmpeg_hint: "AAC / MP3 · -16 LUFS · -1.5 dBTP",
        summary: "Spoken-word loudness target suited for podcast feeds and audio-first social clips.",
        target_tab: Some(MediaToolTab::Audio),
        open_projects: false,
        preset_badge: "-16 LUFS",
    },
];

#[derive(Default)]
pub(super) struct EffectsPanelState {
    pub(super) open: bool,
    pub(super) query: String,
    pub(super) category: EffectCategory,
}

impl WizApp {
    pub(super) fn effects_workspace_ui(&mut self, ui: &mut egui::Ui) {
        let t = self.current_tokens();
        let mut launch: Option<(Option<MediaToolTab>, bool)> = None;
        egui::CentralPanel::default()
            .frame(theme::panel_frame(t, false).outer_margin(egui::Margin::same(t.gap as i8)))
            .show(ui, |ui| {
                theme::section_header(
                    ui,
                    t,
                    "Color, Effects & Delivery Presets",
                    "Every effect and preset maps directly to Numera Wiz FFmpeg workflows with explicit command review.",
                );
                ui.horizontal_wrapped(|ui| {
                    let s_label = ui.label(egui::RichText::new("Search").color(t.text_dim));
                    ui.add(
                        egui::TextEdit::singleline(&mut self.effects_ui.query)
                            .hint_text("Filter effects, codecs, LUFS, or templates…")
                            .desired_width(280.0),
                    )
                    .labelled_by(s_label.id);
                    ui.separator();
                    for cat in EffectCategory::ALL {
                        let active = self.effects_ui.category == cat;
                        if theme::nav_pill(ui, t, active, true, cat.label()) {
                            self.effects_ui.category = cat;
                        }
                    }
                });
                ui.add_space(10.0);
                let needle = self.effects_ui.query.trim().to_ascii_lowercase();
                let category = self.effects_ui.category;
                let has_asset = self.selected_asset().is_some();
                egui::ScrollArea::vertical()
                    .id_salt("effects-catalog-scroll")
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        let mut shown = 0usize;
                        for entry in CATALOG {
                            if category != EffectCategory::All && entry.category != category {
                                continue;
                            }
                            if !needle.is_empty()
                                && !entry.name.to_ascii_lowercase().contains(&needle)
                                && !entry.ffmpeg_hint.to_ascii_lowercase().contains(&needle)
                                && !entry.summary.to_ascii_lowercase().contains(&needle)
                            {
                                continue;
                            }
                            shown += 1;
                            theme::card_frame(t).show(ui, |ui| {
                                ui.horizontal(|ui| {
                                    ui.label(
                                        egui::RichText::new(entry.name)
                                            .size(14.0)
                                            .family(FontFamily::Name("Bold".into()))
                                            .color(t.text),
                                    );
                                    theme::status_pill(
                                        ui,
                                        t,
                                        entry.preset_badge,
                                        if entry.category == EffectCategory::DeliveryPresets {
                                            Tone::Success
                                        } else {
                                            Tone::Info
                                        },
                                    );
                                    ui.with_layout(
                                        egui::Layout::right_to_left(egui::Align::Center),
                                        |ui| {
                                            let btn_text = if entry.open_projects {
                                                "Open Project FX"
                                            } else if has_asset {
                                                "Open Tool"
                                            } else {
                                                "Select Media First"
                                            };
                                            let enabled = if entry.open_projects {
                                                self.workspace_switch_allowed()
                                            } else {
                                                true
                                            };
                                            if theme::primary_button(ui, t, enabled, btn_text)
                                                .clicked()
                                            {
                                                launch = Some((entry.target_tab, entry.open_projects));
                                            }
                                        },
                                    );
                                });
                                ui.add_space(2.0);
                                ui.label(
                                    egui::RichText::new(entry.summary)
                                        .size(12.5)
                                        .color(t.text_dim),
                                );
                                ui.add_space(3.0);
                                theme::numeric_chip(
                                    ui,
                                    t,
                                    entry.ffmpeg_hint,
                                    320.0,
                                    "FFmpeg filter/codec route",
                                );
                            });
                            ui.add_space(8.0);
                        }
                        if shown == 0 {
                            theme::card_frame(t).show(ui, |ui| {
                                ui.label(
                                    egui::RichText::new("No effects match your filter.")
                                        .color(t.text_dim),
                                );
                                if ui.button("Clear filter").clicked() {
                                    self.effects_ui.query.clear();
                                    self.effects_ui.category = EffectCategory::All;
                                }
                            });
                        }
                    });
            });
        if let Some((tab, open_projects)) = launch {
            self.effects_ui.open = false;
            if open_projects {
                if !self.projects.active && self.workspace_switch_allowed() {
                    self.enter_projects(ui.ctx());
                }
            } else if let Some(target) = tab {
                self.studio_tool = target;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn catalog_entries_all_route_to_a_real_destination() {
        for entry in CATALOG {
            assert!(
                entry.open_projects || entry.target_tab.is_some(),
                "effect {} lacks a destination",
                entry.name
            );
        }
    }
}
