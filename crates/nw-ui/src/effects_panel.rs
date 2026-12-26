//! FFmpeg effects catalog and delivery preset browser.
//!
//! Every entry routes straight to real Numera Wiz FFmpeg-backed controls;
//! zero donor rendering or DSP code is included.

use super::{
    WizApp,
    studio_shell::MediaToolTab,
    theme::{self, Tone},
};
use eframe::egui::{self, FontFamily};
use nw_domain::effect_catalog::{
    self, EffectDescriptor, EffectDisposition, EffectDomain, EffectSummary, ListInput, ListResult,
};

const CATALOG_STATE_ID: &str = "nw_effect_catalog_state";
const CATALOG_PAGE_SIZE: usize = 25;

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

const DOMAIN_FILTERS: [(Option<EffectDomain>, &str); 7] = [
    (None, "All"),
    (Some(EffectDomain::Video), "Video"),
    (Some(EffectDomain::Audio), "Audio"),
    (Some(EffectDomain::Transition), "Transition"),
    (Some(EffectDomain::Graphic), "Graphic"),
    (Some(EffectDomain::Clip), "Clip"),
    (Some(EffectDomain::ProjectParameter), "Project"),
];

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) enum CatalogSection {
    #[default]
    QuickTools,
    FullCatalog,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(super) struct CatalogViewState {
    pub(super) section: CatalogSection,
    pub(super) search: String,
    pub(super) domain: Option<EffectDomain>,
    pub(super) gpu_only: bool,
    pub(super) runnable_only: bool,
    pub(super) page: usize,
    pub(super) selected_id: Option<String>,
}

impl CatalogViewState {
    pub(super) fn list_input(&self) -> ListInput {
        let search = self.search.trim();
        ListInput {
            domain: self.domain,
            category: None,
            disposition: None,
            search: (!search.is_empty()).then(|| search.to_owned()),
            gpu_only: self.gpu_only.then_some(true),
            runnable_only: self.runnable_only.then_some(true),
            limit: Some(CATALOG_PAGE_SIZE),
            offset: Some(self.page.saturating_mul(CATALOG_PAGE_SIZE)),
        }
    }

    pub(super) fn query(&mut self) -> nw_domain::Result<ListResult> {
        let first = effect_catalog::list(&self.list_input())?;
        let max_page = first.total.saturating_sub(1) / CATALOG_PAGE_SIZE;
        if self.page > max_page {
            self.page = max_page;
            return effect_catalog::list(&self.list_input());
        }
        Ok(first)
    }

    pub(super) fn reset_filters(&mut self) {
        self.search.clear();
        self.domain = None;
        self.gpu_only = false;
        self.runnable_only = false;
        self.page = 0;
    }

    pub(super) fn has_active_filters(&self) -> bool {
        !self.search.trim().is_empty()
            || self.domain.is_some()
            || self.gpu_only
            || self.runnable_only
    }
}

fn disposition_badge(d: EffectDisposition) -> (&'static str, Tone) {
    match d {
        EffectDisposition::Native => ("Native", Tone::Success),
        EffectDisposition::Composed => ("Composed", Tone::Info),
        EffectDisposition::Component => ("Component", Tone::Info),
        EffectDisposition::Application => ("App", Tone::Warning),
        EffectDisposition::Unsupported => ("Unsupported", Tone::Danger),
    }
}

fn domain_label(d: EffectDomain) -> &'static str {
    match d {
        EffectDomain::Video => "Video",
        EffectDomain::Audio => "Audio",
        EffectDomain::Transition => "Transition",
        EffectDomain::Graphic => "Graphic",
        EffectDomain::Clip => "Clip",
        EffectDomain::ProjectParameter => "Project",
    }
}

fn page_range_label(offset: usize, shown: usize, total: usize) -> String {
    if total == 0 || shown == 0 {
        "Showing 0 of 0".to_owned()
    } else {
        format!("Showing {}-{} of {}", offset + 1, offset + shown, total)
    }
}

fn title(ui: &mut egui::Ui, t: theme::Tokens, text: &str, size: f32) {
    let font = FontFamily::Name("Bold".into());
    ui.label(
        egui::RichText::new(text)
            .size(size)
            .family(font)
            .color(t.text),
    );
}

fn wrapped(ui: &mut egui::Ui, text: String, size: f32, color: egui::Color32) {
    let lbl = egui::Label::new(egui::RichText::new(text).size(size).color(color));
    ui.add(lbl.wrap_mode(egui::TextWrapMode::Wrap));
}

fn copy_id_btn(ui: &mut egui::Ui, id: &str) {
    if ui
        .button("Copy ID")
        .on_hover_text("Copy canonical capability ID")
        .clicked()
    {
        ui.ctx().copy_text(id.to_owned());
    }
}

fn render_inspector_card(
    ui: &mut egui::Ui,
    t: theme::Tokens,
    d: &EffectDescriptor,
    close: &mut bool,
) {
    let (badge, tone) = disposition_badge(d.disposition);
    let (run_txt, run_tone) = if d.runnable {
        ("Runnable", Tone::Success)
    } else {
        ("Planned / Unavailable", Tone::Neutral)
    };
    theme::card_frame(t).show(ui, |ui| {
        ui.horizontal_wrapped(|ui| {
            title(ui, t, d.label, 14.0);
            theme::status_pill(ui, t, badge, tone);
            if d.gpu_capable {
                theme::status_pill(ui, t, "GPU", Tone::Success);
            }
            theme::status_pill(ui, t, run_txt, run_tone);
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                *close |= ui.button("Close").clicked();
                copy_id_btn(ui, d.capability_id);
            });
        });
        ui.horizontal_wrapped(|ui| {
            theme::numeric_chip(ui, t, d.capability_id, 340.0, "Canonical capability ID");
            let meta = format!(
                "{} · {} · Owner: {}",
                domain_label(d.domain),
                d.category,
                d.lowering_owner
            );
            ui.label(egui::RichText::new(meta).size(12.0).color(t.text_dim));
        });
        if !d.ffmpeg_filters.is_empty() {
            let route = format!("FFmpeg route: {}", d.ffmpeg_filters);
            ui.label(
                egui::RichText::new(route)
                    .family(FontFamily::Monospace)
                    .size(11.5)
                    .color(t.text),
            );
        }
        if !d.donor_sources.is_empty() {
            ui.label(
                egui::RichText::new(format!("Suite: {}", d.donor_sources))
                    .size(11.5)
                    .color(t.text_faint),
            );
        }
        if !d.alternative_hint.is_empty() {
            let color = if d.disposition == EffectDisposition::Unsupported {
                t.warning
            } else {
                t.text_dim
            };
            wrapped(
                ui,
                format!("Alternative: {}", d.alternative_hint),
                12.0,
                color,
            );
        }
    });
    ui.add_space(8.0);
}

fn render_catalog_row(
    ui: &mut egui::Ui,
    t: theme::Tokens,
    item: &EffectSummary,
    is_selected: bool,
    inspect_clicked: &mut Option<String>,
) {
    let (badge, tone) = disposition_badge(item.disposition);
    theme::card_frame(t).show(ui, |ui| {
        ui.horizontal_wrapped(|ui| {
            title(ui, t, &item.label, 13.5);
            theme::status_pill(ui, t, badge, tone);
            if item.gpu_capable {
                theme::status_pill(ui, t, "GPU", Tone::Success);
            }
            theme::numeric_chip(ui, t, &item.capability_id, 280.0, "Canonical capability ID");
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let lbl = if is_selected { "Hide" } else { "Inspect" };
                if theme::primary_button(ui, t, true, lbl).clicked() {
                    *inspect_clicked = Some(item.capability_id.clone());
                }
                copy_id_btn(ui, &item.capability_id);
            });
        });
        ui.horizontal_wrapped(|ui| {
            let meta = format!("{} · {}", domain_label(item.domain), item.category);
            ui.label(egui::RichText::new(meta).size(11.5).color(t.text_dim));
            if !item.ffmpeg_filters.is_empty() {
                theme::numeric_chip(ui, t, &item.ffmpeg_filters, 320.0, &item.ffmpeg_filters);
            }
        });
        if item.disposition == EffectDisposition::Unsupported && !item.alternative_hint.is_empty() {
            wrapped(
                ui,
                format!("Alternative: {}", item.alternative_hint),
                11.5,
                t.warning,
            );
        }
    });
    ui.add_space(6.0);
}

fn render_pager(
    ui: &mut egui::Ui,
    t: theme::Tokens,
    state: &mut CatalogViewState,
    range: &str,
    pages: usize,
) {
    ui.horizontal_wrapped(|ui| {
        if ui
            .add_enabled(state.page > 0, egui::Button::new("Prev"))
            .clicked()
        {
            state.page = state.page.saturating_sub(1);
        }
        theme::numeric_chip(ui, t, range, 190.0, "Visible effect range");
        let pg = format!("Page {} / {}", state.page + 1, pages);
        theme::numeric_chip(ui, t, &pg, 120.0, "Current catalog page");
        if ui
            .add_enabled(state.page + 1 < pages, egui::Button::new("Next"))
            .clicked()
        {
            state.page += 1;
        }
    });
}

fn render_full_catalog(ui: &mut egui::Ui, t: theme::Tokens, state: &mut CatalogViewState) {
    let counts = effect_catalog::counts();
    ui.horizontal_wrapped(|ui| {
        theme::status_pill(ui, t, &format!("Total: {}", counts.total), Tone::Neutral);
        theme::status_pill(ui, t, &format!("Native: {}", counts.native), Tone::Success);
        theme::status_pill(ui, t, &format!("Admitted: {}", counts.admitted), Tone::Info);
        theme::status_pill(
            ui,
            t,
            &format!("GPU: {}", counts.gpu_capable),
            Tone::Success,
        );
        theme::status_pill(
            ui,
            t,
            &format!("Unsupported: {}", counts.unsupported),
            Tone::Danger,
        );
    });
    ui.add_space(6.0);
    ui.horizontal_wrapped(|ui| {
        let lbl = ui.label(egui::RichText::new("Search").color(t.text_dim));
        let edit = egui::TextEdit::singleline(&mut state.search)
            .hint_text("Capability ID, label, category, or FFmpeg filter…")
            .desired_width(300.0);
        if ui.add(edit).labelled_by(lbl.id).changed() {
            state.page = 0;
        }
        if ui
            .checkbox(&mut state.gpu_only, "GPU capable only")
            .changed()
        {
            state.page = 0;
        }
        if ui
            .checkbox(&mut state.runnable_only, "Runnable only")
            .changed()
        {
            state.page = 0;
        }
        if state.has_active_filters() && ui.button("Clear filters").clicked() {
            state.reset_filters();
        }
    });
    ui.add_space(4.0);
    ui.horizontal_wrapped(|ui| {
        for (domain, label) in DOMAIN_FILTERS {
            if theme::nav_pill(ui, t, state.domain == domain, true, label) {
                state.domain = domain;
                state.page = 0;
            }
        }
    });
    ui.add_space(6.0);

    let result = match state.query() {
        Ok(res) => res,
        Err(err) => {
            theme::card_frame(t).show(ui, |ui| {
                ui.label(
                    egui::RichText::new(format!("Catalog query failed: {err}")).color(t.danger),
                );
            });
            return;
        }
    };
    let pages = result.total.div_ceil(CATALOG_PAGE_SIZE).max(1);
    let range = page_range_label(result.offset, result.items.len(), result.total);
    render_pager(ui, t, state, &range, pages);
    ui.add_space(6.0);

    let (mut close_inspector, mut inspect_clicked) = (false, None);
    egui::ScrollArea::vertical()
        .id_salt("full-effect-catalog-scroll")
        .auto_shrink([false, false])
        .show(ui, |ui| {
            if let Some(d) = state
                .selected_id
                .as_deref()
                .and_then(effect_catalog::lookup)
            {
                render_inspector_card(ui, t, d, &mut close_inspector);
            }
            if result.items.is_empty() {
                theme::card_frame(t).show(ui, |ui| {
                    ui.label(
                        egui::RichText::new("No catalog effects match these filters.")
                            .color(t.text_dim),
                    );
                    if ui.button("Reset catalog filters").clicked() {
                        state.reset_filters();
                    }
                });
            } else {
                for item in &result.items {
                    let sel = state.selected_id.as_deref() == Some(&item.capability_id);
                    render_catalog_row(ui, t, item, sel, &mut inspect_clicked);
                }
                render_pager(ui, t, state, &range, pages);
            }
        });
    if close_inspector {
        state.selected_id = None;
    } else if let Some(id) = inspect_clicked {
        state.selected_id = (state.selected_id.as_deref() != Some(id.as_str())).then_some(id);
    }
}

#[derive(Default)]
pub(super) struct EffectsPanelState {
    pub(super) open: bool,
    pub(super) query: String,
    pub(super) category: EffectCategory,
}

impl WizApp {
    pub(super) fn effects_workspace_ui(&mut self, ui: &mut egui::Ui) {
        let t = self.current_tokens();
        let state_id = egui::Id::unique(CATALOG_STATE_ID);
        let mut st = ui
            .data_mut(|d| d.get_temp::<CatalogViewState>(state_id))
            .unwrap_or_default();
        let full_tab = format!("Full Effect Catalog ({})", effect_catalog::counts().total);
        let mut launch = None;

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
                    if theme::nav_pill(ui, t, st.section == CatalogSection::QuickTools, true, "Quick Studio Tools") {
                        st.section = CatalogSection::QuickTools;
                    }
                    if theme::nav_pill(ui, t, st.section == CatalogSection::FullCatalog, true, &full_tab) {
                        st.section = CatalogSection::FullCatalog;
                    }
                });
                ui.add_space(8.0);
                match st.section {
                    CatalogSection::QuickTools => launch = self.render_quick_tools(ui, t),
                    CatalogSection::FullCatalog => render_full_catalog(ui, t, &mut st),
                }
            });

        ui.data_mut(|d| d.insert_temp(state_id, st));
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

    fn render_quick_tools(
        &mut self,
        ui: &mut egui::Ui,
        t: theme::Tokens,
    ) -> Option<(Option<MediaToolTab>, bool)> {
        let mut launch = None;
        ui.horizontal_wrapped(|ui| {
            let lbl = ui.label(egui::RichText::new("Search").color(t.text_dim));
            let edit = egui::TextEdit::singleline(&mut self.effects_ui.query)
                .hint_text("Filter effects, codecs, LUFS, or templates…")
                .desired_width(280.0);
            ui.add(edit).labelled_by(lbl.id);
            ui.separator();
            for cat in EffectCategory::ALL {
                if theme::nav_pill(ui, t, self.effects_ui.category == cat, true, cat.label()) {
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
                let filtered: Vec<_> = CATALOG
                    .iter()
                    .filter(|entry| category == EffectCategory::All || entry.category == category)
                    .filter(|entry| {
                        needle.is_empty()
                            || entry.name.to_ascii_lowercase().contains(&needle)
                            || entry.ffmpeg_hint.to_ascii_lowercase().contains(&needle)
                            || entry.summary.to_ascii_lowercase().contains(&needle)
                    })
                    .collect();
                if filtered.is_empty() {
                    theme::card_frame(t).show(ui, |ui| {
                        ui.label(
                            egui::RichText::new("No effects match your filter.").color(t.text_dim),
                        );
                        if ui
                            .button("Clear filter")
                            .on_hover_cursor(egui::CursorIcon::PointingHand)
                            .clicked()
                        {
                            self.effects_ui.query.clear();
                            self.effects_ui.category = EffectCategory::All;
                        }
                    });
                } else {
                    let cols = ((ui.available_width() / 380.0).floor() as usize).clamp(1, 3);
                    for row in filtered.chunks(cols) {
                        ui.columns(cols, |columns| {
                            for (col_idx, entry) in row.iter().enumerate() {
                                let col_ui = &mut columns[col_idx];
                                theme::card_frame(t).show(col_ui, |ui| {
                                    ui.horizontal_wrapped(|ui| {
                                        title(ui, t, entry.name, 14.0);
                                        let tone =
                                            if entry.category == EffectCategory::DeliveryPresets {
                                                Tone::Success
                                            } else {
                                                Tone::Info
                                            };
                                        theme::status_pill(ui, t, entry.preset_badge, tone);
                                    });
                                    ui.add_space(3.0);
                                    ui.label(
                                        egui::RichText::new(entry.summary)
                                            .size(12.5)
                                            .color(t.text_dim),
                                    );
                                    ui.add_space(4.0);
                                    theme::numeric_chip(
                                        ui,
                                        t,
                                        entry.ffmpeg_hint,
                                        320.0,
                                        "FFmpeg filter/codec route",
                                    );
                                    ui.add_space(6.0);
                                    let txt = if entry.open_projects {
                                        "Open Project FX"
                                    } else if has_asset {
                                        "Open Tool"
                                    } else {
                                        "Select Media First"
                                    };
                                    let en =
                                        !entry.open_projects || self.workspace_switch_allowed();
                                    if theme::primary_button(ui, t, en, txt).clicked() {
                                        launch = Some((entry.target_tab, entry.open_projects));
                                    }
                                });
                                col_ui.add_space(8.0);
                            }
                        });
                    }
                }
            });
        launch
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

    #[test]
    fn full_catalog_view_state_filters_and_pages() {
        let total = effect_catalog::catalog().len();
        assert_eq!(total, effect_catalog::counts().total);

        let mut state = CatalogViewState::default();
        let first = state.query().expect("unfiltered page 1");
        assert_eq!(first.total, total);
        assert!(first.items.len() <= CATALOG_PAGE_SIZE);
        assert_eq!(
            page_range_label(first.offset, first.items.len(), first.total),
            format!("Showing 1-{} of {}", first.items.len(), total)
        );

        state.page = 9999;
        let clamped = state.query().expect("clamped page");
        assert!(state.page * CATALOG_PAGE_SIZE < clamped.total.max(1));

        state.domain = Some(EffectDomain::Audio);
        state.page = 0;
        let audio = state.query().expect("audio filter");
        assert!(audio.total > 0 && audio.total < total);
        assert!(audio.items.iter().all(|e| e.domain == EffectDomain::Audio));

        state.gpu_only = true;
        state.runnable_only = true;
        let filtered = state.query().expect("gpu+runnable filter");
        assert!(filtered.items.iter().all(|e| e.gpu_capable && e.runnable));

        state.reset_filters();
        assert!(!state.has_active_filters());
        assert_eq!(state.page, 0);
        assert_eq!(page_range_label(0, 0, 0), "Showing 0 of 0");
    }
}
