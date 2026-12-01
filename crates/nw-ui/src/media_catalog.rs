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
        if self.asset_detail.as_ref().is_none_or(|previous| {
            previous.id != asset.id || previous.identity.sha256 != asset.identity.sha256
        }) {
            self.chapter_exchange = cleanup::ChapterExchange::default();
            self.inventory_report = Default::default();
            self.contact_sheet = Default::default();
            self.cover_extract = Default::default();
            self.cover_add_asset = None;
            self.video_signal = Default::default();
        }
        if self.asset_detail.as_ref().map(|previous| &previous.id) != Some(&asset.id) {
            #[cfg(target_arch = "wasm32")]
            self.client.close_browser_playback();
            self.intent.disposition_patches.clear();
            self.metadata = Default::default();
            self.chapter_document.clear();
            self.chapter_global_tags = false;
            self.ale_document = None;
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
        egui::CollapsingHeader::new("Extract one stream").show(ui, |ui| {
            ui.label("Set the Matroska output path above and choose an original stream to review.");
            egui::ScrollArea::vertical().max_height(150.0).show(ui, |ui| {
                for stream in asset.probe.streams.iter().filter(|stream| {
                    matches!(stream.kind, StreamKind::Video | StreamKind::Audio | StreamKind::Subtitle)
                        && !stream.attached_picture()
                }) {
                    let label = format!("Review {:?} stream {}", stream.kind, stream.index);
                    if ui.add_enabled(self.request_idle() && !self.output.trim().is_empty(), egui::Button::new(label)).clicked() {
                        self.changed();
                        self.query("streams.extract", json!({"asset_id":asset.id,"stream_index":stream.index,"output":self.output}),
                            Action::Plan(self.generation), ui.ctx());
                    }
                }
            });
        });
    }

    pub(super) fn ale_panel(&mut self, ui: &mut egui::Ui, asset: &Asset) {
        use nw_domain::interchange::ale::Rate;

        egui::CollapsingHeader::new("Avid Log Exchange").show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.label("Log FPS");
                egui::ComboBox::from_id_salt("ale-log-fps")
                    .selected_text(self.ale_rate.label())
                    .show_ui(ui, |ui| {
                        for rate in Rate::ALL {
                            ui.selectable_value(&mut self.ale_rate, rate, rate.label());
                        }
                    });
                if ui
                    .add_enabled(self.request_idle(), egui::Button::new("Prepare ALE"))
                    .clicked()
                {
                    self.ale_document = None;
                    self.query(
                        "interchange.ale.export",
                        json!({"asset_ids":[asset.id],"frame_rate":self.ale_rate}),
                        Action::AleDocument,
                        ui.ctx(),
                    );
                }
                if let Some(document) = &self.ale_document
                    && document.asset_ids.as_slice() == [asset.id.as_str()]
                    && document.frame_rate == self.ale_rate
                    && ui.button("Copy ALE").clicked()
                {
                    ui.ctx().copy_text(document.document.clone());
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
        ui.heading("Media");
        ui.horizontal(|ui| {
            if ui
                .add_enabled(
                    !self.waiting && self.pending.is_none(),
                    egui::Button::new("Refresh media"),
                )
                .clicked()
            {
                self.refresh_assets(ui.ctx());
            }
            let batch_label = if self.batch.is_folder_review() {
                "Folder batch".to_owned()
            } else {
                format!("Batch ({})", self.batch.candidates.len())
            };
            if ui.button(batch_label).clicked() {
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
        egui::ScrollArea::vertical()
            .id_salt("asset-catalog")
            .show(ui, |ui| {
                for asset in &self.assets {
                    let name = asset.display_name.as_str();
                    ui.horizontal(|ui| {
                        let mut included = self.batch.contains(&asset.id);
                        if ui
                            .add_enabled(
                                !self.waiting
                                    && self.pending.is_none()
                                    && !self.batch.is_folder_review(),
                                egui::Checkbox::without_text(&mut included),
                            )
                            .on_hover_text("Include in cleanup batch")
                            .changed()
                        {
                            batch_changes.push((asset.clone(), included));
                        }
                        if ui
                            .selectable_label(self.selected.as_ref() == Some(&asset.id), name)
                            .clicked()
                        {
                            select = Some(asset.id.clone());
                        }
                    });
                    ui.small(format!(
                        "{} streams · {} bytes",
                        asset.stream_count, asset.bytes
                    ));
                }
                if self.assets.is_empty() {
                    ui.label("Add a file to inspect its streams and prepare cleanup.");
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
