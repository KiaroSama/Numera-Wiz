//! Folder review controls for cleanup, encoding, and extraction.
use super::{FolderFocus, reveal_focus};
use crate::{Action, WizApp};
use eframe::egui;
use nw_domain::{
    avc_export::{FolderAudio, FolderContainer, FolderEncodeInput, Preset, VideoCodec},
    batches::{ExtractFolderBatchInput, ExtractKind, FolderOutputLayout},
    ingest::{FolderEntryOutcome, FolderReview},
};
use serde_json::json;

impl WizApp {
    pub(super) fn folder_batch_controls(
        &mut self,
        ui: &mut egui::Ui,
        snapshot: &FolderReview,
        idle: bool,
    ) {
        ui.separator();
        ui.strong("Folder cleanup batch");
        if !snapshot.complete {
            ui.label("Scan again to complete the snapshot before folder batch review.");
            return;
        }
        if !snapshot
            .entries
            .iter()
            .any(|entry| entry.outcome == FolderEntryOutcome::Registered)
        {
            ui.label("This snapshot has no registered video to review.");
            return;
        }
        let has_companions = snapshot
            .entries
            .iter()
            .any(|entry| entry.outcome == FolderEntryOutcome::CompanionInventoried);
        ui.label("Existing authorized engine directory in a separate tree");
        ui.add_enabled_ui(idle, |ui| {
            reveal_focus(
                &ui.add(
                    egui::TextEdit::singleline(&mut self.folder.batch_output_root)
                        .id(egui::Id::unique("folder-batch-output-directory"))
                        .char_limit(4096)
                        .desired_width(f32::INFINITY)
                        .hint_text("Absolute output directory"),
                ),
            );
            ui.horizontal_wrapped(|ui| {
                ui.radio_value(
                    &mut self.folder.cleanup_output_layout,
                    FolderOutputLayout::Indexed,
                    "Indexed filenames",
                );
                ui.radio_value(
                    &mut self.folder.cleanup_output_layout,
                    FolderOutputLayout::PreserveTree,
                    "Preserve source tree",
                );
            });
            if has_companions
                && self.folder.cleanup_output_layout == FolderOutputLayout::PreserveTree
            {
                ui.checkbox(
                    &mut self.folder.cleanup_copy_companions,
                    "Copy inventoried companion files",
                );
            }
            self.batch_policy_controls(ui, true);
        });
        let intake_failed = snapshot.entries.iter().any(|entry| {
            matches!(
                entry.outcome,
                FolderEntryOutcome::ProbeFailed | FolderEntryOutcome::Rejected
            )
        });
        if intake_failed && self.batch.failure == nw_domain::batches::FailurePolicy::RejectAll {
            ui.label("Resolve failed intake or allow the registered files to proceed.");
        } else {
            ui.small(
                "The current cleanup stream selection, file times and execution limits apply.",
            );
            if self.folder.cleanup_output_layout == FolderOutputLayout::PreserveTree {
                ui.small("Create the matching output subdirectories before review.");
            }
            let review = ui.add_enabled(
                idle && !self.folder.batch_output_root.is_empty(),
                egui::Button::new("Review folder cleanup batch"),
            );
            self.folder_focus(ui, &review, FolderFocus::ReviewBatch, idle);
            if review.clicked() {
                let root = self.folder.batch_output_root.clone();
                let layout = self.folder.cleanup_output_layout;
                let companions = has_companions
                    && self.folder.cleanup_copy_companions
                    && layout == FolderOutputLayout::PreserveTree;
                self.review_folder_batch(snapshot, &root, layout, companions, ui.ctx());
            }
        }
        if !intake_failed {
            self.folder_encode_controls(ui, snapshot, idle);
        }
        self.folder_extract_controls(ui, snapshot, idle);
    }

    fn folder_encode_controls(&mut self, ui: &mut egui::Ui, snapshot: &FolderReview, idle: bool) {
        ui.collapsing("Encode folder video", |ui| {
            ui.add_enabled_ui(idle, |ui| {
                ui.horizontal_wrapped(|ui| {
                    ui.radio_value(&mut self.folder.encode_codec, VideoCodec::H264, "H.264");
                    ui.radio_value(&mut self.folder.encode_codec, VideoCodec::Hevc, "HEVC");
                    ui.radio_value(&mut self.folder.encode_codec, VideoCodec::Av1, "AV1");
                    ui.radio_value(&mut self.folder.encode_codec, VideoCodec::Vp9, "VP9");
                    ui.radio_value(&mut self.folder.encode_codec, VideoCodec::Mpeg4, "MPEG-4");
                    ui.radio_value(
                        &mut self.folder.encode_container,
                        FolderContainer::Mp4,
                        "MP4",
                    );
                    ui.radio_value(
                        &mut self.folder.encode_container,
                        FolderContainer::Matroska,
                        "Matroska",
                    );
                    ui.radio_value(
                        &mut self.folder.encode_container,
                        FolderContainer::Source,
                        "Match source MP4 or Matroska",
                    );
                    if self.folder.encode_codec == VideoCodec::Mpeg4 {
                        ui.label("Quantizer");
                        ui.add(
                            egui::DragValue::new(&mut self.folder.encode_quantizer).range(1..=31),
                        );
                    } else {
                        ui.label("Quality CRF");
                        ui.add(egui::DragValue::new(&mut self.folder.encode_crf).range(1..=51));
                    }
                    egui::ComboBox::from_id_salt("folder-encode-preset")
                        .selected_text(format!("{:?}", self.folder.encode_preset))
                        .show_ui(ui, |ui| {
                            for preset in [Preset::Fast, Preset::Balanced, Preset::Slow] {
                                ui.selectable_value(
                                    &mut self.folder.encode_preset,
                                    preset,
                                    format!("{preset:?}"),
                                );
                            }
                        });
                });
                ui.checkbox(
                    &mut self.folder.encode_audio,
                    "Encode the first audio track as AAC",
                );
                if ui
                    .add_enabled(
                        !self.folder.batch_output_root.is_empty(),
                        egui::Button::new("Review folder encode"),
                    )
                    .clicked()
                {
                    let quantized = self.folder.encode_codec == VideoCodec::Mpeg4;
                    let settings = FolderEncodeInput {
                        snapshot_id: snapshot.id.clone(),
                        snapshot_hash: snapshot.hash.clone(),
                        output_root: self.folder.batch_output_root.clone(),
                        container: self.folder.encode_container,
                        codec: self.folder.encode_codec,
                        crf: (!quantized).then_some(self.folder.encode_crf),
                        quantizer: quantized.then_some(self.folder.encode_quantizer),
                        preset: self.folder.encode_preset,
                        audio: if self.folder.encode_audio {
                            FolderAudio::Aac {
                                ordinal: 1,
                                bitrate_kbps: 128,
                            }
                        } else {
                            FolderAudio::Drop {}
                        },
                        failure_policy: nw_domain::batches::FailurePolicy::RejectAll,
                    };
                    self.review_folder_encoding(settings, ui.ctx());
                }
            });
        });
    }

    fn folder_extract_controls(&mut self, ui: &mut egui::Ui, snapshot: &FolderReview, idle: bool) {
        ui.collapsing("Extract a track from each file", |ui| {
            ui.add_enabled_ui(idle, |ui| {
                ui.horizontal_wrapped(|ui| {
                    let selector = &mut self.folder.extract;
                    ui.radio_value(&mut selector.kind, ExtractKind::Video, "Video");
                    ui.radio_value(&mut selector.kind, ExtractKind::Audio, "Audio");
                    ui.radio_value(&mut selector.kind, ExtractKind::Subtitle, "Subtitle");
                    ui.add(
                        egui::DragValue::new(&mut selector.ordinal)
                            .range(1..=256)
                            .prefix("Track "),
                    );
                });
                if ui
                    .add_enabled(
                        !self.folder.batch_output_root.is_empty(),
                        egui::Button::new("Review folder extraction"),
                    )
                    .clicked()
                {
                    let input = ExtractFolderBatchInput {
                        snapshot_id: snapshot.id.clone(),
                        snapshot_hash: snapshot.hash.clone(),
                        output_root: self.folder.batch_output_root.clone(),
                        selector: self.folder.extract,
                        failure_policy: self.batch.failure,
                    };
                    self.query(
                        "streams.extract.folder_batch_plan",
                        json!(input),
                        Action::FolderBatchPlan(self.batch.generation),
                        ui.ctx(),
                    );
                }
            });
        });
    }
}
