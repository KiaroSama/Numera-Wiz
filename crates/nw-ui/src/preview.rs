//! Shared native/browser display of an authenticated registered-source frame.
use super::{Action, WizApp, preview_save::PreviewSave};
use base64::{Engine as _, engine::general_purpose::STANDARD};
use eframe::egui;
use nw_domain::{commands::Request, mux::StreamKind, preview, records::Asset};
use preview::nvdec::ComputePolicy;
use serde_json::{Value, json};

#[derive(Default)]
pub(super) struct SourcePreview {
    asset_id: Option<String>,
    asset_sha256: Option<String>,
    stream: Option<u32>,
    frame: u32,
    texture: Option<egui::TextureHandle>,
    reveal_frame: bool,
    nvidia_device: String,
    native_nvdec: bool,
    audio_stream: Option<u32>,
    pub(super) save: PreviewSave,
}

impl WizApp {
    #[cfg(test)]
    pub(super) fn fixture_project_source_frame(
        &mut self,
        asset_id: &str,
        stream: u32,
        frame: u32,
        ctx: &egui::Context,
    ) {
        self.source_preview = SourcePreview {
            asset_id: Some(asset_id.into()),
            stream: Some(stream),
            frame,
            texture: Some(ctx.load_texture(
                "source-frame-controller-fixture",
                egui::ColorImage::from_rgba_unmultiplied([1, 1], &[0, 0, 0, 255]),
                egui::TextureOptions::LINEAR,
            )),
            ..Default::default()
        };
    }

    pub(super) fn displayed_source_frame(&self, asset_id: &str, stream: u32) -> Option<u32> {
        let preview = &self.source_preview;
        (preview.asset_id.as_deref() == Some(asset_id)
            && preview.stream == Some(stream)
            && preview.texture.is_some())
        .then_some(preview.frame)
    }

    pub(super) fn accept_matched_source_preview(
        &mut self,
        request: &Request,
        result: Value,
        asset: &Asset,
        stream: u32,
        frame: u32,
        ctx: &egui::Context,
    ) -> Result<(), String> {
        if self.source_preview.save.active() {
            return Err("Finish the current source save before opening Match Frame".into());
        }
        let (image, native_nvdec) =
            decode_source_preview(request, result, asset, Some(stream), frame)?;
        if self.source_preview.asset_id.as_deref() != Some(asset.id.as_str())
            || self.source_preview.asset_sha256.as_deref() != Some(asset.identity.sha256.as_str())
        {
            self.source_preview = SourcePreview::default();
        }
        self.source_preview.asset_id = Some(asset.id.clone());
        self.source_preview.asset_sha256 = Some(asset.identity.sha256.clone());
        self.source_preview.stream = Some(stream);
        self.source_preview.frame = frame;
        self.source_preview.native_nvdec = native_nvdec;
        if let Some(handle) = &mut self.source_preview.texture {
            handle.set(image, egui::TextureOptions::LINEAR);
        } else {
            self.source_preview.texture =
                Some(ctx.load_texture("source-frame-preview", image, egui::TextureOptions::LINEAR));
        }
        self.source_preview.reveal_frame = true;
        Ok(())
    }

    pub(super) fn preview_source_panel(&mut self, ui: &mut egui::Ui, asset: &Asset) {
        if self.source_preview.asset_id.as_deref() != Some(asset.id.as_str())
            || self.source_preview.asset_sha256.as_deref() != Some(asset.identity.sha256.as_str())
        {
            self.source_preview = SourcePreview {
                asset_id: Some(asset.id.clone()),
                asset_sha256: Some(asset.identity.sha256.clone()),
                ..Default::default()
            };
            #[cfg(target_arch = "wasm32")]
            self.client.close_browser_playback();
        }
        let mut videos = asset
            .probe
            .streams
            .iter()
            .filter(|stream| stream.kind == StreamKind::Video && !stream.attached_picture());
        let Some(first) = videos.next() else {
            return;
        };
        let idle = self.request_idle() && !self.source_preview.save.active();
        let local_gpu_owner = self.client.can_select_owner_nvdec();
        let still_image = asset.probe.is_still_image();
        let mut request = None;
        let mut save = None;
        #[cfg(target_arch = "wasm32")]
        let mut playback = None;
        let reveal_frame = std::mem::take(&mut self.source_preview.reveal_frame);
        let panel =
            egui::CollapsingHeader::new("Source frame preview").open(reveal_frame.then_some(true));
        panel.show(ui, |ui| {
            let state = &mut self.source_preview;
            let stream = state.stream.get_or_insert(first.index);
            let mut changed = false;
            ui.add_enabled_ui(idle, |ui| {
                ui.horizontal_wrapped(|ui| {
                    if still_image {
                        *stream = first.index;
                        state.frame = 0;
                        ui.label("Still image");
                    } else {
                        egui::ComboBox::from_id_salt("source-preview-stream")
                            .selected_text(format!("Video stream {stream}"))
                            .show_ui(ui, |ui| {
                                for video in std::iter::once(first).chain(videos) {
                                    changed |= ui
                                        .selectable_value(
                                            stream,
                                            video.index,
                                            format!("Video stream {}", video.index),
                                        )
                                        .changed();
                                }
                            });
                        ui.label("Frame index");
                        changed |= ui
                            .add(
                                egui::DragValue::new(&mut state.frame)
                                    .range(0..=preview::MAX_FRAME),
                            )
                            .changed();
                    }
                    if ui.button("Decode frame").clicked() {
                        request = Some((*stream, state.frame, None));
                    }
                });
                if !still_image {
                    ui.collapsing("NVIDIA decode", |ui| {
                        if !local_gpu_owner {
                            ui.small("NVIDIA decode requires the local Windows x64 owner.");
                            return;
                        }
                        let profile = match preview::nvdec::Profile::for_source(asset, *stream) {
                            Ok(profile) => profile,
                            Err(error) => {
                                ui.small(error.message);
                                return;
                            }
                        };
                        let label = ui.label("NVIDIA GPU UUID");
                        ui.text_edit_singleline(&mut state.nvidia_device)
                            .labelled_by(label.id);
                        let required =
                            ComputePolicy::required_profile(state.nvidia_device.trim(), profile)
                                .ok();
                        if ui
                            .add_enabled(
                                state.frame == 0 && required.is_some(),
                                egui::Button::new("Decode first frame with NVIDIA"),
                            )
                            .clicked()
                        {
                            request = Some((*stream, state.frame, required));
                        }
                    });
                }
                if !still_image {
                    ui.horizontal_wrapped(|ui| {
                        egui::ComboBox::from_id_salt("source-playback-audio")
                            .selected_text(state.audio_stream.map_or_else(
                                || "No sound".to_owned(),
                                |index| format!("Audio stream {index}"),
                            ))
                            .show_ui(ui, |ui| {
                                ui.selectable_value(&mut state.audio_stream, None, "No sound");
                                for audio in asset.probe.streams.iter().filter(|stream| {
                                    stream.kind == StreamKind::Audio
                                        && asset
                                            .probe
                                            .stream_details
                                            .get(&stream.index)
                                            .is_some_and(|detail| {
                                                detail["channel_layout"] == "stereo"
                                                    && detail["sample_rate"] == "48000"
                                            })
                                }) {
                                    ui.selectable_value(
                                        &mut state.audio_stream,
                                        Some(audio.index),
                                        format!("Audio stream {}", audio.index),
                                    );
                                }
                            });
                        #[cfg(target_arch = "wasm32")]
                        if crate::web::source_segment::supported()
                            && ui.button("Open two-second video preview").clicked()
                        {
                            playback = Some((*stream, state.audio_stream));
                        }
                    });
                }
            });
            if changed || request.is_some() {
                state.texture = None;
                state.native_nvdec = false;
            }
            if let Some(texture) = &state.texture {
                if state.native_nvdec {
                    ui.label("Decoded on the selected NVIDIA GPU");
                }
                let width = ui.available_width().clamp(1.0, (preview::WIDTH * 2) as f32);
                let height = width * preview::HEIGHT as f32 / preview::WIDTH as f32;
                let image = ui.image((texture.id(), egui::vec2(width, height)));
                if reveal_frame {
                    image.scroll_to_me(Some(egui::Align::Center));
                }
            }
            if !still_image {
                state.save.show(ui, "source");
                if !state.save.active()
                    && ui
                        .add_enabled(idle, egui::Button::new("Save two-second source preview…"))
                        .clicked()
                {
                    save = Some((*stream, state.audio_stream));
                }
            }
        });
        if let Some((stream_index, frame, compute)) = request {
            let input = preview::FrameInput {
                asset_id: asset.id.clone(),
                stream_index,
                frame,
                compute,
            };
            self.query(
                "media.preview_frame",
                serde_json::to_value(input).expect("Source preview input is fixed"),
                Action::SourcePreview,
                ui.ctx(),
            );
        }
        if let Some((video_stream, audio_stream)) = save {
            self.start_source_preview_save(asset, video_stream, audio_stream, ui.ctx());
        }
        #[cfg(target_arch = "wasm32")]
        if let Some((video_stream, audio_stream)) = playback {
            self.client.close_browser_playback();
            self.query(
                "previews.source_segment",
                json!({"asset_id":asset.id,"video_stream":video_stream,"audio_stream":audio_stream}),
                Action::SourceSegment,
                ui.ctx(),
            );
        }
    }

    pub(crate) fn start_source_preview_save(
        &mut self,
        asset: &Asset,
        video_stream: u32,
        audio_stream: Option<u32>,
        ctx: &egui::Context,
    ) {
        if !self.request_idle() || self.source_preview.save.active() || asset.probe.is_still_image()
        {
            return;
        }
        let selection = preview::SourceSegmentInput {
            asset_id: asset.id.clone(),
            video_stream,
            audio_stream,
        };
        let Some(request) = self.new_request("previews.source_segment", json!(selection), None)
        else {
            return;
        };
        let source_sha256 = asset.identity.sha256.clone();
        let client = &self.client;
        self.source_preview.save.start(ctx, |control, reply| {
            client.save_source_preview(request, source_sha256, control, reply);
        });
    }

    #[cfg(target_arch = "wasm32")]
    pub(super) fn accept_source_segment(
        &mut self,
        result: Value,
        request: &nw_domain::commands::Request,
    ) -> Result<(), String> {
        let reply: preview::SourceSegment =
            serde_json::from_value(result).map_err(|error| error.to_string())?;
        let selected = self
            .source_preview_asset()
            .ok_or("Select a source to play")?;
        let expected: preview::SourceSegmentInput = serde_json::from_value(request.params.clone())
            .map_err(|error| format!("Invalid source preview request: {error}"))?;
        if reply.selection != expected
            || reply.selection.asset_id != selected.id
            || reply.source_sha256 != selected.identity.sha256
            || Some(reply.selection.video_stream) != self.source_preview.stream
            || reply.selection.audio_stream != self.source_preview.audio_stream
        {
            return Err("The preview does not match the selected video and audio streams".into());
        }
        self.client
            .open_browser_playback(reply.into(), "Source preview", None);
        Ok(())
    }

    pub(super) fn accept_source_preview(
        &mut self,
        request: &Request,
        result: Value,
        ctx: &egui::Context,
    ) -> Result<(), String> {
        let asset = self
            .source_preview_asset()
            .ok_or("No source selected for preview")?;
        let (image, native_nvdec) = decode_source_preview(
            request,
            result,
            asset,
            self.source_preview.stream,
            self.source_preview.frame,
        )?;
        self.source_preview.native_nvdec = native_nvdec;
        if let Some(handle) = &mut self.source_preview.texture {
            handle.set(image, egui::TextureOptions::LINEAR);
        } else {
            self.source_preview.texture =
                Some(ctx.load_texture("source-frame-preview", image, egui::TextureOptions::LINEAR));
        }
        Ok(())
    }

    fn source_preview_asset(&self) -> Option<&Asset> {
        if self.projects.active {
            self.project_monitor_asset()
        } else {
            self.asset_detail
                .as_deref()
                .filter(|asset| self.selected.as_ref() == Some(&asset.id))
        }
    }
}

fn decode_source_preview(
    request: &Request,
    result: Value,
    asset: &Asset,
    stream: Option<u32>,
    frame: u32,
) -> Result<(egui::ColorImage, bool), String> {
    let input: preview::FrameInput =
        serde_json::from_value(request.params.clone()).map_err(|error| error.to_string())?;
    let reply: preview::Frame =
        serde_json::from_value(result).map_err(|error| error.to_string())?;
    if request.command.id != "media.preview_frame"
        || reply.asset_id != asset.id
        || reply.asset_id != input.asset_id
        || reply.stream_index != input.stream_index
        || reply.frame != input.frame
        || reply.source_sha256 != asset.identity.sha256
        || reply.width != preview::WIDTH
        || reply.height != preview::HEIGHT
        || Some(reply.stream_index) != stream
        || reply.frame != frame
        || reply.rgba_base64.len() != preview::RGBA_BYTES.div_ceil(3) * 4
    {
        return Err("The preview does not match the selected source and frame".into());
    }
    let pixels = STANDARD
        .decode(&reply.rgba_base64)
        .map_err(|_| "Invalid preview pixel encoding")?;
    if pixels.len() != preview::RGBA_BYTES {
        return Err("The decoded preview has an invalid byte count".into());
    }
    let native_nvdec = match (input.compute, reply.native_nvdec) {
        (None, None) => false,
        (Some(required), Some(receipt))
            if required.device() == &receipt.device
                && receipt.closure.is_closed()
                && preview::nvdec::valid_sha256(&receipt.component_sha256)
                && preview::nvdec::valid_sha256(&receipt.device_snapshot_sha256)
                && receipt.rgba_sha256 == nw_domain::projects::hash(&pixels) =>
        {
            true
        }
        _ => return Err("The preview does not match the requested decode route".into()),
    };
    let image = egui::ColorImage::from_rgba_unmultiplied([reply.width, reply.height], &pixels);
    Ok((image, native_nvdec))
}
