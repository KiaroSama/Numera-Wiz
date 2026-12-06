//! Show the reviewed cleanup plan and its invocation details.
use crate::WizApp;
use eframe::egui;
use nw_domain::{cover_add, cover_extract::ImageFormat, metadata::Target, mux::StreamKind};

fn cover_label(cover: &cover_add::Review) -> &str {
    if !cover.filename.is_empty() {
        return &cover.filename;
    }
    match cover.format {
        ImageFormat::Png => "PNG",
        ImageFormat::Jpeg => "JPEG",
    }
}

impl WizApp {
    pub(crate) fn plan_panel(&mut self, ui: &mut egui::Ui) {
        ui.heading("Plan review");
        let Some(plan) = self.plan.clone() else {
            ui.label("Prepare a plan after selecting streams and an output. Running a job requires this review.");
            return;
        };
        egui::ScrollArea::vertical()
            .id_salt("plan-review")
            .show(ui, |ui| {
                ui.strong(format!("{:?}", plan.resolution.action));
                ui.label("Source");
                ui.label(
                    plan.source_path
                        .as_deref()
                        .unwrap_or(&plan.source.display_name),
                );
                ui.label("Destination");
                ui.label(plan.output_path.as_deref().unwrap_or(&plan.output_name));
                if let Some(cover) = &plan.cover_add {
                    ui.label(format!(
                        "Cover {} · output stream {}",
                        cover_label(cover),
                        cover.output_index
                    ));
                    ui.monospace(&cover.image_sha256);
                }
                if let Some(cover) = &plan.cover_edit {
                    use nw_domain::cover_edit::Review;
                    match cover {
                        Review::Remove { stream_index } => {
                            ui.label(format!("Remove original cover stream {stream_index}"));
                        }
                        Review::Replace {
                            stream_index,
                            replacement,
                        } => {
                            ui.label(format!("Replace original cover stream {stream_index}"));
                            if let Some(image) = replacement {
                                ui.label(cover_label(image));
                                ui.monospace(&image.image_sha256);
                            }
                        }
                    }
                }
                if let Some(range) = plan.packet_cut {
                    ui.label(format!(
                        "Source packets from {}/{} to {}/{} seconds, end exclusive",
                        range.start.numerator(),
                        range.start.denominator(),
                        range.end.numerator(),
                        range.end.denominator()
                    ));
                }
                if let Some(encode) = &plan.avc_export {
                    use nw_domain::avc_export::VideoCodec;
                    let codec = match encode.codec {
                        VideoCodec::H264 => "H.264",
                        VideoCodec::Hevc => "HEVC",
                        VideoCodec::Av1 => "AV1",
                        VideoCodec::Vp9 => "VP9",
                        VideoCodec::Mpeg4 => "MPEG-4",
                    };
                    ui.label(format!(
                        "Picture {} to {codec} · {:?} preset",
                        encode.video_stream, encode.preset
                    ));
                    for reason in &plan.resolution.reasons {
                        ui.label(reason);
                    }
                    if let Some(crf) = encode.crf {
                        ui.label(format!("Quality CRF {crf}"));
                    }
                    if let Some(quantizer) = encode.quantizer {
                        ui.label(format!("Quality quantizer {quantizer}"));
                    }
                    if let Some(bitrate) = encode.bitrate {
                        let (peak, buffer) = bitrate.limits();
                        ui.label(format!(
                            "Average {} kbps · peak {peak} kbps · buffer {buffer} kbit",
                            bitrate.average_kbps
                        ));
                    }
                    if let nw_domain::avc_export::Audio::Aac {
                        stream_index,
                        bitrate_kbps,
                    } = encode.audio
                    {
                        ui.label(format!(
                            "Audio {stream_index} to AAC at {bitrate_kbps} kbps"
                        ));
                    }
                    if let Some(picture) = encode.picture {
                        if let Some(crop) = picture.crop {
                            ui.label(format!(
                                "Crop {} × {} from ({}, {})",
                                crop.width, crop.height, crop.x, crop.y
                            ));
                        }
                        if let Some(resize) = picture.resize {
                            ui.label(format!("Resize to {} × {}", resize.width, resize.height));
                        }
                    }
                }
                if let Some(retime) = &plan.video_retime
                    && let Ok(clock) = retime.output_clock()
                {
                    ui.label(format!(
                        "{} pictures at {}% tempo{}",
                        clock.len(),
                        retime.tempo_hundredths,
                        if retime.reverse {
                            " · reverse order"
                        } else {
                            ""
                        }
                    ));
                    ui.label(format!(
                        "Presentation clock at 0 through {} ms",
                        clock.last().copied().unwrap_or_default()
                    ));
                }
                for segment in &plan.media_join {
                    let label = self
                        .assets
                        .iter()
                        .find(|source| source.id == segment.asset_id)
                        .map_or(segment.asset_id.as_str(), |source| {
                            source.display_name.as_str()
                        });
                    ui.label(format!(
                        "{} · {} · offset {}/{} seconds",
                        segment.position + 1,
                        label,
                        segment.offset.numerator(),
                        segment.offset.denominator()
                    ));
                }
                if let Some(edit) = &plan.audio_edit {
                    ui.label(format!(
                        "Original PCM audio {} at {} Hz, {}",
                        edit.stream_index, edit.sample_rate, edit.channel_layout
                    ));
                    for piece in &edit.pieces {
                        ui.label(format!(
                            "Samples {}–{} · {}% tempo{}",
                            piece.start_sample,
                            piece.end_sample,
                            piece.tempo_hundredths,
                            if piece.reverse { " · reverse" } else { "" }
                        ));
                    }
                    if let Ok((nominal, tolerance)) = edit.output_samples() {
                        ui.label(format!(
                            "Output {nominal} sample frames, permitted deviation {tolerance}"
                        ));
                    }
                }
                if let Some(burn) = &plan.subtitle_burn {
                    ui.label(format!(
                        "Burn into picture {} with DejaVu Sans",
                        burn.video_stream
                    ));
                    ui.label(match burn.quality {
                        nw_domain::subtitle_burn::Quality::LosslessFfv1 => "Lossless FFV1 on CPU",
                        nw_domain::subtitle_burn::Quality::H264CpuCrf18 => {
                            "CPU subtitles and H.264 CRF 18 encode"
                        }
                        nw_domain::subtitle_burn::Quality::H264NvencCqp18 => {
                            "CPU subtitles and required NVIDIA H.264 CQP 18 encode"
                        }
                    });
                    if let Some(index) = burn.embedded_subtitle_stream {
                        ui.label(format!("Original subtitle stream {index}"));
                    }
                    if let Some(external) = &burn.external_subtitle_asset {
                        ui.label(format!("Registered subtitle {external}"));
                    }
                    if let nw_domain::subtitle_burn::Color::ToneMapBt709 { peak_nits } = burn.color
                    {
                        ui.label(format!(
                            "Tone map to BT.709 using a source peak of {peak_nits} nits"
                        ));
                    }
                }
                for track in &plan.audio_normalization {
                    ui.label(format!(
                        "Audio {} · measured {:.2} LUFS · target {:.2} LUFS",
                        track.request.stream_index,
                        f64::from(track.measurement.integrated_centi_lufs) / 100.0,
                        f64::from(track.request.settings.integrated_centi_lufs) / 100.0
                    ));
                }
                ui.separator();
                for outcome in &plan.resolution.outcomes {
                    ui.label(match outcome.output_index {
                        Some(index) => {
                            format!("Source {} → output {}", outcome.source_index, index)
                        }
                        None => format!("Source {} removed", outcome.source_index),
                    });
                    ui.small(&outcome.reason);
                }
                for input in &plan.added_tracks {
                    for (offset, stream) in input.streams.iter().enumerate() {
                        ui.label(format!(
                            "Input {} {:?} stream {} → output {}",
                            input.input_slot,
                            stream.kind,
                            stream.index,
                            input.first_output_index + offset
                        ));
                        if let Some(title) = stream.tags.get("title") {
                            ui.small(title);
                        }
                        if let Some(language) = stream.tags.get("language") {
                            ui.small(language);
                        }
                    }
                }
                if !self.intent.disposition_patches.is_empty() {
                    ui.collapsing("Resolved dispositions", |ui| {
                        for stream in &plan.resolution.streams {
                            if matches!(stream.kind, StreamKind::Audio | StreamKind::Subtitle) {
                                let flags = stream.dispositions.iter().cloned().collect::<Vec<_>>();
                                let flags = if flags.is_empty() {
                                    "None".into()
                                } else {
                                    flags.join(", ")
                                };
                                ui.label(format!(
                                    "Source {} {:?} · {flags}",
                                    stream.index, stream.kind
                                ));
                            }
                        }
                    });
                }
                if let Some(patch) = &plan.resolution.metadata_patch {
                    ui.group(|ui| {
                        match patch.target {
                            Target::Global {} => ui.strong("Container tags"),
                            Target::Stream { index } => {
                                ui.strong(format!("Original stream {index} tags"))
                            }
                        };
                        for (name, value) in &patch.set {
                            ui.label(format!("Set {name} = {value}"));
                        }
                        for name in &patch.remove {
                            ui.label(format!("Remove {name}"));
                        }
                    });
                }
                if let Some(import) = &plan.resolution.chapter_import {
                    ui.collapsing(
                        format!("Imported chapters ({})", import.chapters.len()),
                        |ui| {
                            for chapter in &import.chapters {
                                ui.label(format!(
                                    "{}–{} ticks ({} / {} seconds per tick)",
                                    chapter.start_ticks,
                                    chapter.end_ticks,
                                    chapter.time_base.numerator(),
                                    chapter.time_base.denominator()
                                ));
                                for (name, value) in &chapter.tags {
                                    ui.label(format!("{name} = {value}"));
                                }
                            }
                            for (name, value) in &import.global_tags {
                                ui.label(format!("Container tag {name} = {value}"));
                            }
                        },
                    );
                }
                if plan.output_collision_policy
                    == Some(nw_domain::plans::CollisionPolicy::ReplaceReviewed)
                {
                    ui.label("This plan replaces the reviewed existing output.");
                }
                for warning in &plan.resolution.warnings {
                    ui.colored_label(egui::Color32::from_rgb(237, 177, 99), warning);
                }
                ui.separator();
                if let Some(review) = plan.video_signaling {
                    let (index, target) = review.patch.target();
                    ui.label(format!(
                        "Stream {index} range signal: {} → {}",
                        review.source_range.label(),
                        target.label(),
                    ));
                }
                if let Some(review) = plan.video_sample_aspect_ratio {
                    let (index, target) = review.patch.target();
                    let source = review.source_sample_aspect_ratio;
                    ui.label(format!(
                        "Stream {index} sample aspect ratio signal: {}/{} → {}/{}",
                        source.numerator(),
                        source.denominator(),
                        target.numerator(),
                        target.denominator(),
                    ));
                }
                ui.label(&plan.verification_scope);
                egui::CollapsingHeader::new("Invocation and identity").show(ui, |ui| {
                    if let Some(deadline) = plan.source_probe_timeout {
                        ui.small(format!("Captured source probe: {deadline:?}"));
                    }
                    if let Some(limits) = &plan.execution_limits {
                        ui.small(format!(
                            "Probe: {:?}; operation: {:?}",
                            limits.probe, limits.operation
                        ));
                    }
                    if let Some(policy) = &plan.file_times {
                        let label = match policy.request() {
                            nw_domain::file_times::FileTimeRequest::New => "New output timestamps",
                            nw_domain::file_times::FileTimeRequest::PreserveBestEffort => {
                                "Preserve source timestamps where supported"
                            }
                            nw_domain::file_times::FileTimeRequest::RequireReviewed => {
                                "Require the reviewed source timestamps"
                            }
                        };
                        ui.small(label);
                    }
                    ui.small(format!("Plan {}", plan.id));
                    if ui.small_button("Copy plan ID").clicked() {
                        ui.ctx().copy_text(plan.id.clone());
                    }
                    ui.monospace(&plan.hash);
                    if ui.small_button("Copy plan SHA-256").clicked() {
                        ui.ctx().copy_text(plan.hash.clone());
                    }
                    if !plan.source_sha256.is_empty() {
                        ui.small(format!("Source SHA-256: {}", plan.source_sha256));
                    }
                    ui.small(format!(
                        "{} SHA-256: {}",
                        plan.ffmpeg.file_name, plan.ffmpeg.sha256
                    ));
                    ui.small(format!(
                        "{} SHA-256: {}",
                        plan.ffprobe.file_name, plan.ffprobe.sha256
                    ));
                    for argument in plan.argv_template.iter().flatten() {
                        ui.monospace(argument);
                    }
                });
                if ui
                    .add_enabled(
                        !self.waiting && self.pending.is_none(),
                        egui::Button::new("Run reviewed plan"),
                    )
                    .clicked()
                {
                    self.run_reviewed(ui.ctx());
                }
                ui.small("Ctrl/Cmd+Enter runs the reviewed plan.");
            });
    }
}
