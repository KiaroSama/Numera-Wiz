//! Handle media intake, selection and source controls.
use super::*;

impl WizApp {
    pub(super) fn intake_allowed(&self, ctx: &egui::Context) -> bool {
        self.cleanup_actions_allowed(ctx)
            && !self.folder.open
            && !self.batch.open
            && self.artifact_manifest.is_none()
            && self.selection_report.is_none()
    }
    pub(super) fn choose_media(&mut self, ctx: &egui::Context) {
        if !self.intake_allowed(ctx) {
            return;
        }
        self.choose_media_for(Action::Intake, ctx);
    }
    pub(super) fn choose_media_for(&mut self, action: Action, ctx: &egui::Context) {
        self.waiting = true;
        self.error = None;
        self.status = "Selecting media…".into();
        let inbox = self.inbox.clone();
        let repaint = ctx.clone();
        self.client.choose_media(Box::new(move |response| {
            if let Ok(mut slot) = inbox.lock() {
                *slot = Some(Received {
                    request_id: None,
                    action,
                    response,
                });
            }
            repaint.request_repaint();
        }));
    }
    pub(super) fn selected_asset(&self) -> Option<Arc<Asset>> {
        self.asset_detail
            .clone()
            .filter(|asset| self.selected.as_ref() == Some(&asset.id))
    }
    pub(super) fn select_asset(&mut self, asset: &Asset, ctx: &egui::Context) {
        if self.selected.as_ref() == Some(&asset.id)
            && self.asset_detail.as_ref().is_some_and(|previous| {
                previous.id == asset.id
                    && previous.creator == asset.creator
                    && previous.identity == asset.identity
                    && previous.source_object == asset.source_object
                    && previous.probe == asset.probe
            })
        {
            self.asset_detail = Some(Arc::new(asset.clone()));
            ctx.request_repaint();
            return;
        }
        if self.asset_detail.as_ref().is_none_or(|previous| {
            previous.id != asset.id || previous.identity.sha256 != asset.identity.sha256
        }) {
            self.chapter_exchange.reset_source();
            self.inventory_report.reset_source();
            self.contact_sheet = Default::default();
            self.cover_extract = Default::default();
            self.cover_add_asset = None;
            self.video_signal = Default::default();
            self.ale_export.clear_document();
        }
        if self.asset_detail.as_ref().map(|previous| &previous.id) != Some(&asset.id) {
            #[cfg(target_arch = "wasm32")]
            self.client.close_browser_playback();
            self.intent.disposition_patches.clear();
            self.metadata = Default::default();
            self.chapter_document.clear();
            self.chapter_global_tags = false;
            self.source_preview = Default::default();
            self.volume_measurement = None;
            self.loudness_measurement = None;
            self.audio_track_report = None;
            self.reference_metrics.result = None;
            self.observations = Default::default();
            self.track_append = Default::default();
            self.packet_cut = Default::default();
            self.normalize = Default::default();
            self.caption_burn = Default::default();
            self.media_join = Default::default();
            self.video_retime = Default::default();
            self.audio_edit = Default::default();
            self.avc_export = Default::default();
            self.compare_audio_indices = asset
                .probe
                .streams
                .iter()
                .filter(|stream| stream.kind == nw_domain::mux::StreamKind::Audio)
                .take(2)
                .map(|stream| stream.index)
                .collect();
            self.wave_cues = None;
        }
        self.selected = Some(asset.id.clone());
        self.asset_detail = Some(Arc::new(asset.clone()));
        self.output.clear();
        self.output_needed = true;
        self.stream_page = 0;
        self.changed();
        ctx.request_repaint();
    }
    pub(super) fn schedule_output(&mut self, ctx: &egui::Context) {
        if self.cleanup_actions_allowed(ctx)
            && self.output_needed
            && !self.waiting
            && self.pending.is_none()
            && let Some(asset) = self.selected_asset()
        {
            self.output_needed = false;
            self.query(
                "assets.output_suggest",
                json!({"id":asset.id}),
                Action::Output(self.generation),
                ctx,
            );
        }
    }
    pub(super) fn changed(&mut self) {
        self.generation = self.generation.wrapping_add(1);
        self.plan = None;
        self.selection_report = None;
        self.batch.invalidate();
    }
    pub(super) fn extraction_panel(&mut self, ui: &mut egui::Ui, asset: &Asset) {
        use nw_domain::mux::StreamKind;
        let standalone_subrip = std::path::Path::new(&self.output)
            .extension()
            .and_then(|extension| extension.to_str())
            .is_some_and(|extension| extension.eq_ignore_ascii_case("srt"));
        let matroska = matches!(asset.probe.format.as_str(), "matroska" | "matroska,webm");
        egui::CollapsingHeader::new("Extract one stream").show(ui, |ui| {
            ui.label("Choose a Matroska destination, or .srt for an original SubRip subtitle.");
            if standalone_subrip {
                ui.label("Standalone SRT preserves cue text and timing. Track tags and dispositions are omitted.");
            }
            egui::ScrollArea::vertical().max_height(150.0).show(ui, |ui| {
                for stream in asset.probe.streams.iter().filter(|stream| {
                    matches!(stream.kind, StreamKind::Video | StreamKind::Audio | StreamKind::Subtitle)
                        && !stream.attached_picture()
                }) {
                    let eligible = !standalone_subrip || (matroska && stream.kind == StreamKind::Subtitle
                        && stream.codec == "subrip"
                        && asset.probe.stream_details.get(&stream.index).and_then(|details| details["time_base"].as_str()) == Some("1/1000"));
                    let label = format!("Review {:?} stream {}", stream.kind, stream.index);
                    if ui.add_enabled(eligible && self.request_idle() && !self.output.trim().is_empty(), egui::Button::new(label)).clicked() {
                        self.changed();
                        self.query("streams.extract", json!({"asset_id":asset.id,"stream_index":stream.index,"output":self.output}),
                            Action::Plan(self.generation), ui.ctx());
                    }
                }
            });
        });
    }

    pub(super) fn volume_panel(&mut self, ui: &mut egui::Ui, asset: &Asset) {
        use nw_domain::mux::StreamKind;
        let mut audio = asset
            .probe
            .streams
            .iter()
            .filter(|stream| stream.kind == StreamKind::Audio)
            .peekable();
        if audio.peek().is_none() {
            return;
        }
        let comparable = audio.clone().take(2).count() == 2;
        egui::CollapsingHeader::new("Audio levels").show(ui, |ui| {
            egui::ScrollArea::vertical()
                .max_height(150.0)
                .show(ui, |ui| {
                    for stream in audio {
                        ui.horizontal(|ui| {
                            if comparable {
                                let mut selected =
                                    self.compare_audio_indices.contains(&stream.index);
                                if ui
                                    .add_enabled(
                                        self.request_idle()
                                            && (selected
                                                || self.compare_audio_indices.len() < MAX_TRACKS),
                                        egui::Checkbox::new(
                                            &mut selected,
                                            format!("Compare {}", stream.index),
                                        ),
                                    )
                                    .changed()
                                {
                                    if selected {
                                        self.compare_audio_indices.insert(stream.index);
                                    } else {
                                        self.compare_audio_indices.remove(&stream.index);
                                    }
                                    self.audio_track_report = None;
                                }
                            }
                            if ui
                                .add_enabled(
                                    self.request_idle(),
                                    egui::Button::new(format!("Measure stream {}", stream.index)),
                                )
                                .clicked()
                            {
                                self.volume_measurement = None;
                                self.query(
                                    "media.analyze.volume",
                                    json!({"asset_id":asset.id,"stream_index":stream.index}),
                                    Action::VolumeMeasurement,
                                    ui.ctx(),
                                );
                            }
                            if ui
                                .add_enabled(
                                    self.request_idle(),
                                    egui::Button::new(format!("Measure loudness {}", stream.index)),
                                )
                                .clicked()
                            {
                                self.loudness_measurement = None;
                                self.query(
                                    "media.analyze.loudness",
                                    json!({"asset_id":asset.id,"stream_index":stream.index}),
                                    Action::LoudnessMeasurement,
                                    ui.ctx(),
                                );
                            }
                        });
                    }
                });
            if comparable
                && ui
                    .add_enabled(
                        self.request_idle() && self.compare_audio_indices.len() >= 2,
                        egui::Button::new("Compare selected audio tracks"),
                    )
                    .clicked()
            {
                self.audio_track_report = None;
                self.query(
                    "media.analyze.audio_tracks",
                    json!({"asset_id":asset.id,"stream_indices":self.compare_audio_indices}),
                    Action::CompareAudio,
                    ui.ctx(),
                );
            }
            if let Some(report) = &self.audio_track_report {
                if report.duplicate_groups.is_empty() {
                    ui.label("No matching signals among streams with a known channel layout.");
                }
                for group in &report.duplicate_groups {
                    let indices = group
                        .iter()
                        .map(u32::to_string)
                        .collect::<Vec<_>>()
                        .join(", ");
                    ui.label(format!("Matching streams {indices}"));
                }
            }
            if let Some(measurement) = &self.volume_measurement {
                let display = |level: &Decibels| match level {
                    Decibels::Finite { micro_db } => {
                        format!("{:.2} dBFS", *micro_db as f64 / 1_000_000.0)
                    }
                    Decibels::Silence => "Silence".to_owned(),
                };
                ui.label(format!(
                    "Stream {} · Peak {} · RMS {} · {} samples per channel",
                    measurement.stream_index,
                    display(&measurement.peak),
                    display(&measurement.rms),
                    measurement.samples_per_channel
                ));
            }
            if let Some(measurement) = &self.loudness_measurement {
                let integrated = measurement.integrated_centi_lufs.map_or_else(
                    || "Below the measurement gate".into(),
                    |value| format!("{:.2} LUFS", f64::from(value) / 100.0),
                );
                let true_peak = measurement.true_peak_centi_dbtp.map_or_else(
                    || "No measurable peak".into(),
                    |value| format!("{:.2} dBTP", f64::from(value) / 100.0),
                );
                ui.label(format!(
                    "Stream {} · Integrated {} · True peak {} · Range {:.2} LU · Gate {:.2} LUFS",
                    measurement.stream_index,
                    integrated,
                    true_peak,
                    f64::from(measurement.range_centi_lu) / 100.0,
                    f64::from(measurement.gate_centi_lufs) / 100.0
                ));
            }
        });
    }

    pub(super) fn catalog(&mut self, ui: &mut egui::Ui) {
        let t = self.current_tokens();
        ui.horizontal(|ui| {
            ui.label(
                egui::RichText::new("Media")
                    .size(15.5)
                    .family(egui::FontFamily::Name("Bold".into()))
                    .color(t.text),
            );
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                crate::theme::numeric_chip(
                    ui,
                    t,
                    &self.assets.len().to_string(),
                    52.0,
                    &format!("{} media item(s) loaded", self.assets.len()),
                );
            });
        });
        ui.horizontal(|ui| {
            let idle = !self.waiting && self.pending.is_none();
            if ui
                .add_enabled(idle, egui::Button::new("Refresh media"))
                .clicked()
            {
                self.refresh_assets(ui.ctx());
            }
            let batch_label = if self.batch.is_folder_review() {
                "Folder batch".to_owned()
            } else {
                format!("Batch ({})", self.batch.candidates.len())
            };
            let batch_btn = ui.button(batch_label);
            batch_btn.widget_info(|| {
                egui::WidgetInfo::labeled(egui::Role::Button, true, "Open batch cleanup review")
            });
            if batch_btn.clicked() {
                self.batch.open = true;
            }
        });
        if self.assets_cursor.is_some()
            && ui
                .add_enabled(
                    !self.waiting && self.pending.is_none(),
                    egui::Button::new("Next media page"),
                )
                .clicked()
        {
            self.query(
                "assets.list",
                json!({"cursor":self.assets_cursor}),
                Action::Assets,
                ui.ctx(),
            );
        }
        ui.separator();
        let mut select = None;
        let mut batch_changes = Vec::new();
        let idle = !self.waiting && self.pending.is_none();
        let batch_editable = idle && !self.batch.is_folder_review();
        egui::ScrollArea::vertical()
            .id_salt("asset-catalog")
            .auto_shrink([false, false])
            .show(ui, |ui| {
                for asset in &self.assets {
                    let selected = self.selected.as_ref() == Some(&asset.id);
                    let included_now = self.batch.contains(&asset.id);
                    let name = asset.display_name.as_str();
                    let fill = if selected {
                        t.row_selected
                    } else if included_now {
                        t.accent_soft
                    } else {
                        t.card_bg
                    };
                    let stroke =
                        egui::Stroke::new(1.0, if selected { t.focus } else { t.border_subtle });
                    egui::Frame::NONE
                        .fill(fill)
                        .stroke(stroke)
                        .corner_radius(egui::CornerRadius::same(t.radius_sm))
                        .inner_margin(egui::Margin::symmetric(8, 6))
                        .show(ui, |ui| {
                            ui.set_max_width(ui.available_width());
                            ui.horizontal(|ui| {
                                let mut included = included_now;
                                let cb = ui
                                    .add_enabled(
                                        batch_editable,
                                        egui::Checkbox::without_text(&mut included),
                                    )
                                    .on_hover_text("Include in cleanup batch");
                                cb.widget_info(|| {
                                    egui::WidgetInfo::labeled(
                                        egui::Role::CheckBox,
                                        batch_editable,
                                        format!("Include {name} in cleanup batch"),
                                    )
                                });
                                if cb.changed() {
                                    batch_changes.push((asset.clone(), included));
                                }
                                let item_btn = ui
                                    .add(
                                        egui::Button::selectable(
                                            selected,
                                            egui::RichText::new(name)
                                                .color(if selected { t.text } else { t.text_dim })
                                                .strong(),
                                        )
                                        .truncate(),
                                    )
                                    .on_hover_text(name);
                                item_btn.widget_info(|| {
                                    egui::WidgetInfo::labeled(
                                        egui::Role::Button,
                                        true,
                                        format!("Select media {name}"),
                                    )
                                });
                                if item_btn.clicked() {
                                    select = Some(asset.id.clone());
                                }
                            });
                            let formatted_size = asset
                                .bytes
                                .parse::<u64>()
                                .map(crate::theme::format_bytes)
                                .unwrap_or_else(|_| asset.bytes.clone());
                            let streams_text = format!("{} str", asset.stream_count);
                            ui.horizontal(|ui| {
                                crate::theme::numeric_chip(
                                    ui,
                                    t,
                                    &streams_text,
                                    64.0,
                                    &format!("{} streams", asset.stream_count),
                                );
                                crate::theme::numeric_chip(
                                    ui,
                                    t,
                                    &formatted_size,
                                    96.0,
                                    &format!("{} bytes", asset.bytes),
                                );
                            });
                        });
                    ui.add_space(4.0);
                }
                if self.assets.is_empty() {
                    crate::theme::card_frame(t).show(ui, |ui| {
                        ui.label(
                            egui::RichText::new(
                                "Add a file to inspect its streams and prepare cleanup.",
                            )
                            .color(t.text_dim),
                        );
                    });
                }
            });
        for (asset, included) in batch_changes {
            self.batch_select(&asset, included);
        }
        if let Some(id) = select {
            self.query("assets.inspect", json!({"id":id}), Action::Asset, ui.ctx());
        }
    }
}
