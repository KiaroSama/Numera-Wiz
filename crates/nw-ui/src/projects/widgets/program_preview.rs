//! Show the program monitor and retained preview controls.
use super::*;

impl WizApp {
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
            projects::{EntityId, ProjectId, Revision},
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
        Ok((
            OpenRequest {
                project_id: ProjectId::parse(group.key.project.clone())
                    .map_err(|error| error.message)?,
                sequence_id: EntityId::parse(sequence).map_err(|error| error.message)?,
                revision: Revision::parse(&group.key.revision).map_err(|error| error.message)?,
                range,
                width: 320,
                height: 180,
                audio,
            },
            start,
        ))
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
            self.projects.native_picture = None;
        } else if visible && retained {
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
            let params = json!({"sequence_id":sequence,"revision":group.key.revision,"range":group.view.range});
            let Some(capture) = self.new_request(
                nw_domain::preview::PROGRAM_PLAYBACK_COMMAND,
                params,
                Some(project),
            ) else {
                return;
            };
            let mailbox = crate::NativePictureMailbox::default();
            mailbox.set_display_deadline(std::time::Instant::now());
            self.client.play_retained_program(
                capture,
                frame_rate,
                audio,
                mailbox.clone(),
                ui.ctx().clone(),
            );
            self.projects.preview_frame = None;
            self.projects.native_picture = Some(NativePictureView {
                mailbox,
                requested_time: None,
                picture: None,
                active: true,
            });
        } else if short || visible {
            match self.prepare_raw_native_picture(group, sequence, visible) {
                Ok((request, requested_time)) => {
                    let mailbox = crate::NativePictureMailbox::default();
                    self.client
                        .play_native_picture(request, mailbox.clone(), ui.ctx().clone());
                    self.projects.preview_frame = None;
                    self.projects.native_picture = Some(NativePictureView {
                        mailbox,
                        requested_time,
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
                let width = ui.available_width().clamp(1.0, 640.0);
                ui.image((texture.id(), egui::vec2(width, width * 180.0 / 320.0)));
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
                let at = &mut self.projects.forms.preview_at;
                rational(ui, "Sequence time (seconds)", at);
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
                        #[cfg(not(target_arch = "wasm32"))]
                        {
                            self.projects.native_picture = None;
                        }
                        *at = ExactForm::new(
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
            #[cfg(not(target_arch = "wasm32"))]
            self.native_picture(ui, group, sequence, idle);
            #[cfg(target_arch = "wasm32")]
            if let Some(settings) = group.sequence.as_ref().map(|sequence| &sequence.settings)
                && crate::web::source_segment::supported()
                && ui.add_enabled(idle, egui::Button::new("Prepare timeline playback")).clicked()
            {
                let window = self.projects.forms.preview_at.value().and_then(|start| {
                    nw_domain::preview::program_window(start, settings.frame_rate, settings.sample_rate)
                        .map_err(|error| error.message)
                });
                match window {
                    Ok(range) => {
                        self.client.close_browser_playback();
                        self.query_with_project(
                            nw_domain::preview::PROGRAM_SEGMENT_COMMAND,
                            json!({"sequence_id":sequence,"revision":group.key.revision,"range":range}),
                            Some(ProjectRef { id: group.key.project.clone(), expected_revision: None }),
                            self.project_action(Phase::ProgramSegment),
                            ui.ctx(),
                        );
                    }
                    Err(error) => self.error = Some(error),
                }
            }
            #[cfg(target_arch = "wasm32")]
            if crate::web::source_segment::supported()
                && ui.add_enabled(idle && group.sequence.is_some(), egui::Button::new("Play visible range")).clicked()
            {
                let input = nw_domain::commands::parse::<nw_domain::preview::ProgramPlaybackRequest>(json!({
                    "project_id":group.key.project,
                    "selection":{"sequence_id":sequence,"revision":group.key.revision,"range":group.view.range},
                }));
                match input {
                    Ok(input) => self.client.open_browser_program(input),
                    Err(error) => self.error = Some(error.message),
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
