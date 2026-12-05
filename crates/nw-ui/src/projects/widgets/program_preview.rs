//! Show the program monitor and retained preview controls.
use super::*;
use nw_domain::{
    preview::{ProgramPreviewResolution, ProgramSegmentInput},
    projects::{EntityId, Revision},
};

impl WizApp {
    pub(in crate::projects) fn prepare_program_selection(
        &self,
        group: &Group,
        sequence: &str,
        range: TimeRange,
    ) -> Result<ProgramSegmentInput, String> {
        let rate = group
            .sequence
            .as_ref()
            .ok_or("Select a sequence")?
            .settings
            .frame_rate;
        let resolution = self.projects.forms.program_resolution;
        resolution
            .validate_program_preview(range, rate)
            .map_err(|error| error.message)?;
        Ok(ProgramSegmentInput {
            sequence_id: EntityId::parse(sequence).map_err(|error| error.message)?,
            revision: Revision::parse(&group.key.revision).map_err(|error| error.message)?,
            range,
            resolution,
        })
    }

    pub(in crate::projects) fn set_program_resolution(
        &mut self,
        resolution: ProgramPreviewResolution,
    ) {
        if self.projects.forms.program_resolution != resolution {
            self.stop_project_playback();
            self.projects.forms.program_resolution = resolution;
        }
    }

    fn program_resolution_control(&mut self, ui: &mut egui::Ui) {
        let label = |value| match value {
            ProgramPreviewResolution::Compact => "Compact (320 × 180)",
            ProgramPreviewResolution::Hd720p => "720p (1280 × 720)",
        };
        let mut resolution = self.projects.forms.program_resolution;
        egui::ComboBox::from_id_salt("program-preview-resolution")
            .selected_text(label(resolution))
            .show_ui(ui, |ui| {
                for profile in [
                    ProgramPreviewResolution::Compact,
                    ProgramPreviewResolution::Hd720p,
                ] {
                    ui.selectable_value(&mut resolution, profile, label(profile));
                }
            })
            .response
            .on_hover_text(
                "Program preview resolution. 720p supports up to two seconds at up to 30 fps.",
            );
        self.set_program_resolution(resolution);
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub(in crate::projects) fn prepare_raw_native_picture(
        &self,
        group: &Group,
        sequence: &str,
        visible: bool,
    ) -> Result<
        (
            nw_domain::preview::native_wire::OpenRequest,
            Option<Rational>,
        ),
        String,
    > {
        use nw_domain::{
            preview::{native_wire::OpenRequest, program_window},
            projects::ProjectId,
        };

        let settings = &group.sequence.as_ref().ok_or("Select a sequence")?.settings;
        let audio = self.projects.forms.native_preview_sound;
        let sample_rate = settings.sample_rate;
        if sample_rate == 0 {
            return Err("The selected sequence has no sample clock".into());
        }
        let (range, start) = if visible {
            (group.view.range, None)
        } else {
            let start = self.projects.forms.preview_at.value()?;
            let common_sample_grid = if audio {
                let ratio =
                    Rational::new(i64::from(sample_rate), 48_000).map_err(|error| error.message)?;
                sample_rate / ratio.numerator() as u32
            } else {
                sample_rate
            };
            let range = program_window(start, settings.frame_rate, common_sample_grid)
                .map_err(|error| error.message)?;
            (range, Some(start))
        };
        let selection = self.prepare_program_selection(group, sequence, range)?;
        let (width, height) = selection.resolution.dimensions();
        Ok((
            OpenRequest {
                project_id: ProjectId::parse(group.key.project.clone())
                    .map_err(|error| error.message)?,
                sequence_id: selection.sequence_id,
                revision: selection.revision,
                range,
                width,
                height,
                audio,
            },
            start,
        ))
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub(in crate::projects) fn start_retained_native_picture(
        &mut self,
        group: &Group,
        sequence: &str,
        ctx: &egui::Context,
    ) {
        let Some(settings) = group.sequence.as_ref().map(|sequence| &sequence.settings) else {
            return;
        };
        let audio = self.projects.forms.native_preview_sound;
        let frame_rate = settings.frame_rate;
        if let Err(error) = nw_domain::preview::program_delivery::validate_native_monitor_timing(
            group.view.range,
            frame_rate,
        ) {
            self.error = Some(error.message);
            return;
        }
        let project = ProjectRef {
            id: group.key.project.clone(),
            expected_revision: None,
        };
        let selection = match self.prepare_program_selection(group, sequence, group.view.range) {
            Ok(selection) => selection,
            Err(problem) => {
                self.error = Some(problem);
                return;
            }
        };
        let (width, height) = selection.resolution.dimensions();
        let Some(capture) = self.new_request(
            nw_domain::preview::PROGRAM_PLAYBACK_COMMAND,
            json!(selection),
            Some(project),
        ) else {
            return;
        };
        self.stop_project_playback();
        let mailbox = crate::NativePictureMailbox::for_generation(self.projects.program_generation);
        mailbox.set_display_deadline(std::time::Instant::now());
        self.client
            .play_retained_program(capture, frame_rate, audio, mailbox.clone(), ctx.clone());
        self.projects.preview_frame = None;
        self.projects.native_picture = Some(NativePictureView {
            mailbox,
            requested_time: None,
            dimensions: (width as usize, height as usize),
            picture: None,
            active: true,
        });
    }

    #[cfg(not(target_arch = "wasm32"))]
    fn native_picture(&mut self, ui: &mut egui::Ui, group: &Group, sequence: &str, idle: bool) {
        let raw = self.client.supports_native_picture();
        let retained = self.client.supports_retained_program();
        if !raw && !retained {
            return;
        }
        let current_time = self.projects.forms.preview_at.value().ok();
        if self.projects.native_picture.as_ref().is_some_and(|view| {
            view.requested_time.is_some() && view.requested_time != current_time
        }) {
            self.projects.native_picture = None;
        }
        let playing = self
            .projects
            .native_picture
            .as_ref()
            .is_some_and(|view| view.active);
        ui.add_enabled(
            idle && !playing,
            egui::Checkbox::new(&mut self.projects.forms.native_preview_sound, "Sound"),
        );
        let short = ui
            .add_enabled(
                idle && !playing && raw,
                egui::Button::new("Play timeline window"),
            )
            .clicked();
        let visible = ui
            .add_enabled(idle && !playing, egui::Button::new("Play visible range"))
            .clicked();
        if playing && ui.button("Stop playback").clicked() {
            self.stop_project_playback();
        } else if visible && retained {
            self.start_retained_native_picture(group, sequence, ui.ctx());
        } else if short || visible {
            match self.prepare_raw_native_picture(group, sequence, visible) {
                Ok((request, requested_time)) => {
                    self.stop_project_playback();
                    let dimensions = (request.width as usize, request.height as usize);
                    let mailbox = crate::NativePictureMailbox::for_generation(
                        self.projects.program_generation,
                    );
                    self.client
                        .play_native_picture(request, mailbox.clone(), ui.ctx().clone());
                    self.projects.preview_frame = None;
                    self.projects.native_picture = Some(NativePictureView {
                        mailbox,
                        requested_time,
                        dimensions,
                        picture: None,
                        active: true,
                    });
                }
                Err(problem) => self.error = Some(problem),
            }
        }
        if let Some(view) = self.projects.native_picture.as_mut() {
            if !view.mailbox.display_allowed() {
                view.picture = None;
            }
            let (frame, outcome) = view.mailbox.take();
            if let Some(frame) = frame {
                if (frame.width, frame.height) != view.dimensions
                    || frame.rgba.len() != frame.width * frame.height * 4
                {
                    view.mailbox.cancel();
                    view.picture = None;
                    view.active = false;
                    self.error =
                        Some("Decoded Program picture differs from its selected raster".into());
                    return;
                }
                let rgba = egui::ColorImage::from_rgba_unmultiplied(
                    [frame.width, frame.height],
                    &frame.rgba,
                );
                if let Some((at, image)) = view.picture.as_mut() {
                    *at = frame.at;
                    image.set(rgba, egui::TextureOptions::LINEAR);
                } else {
                    let texture =
                        ui.ctx()
                            .load_texture("native-program", rgba, egui::TextureOptions::LINEAR);
                    view.picture = Some((frame.at, texture));
                }
            }
            if let Some(result) = outcome {
                view.active = false;
                if let Err(error) = result {
                    self.error = Some(error);
                }
            }
            if let Some((at, texture)) = &view.picture {
                ui.small(format!("Sequence time {} s", exact(*at)));
                let [decoded_width, decoded_height] = texture.size();
                let width = ui.available_width().clamp(1.0, 640.0);
                ui.image((
                    texture.id(),
                    egui::vec2(width, width * decoded_height as f32 / decoded_width as f32),
                ));
            } else if view.active {
                ui.small("Preparing picture...");
            }
        }
    }

    pub(super) fn timeline_preview(&mut self, ui: &mut egui::Ui, group: &Group) {
        let Some(sequence) = &group.view.sequence else {
            return;
        };
        ui.collapsing("Timeline frame", |ui| {
            let idle = self.request_idle() && !self.projects.stale && !self.projects.source_form;
            ui.add_enabled_ui(idle, |ui| {
                let before = self.projects.forms.preview_at.value().ok();
                rational(
                    ui,
                    "Sequence time (seconds)",
                    &mut self.projects.forms.preview_at,
                );
                if self.projects.forms.preview_at.value().ok() != before {
                    self.stop_project_playback();
                }
                let at = &self.projects.forms.preview_at;
                let mut request = None;
                ui.horizontal_wrapped(|ui| {
                    if ui.button("Decode timeline frame").clicked() {
                        request = Some(at.value());
                    }
                    if let Some(sequence) = &group.sequence {
                        for (frames, label) in [(-1, "Previous frame"), (1, "Next frame")] {
                            let adjacent = at.stepped_frame(sequence.settings.frame_rate, frames);
                            if ui
                                .add_enabled(adjacent.is_ok(), egui::Button::new(label))
                                .clicked()
                            {
                                request = Some(adjacent);
                            }
                        }
                    }
                });
                match request {
                    Some(Ok(time)) => {
                        self.stop_project_playback();
                        self.projects.forms.preview_at = ExactForm::new(
                            &time.numerator().to_string(),
                            &time.denominator().to_string(),
                        );
                        self.projects.preview_frame = None;
                        self.query_with_project(
                            "timeline.preview_frame",
                            json!({"sequence_id":sequence,"revision":group.key.revision,"at":time}),
                            Some(ProjectRef {
                                id: group.key.project.clone(),
                                expected_revision: None,
                            }),
                            self.project_action(Phase::PreviewFrame),
                            ui.ctx(),
                        );
                    }
                    Some(Err(error)) => self.error = Some(error),
                    None => {}
                }
            });
            if group.sequence.is_some() && !self.projects.source_form {
                self.program_resolution_control(ui);
            }
            #[cfg(not(target_arch = "wasm32"))]
            self.native_picture(ui, group, sequence, idle);
            #[cfg(target_arch = "wasm32")]
            if let Some(settings) = group.sequence.as_ref().map(|sequence| &sequence.settings)
                && crate::web::source_segment::supported()
                && ui
                    .add_enabled(idle, egui::Button::new("Prepare timeline playback"))
                    .clicked()
            {
                let window = self.projects.forms.preview_at.value().and_then(|start| {
                    nw_domain::preview::program_window(
                        start,
                        settings.frame_rate,
                        settings.sample_rate,
                    )
                    .map_err(|error| error.message)
                });
                let selection =
                    window.and_then(|range| self.prepare_program_selection(group, sequence, range));
                match selection {
                    Ok(selection) => {
                        self.stop_project_playback();
                        self.query_with_project(
                            nw_domain::preview::PROGRAM_SEGMENT_COMMAND,
                            json!(selection),
                            Some(ProjectRef {
                                id: group.key.project.clone(),
                                expected_revision: None,
                            }),
                            self.project_action(Phase::ProgramSegment(
                                self.projects.program_generation,
                            )),
                            ui.ctx(),
                        );
                    }
                    Err(error) => self.error = Some(error),
                }
            }
            #[cfg(target_arch = "wasm32")]
            if crate::web::source_segment::supported()
                && ui
                    .add_enabled(
                        idle && group.sequence.is_some(),
                        egui::Button::new("Play visible range"),
                    )
                    .clicked()
            {
                use nw_domain::{preview::ProgramPlaybackRequest, projects::ProjectId};
                let input = self
                    .prepare_program_selection(group, sequence, group.view.range)
                    .and_then(|selection| {
                        let project_id = ProjectId::parse(group.key.project.clone())
                            .map_err(|error| error.message)?;
                        Ok(ProgramPlaybackRequest {
                            project_id,
                            selection,
                        })
                    });
                match input {
                    Ok(input) => {
                        self.stop_project_playback();
                        self.client.open_browser_program(input);
                    }
                    Err(error) => self.error = Some(error),
                }
            }
            self.program_save_panel(ui, group, idle);
            if let Some((at, texture)) = &self.projects.preview_frame
                && self.projects.forms.preview_at.value().ok() == Some(*at)
            {
                let width = ui
                    .available_width()
                    .clamp(1.0, (nw_domain::preview::WIDTH * 2) as f32);
                let height =
                    width * nw_domain::preview::HEIGHT as f32 / nw_domain::preview::WIDTH as f32;
                ui.image((texture.id(), egui::vec2(width, height)));
            }
            self.timeline_scope_controls(ui, group, idle);
            self.project_frame_export_panel(ui, group, idle);
            self.project_gif_export_panel(ui, group, idle);
            self.project_marker_csv_panel(ui, group);
        });
        if let (Some(track), Some(settings)) = (&group.view.track, &group.track)
            && settings.kind == TrackKind::Video
        {
            ui.collapsing("Export picture track as EDL", |ui| {
                let ready = self.project_ready();
                if ui.add_enabled(ready, egui::Button::new("Prepare cut list")).clicked() {
                    self.projects.edl = None;
                    self.query_with_project(
                        "interchange.edl.export",
                        json!({"sequence_id":sequence,"track_id":track,"revision":group.key.revision,"range":group.view.range}),
                        Some(ProjectRef { id: group.key.project.clone(), expected_revision: None }),
                        self.project_action(Phase::EdlExport),
                        ui.ctx(),
                    );
                }
                if let Some(edl) = &self.projects.edl {
                    ui.horizontal_wrapped(|ui| {
                        if ui.button("Copy EDL").clicked() {
                            ui.ctx().copy_text(edl.document.clone());
                        }
                        if ui.button("Copy reel map").clicked() {
                            match serde_json::to_string_pretty(&edl.reels) {
                                Ok(text) => ui.ctx().copy_text(text),
                                Err(error) => self.error = Some(error.to_string()),
                            }
                        }
                    });
                }
            });
            if let Some(sequence_settings) =
                group.sequence.as_ref().map(|sequence| &sequence.settings)
            {
                let rate = sequence_settings.frame_rate;
                let fps = rate.numerator();
                if rate.denominator() == 1 && matches!(fps, 24 | 25 | 30) {
                    ui.collapsing("Import picture cut list", |ui| {
                        let ready = self.project_ready();
                        let forms = &mut self.projects.forms;
                        let limit = nw_domain::interchange::MAX_DOCUMENT_BYTES;
                        ui.add(egui::TextEdit::multiline(&mut forms.edl_document)
                            .hint_text("CMX 3600 cut list").desired_rows(5).char_limit(limit));
                        ui.add(egui::TextEdit::multiline(&mut forms.edl_reels)
                            .hint_text("JSON reel map, if the list contains media reels").desired_rows(3).char_limit(limit));
                        let can_apply = ready && !forms.edl_document.trim().is_empty();
                        if ui.add_enabled(can_apply, egui::Button::new("Apply cut list")).clicked() {
                            if forms.edl_document.len().max(forms.edl_reels.len()) > limit {
                                self.error = Some("EDL input exceeds 16 KiB".into());
                                return;
                            }
                            let reels = if forms.edl_reels.trim().is_empty() {
                                Ok(json!([]))
                            } else {
                                nw_domain::commands::decode_json(forms.edl_reels.as_bytes())
                            };
                            match reels {
                                Ok(reels) => {
                                    let parameters = json!({"sequence_id":sequence,"track_id":track,
                                        "frames_per_second":fps,"document":forms.edl_document,"reels":reels});
                                    self.mutate_project("interchange.edl.import", parameters, ui.ctx());
                                }
                                Err(error) => self.error = Some(error.message),
                            }
                        }
                    });
                }
            }
        }
        if let Some(track) = &group.view.track {
            for format in [
                TrackExchange::Otio,
                TrackExchange::Fcp7,
                TrackExchange::Fcpxml,
                TrackExchange::Aaf,
                TrackExchange::Omf,
            ] {
                let (heading, copy, hint, export_command, import_command) = match format {
                    TrackExchange::Otio => (
                        "OpenTimelineIO",
                        "Copy OTIO",
                        "OpenTimelineIO JSON",
                        "interchange.otio.export",
                        "interchange.otio.import",
                    ),
                    TrackExchange::Fcp7 => (
                        "Final Cut Pro 7 XML",
                        "Copy XML",
                        "Final Cut Pro 7 XML",
                        "interchange.fcp7.export",
                        "interchange.fcp7.import",
                    ),
                    TrackExchange::Fcpxml => (
                        "Final Cut Pro XML",
                        "Copy FCPXML",
                        "Final Cut Pro XML",
                        "interchange.fcpxml.export",
                        "interchange.fcpxml.import",
                    ),
                    TrackExchange::Aaf => (
                        "AAF",
                        "Copy Base64 document",
                        "Linked AAF document in Base64",
                        "interchange.aaf.export",
                        "interchange.aaf.import",
                    ),
                    TrackExchange::Omf => (
                        "OMF 2",
                        "Copy Base64 document",
                        "Linked OMF 2 document in Base64",
                        "interchange.omf.export",
                        "interchange.omf.import",
                    ),
                };
                ui.collapsing(heading, |ui| {
                    let ready = self.project_ready();
                    if ui.add_enabled(ready, egui::Button::new("Prepare track export")).clicked() {
                        self.projects.track_documents.remove(&format);
                        self.query_with_project(
                            export_command,
                            json!({"sequence_id":sequence,"track_id":track,"revision":group.key.revision,"range":group.view.range}),
                            Some(ProjectRef { id: group.key.project.clone(), expected_revision: None }),
                            self.project_action(Phase::TrackExport(format)),
                            ui.ctx(),
                        );
                    }
                    if let Some(document) = self.projects.track_documents.get(&format) {
                        ui.horizontal_wrapped(|ui| {
                            if ui.button(copy).clicked() {
                                ui.ctx().copy_text(document.document.clone());
                            }
                            if ui.button("Copy media bindings").clicked() {
                                match serde_json::to_string_pretty(&document.sources) {
                                    Ok(text) => ui.ctx().copy_text(text),
                                    Err(error) => self.error = Some(error.to_string()),
                                }
                            }
                        });
                    }
                    use nw_domain::interchange::{MAX_BINARY_IMPORT_BASE64_BYTES, MAX_OTIO_BYTES};
                    let (document, bindings) = self.projects.forms.track_imports.entry(format).or_default();
                    let document_limit = if format.is_binary() { MAX_BINARY_IMPORT_BASE64_BYTES } else { MAX_OTIO_BYTES };
                    ui.add(egui::TextEdit::multiline(document)
                        .hint_text(hint).desired_rows(5).char_limit(document_limit));
                    ui.add(egui::TextEdit::multiline(bindings)
                        .hint_text("JSON media bindings for external clips").desired_rows(3).char_limit(MAX_OTIO_BYTES));
                    let can_apply = ready && !document.trim().is_empty();
                    if ui.add_enabled(can_apply, egui::Button::new("Import at range start")).clicked() {
                        if document.len() > document_limit || bindings.len() > MAX_OTIO_BYTES {
                            self.error = Some(format!("{heading} document or media bindings exceed the size limit"));
                            return;
                        }
                        let sources = if bindings.trim().is_empty() {
                            Ok(json!([]))
                        } else {
                            nw_domain::commands::decode_json(bindings.as_bytes())
                        };
                        match sources {
                            Ok(sources) => {
                                let field = if format.is_binary() { "document_base64" } else { "document" };
                                let mut input = json!({"sequence_id":sequence,"track_id":track,
                                    "start":group.view.range.start,"sources":sources});
                                input[field] = json!(document.as_str());
                                self.mutate_project(import_command, input, ui.ctx());
                            }
                            Err(error) => self.error = Some(error.message),
                        }
                    }
                });
            }
        }
        self.timeline_export_controls(ui, group);
        self.collection_preview_controls(ui, group, sequence);
        self.project_mix_peak_controls(ui, group, sequence);
    }
}
