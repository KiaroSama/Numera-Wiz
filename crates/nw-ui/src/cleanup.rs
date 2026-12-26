//! Human controls lower into the same typed cleanup intent as machine adapters.
use crate::{Action, WizApp};
mod chapters;
mod dispositions;
mod plan_review;
mod registered_inventory;
mod selection_report;
mod video_signaling;
pub(super) use chapters::ChapterExchange;
use eframe::egui;
use nw_domain::{
    metadata::{Patch as MetadataPatch, Target},
    mux::{CleanIntent, NoMatch, Selector, StreamKind, StreamTagPatch, TagPatch},
    records::Asset,
};
pub(super) use registered_inventory::InventoryReport;
use serde_json::json;
pub(super) use video_signaling::VideoSignalForm;

pub fn file_name(path: &str) -> &str {
    path.rsplit(['/', '\\']).next().unwrap_or(path)
}

#[derive(Default)]
pub struct PatchForm {
    kind: usize,
    indices: String,
    languages: String,
    language_mode: usize,
    language: String,
    title_mode: usize,
    title: String,
}

#[derive(Default)]
struct MetadataEdit {
    key: String,
    value: String,
    remove: bool,
}

#[derive(Default)]
pub(super) struct MetadataForm {
    stream: Option<u32>,
    edits: Vec<MetadataEdit>,
}

impl MetadataForm {
    pub(super) fn has_pending_edits(&self) -> bool {
        !self.edits.is_empty()
    }

    fn patch(&self) -> Result<MetadataPatch, String> {
        let mut patch = MetadataPatch {
            target: self
                .stream
                .map_or(Target::Global {}, |index| Target::Stream { index }),
            set: Default::default(),
            remove: Vec::new(),
        };
        for edit in &self.edits {
            if edit.remove {
                patch.remove.push(edit.key.clone());
            } else if patch
                .set
                .insert(edit.key.clone(), edit.value.clone())
                .is_some()
            {
                return Err(format!("Tag {} is listed more than once", edit.key));
            }
        }
        patch.validate().map_err(|error| error.message)?;
        Ok(patch)
    }

    fn controls(&mut self, ui: &mut egui::Ui, asset: &Asset) -> bool {
        let mut changed = false;
        let label = self
            .stream
            .map_or_else(|| "Container".into(), |index| format!("Stream {index}"));
        egui::ComboBox::from_id_salt("metadata-target")
            .selected_text(label)
            .show_ui(ui, |ui| {
                changed |= ui
                    .selectable_value(&mut self.stream, None, "Container")
                    .changed();
                for stream in &asset.probe.streams {
                    if matches!(
                        stream.kind,
                        StreamKind::Video | StreamKind::Audio | StreamKind::Subtitle
                    ) && !stream.attached_picture()
                    {
                        changed |= ui
                            .selectable_value(
                                &mut self.stream,
                                Some(stream.index),
                                format!("Stream {} {:?}", stream.index, stream.kind),
                            )
                            .changed();
                    }
                }
            });
        let original = self
            .stream
            .and_then(|index| {
                asset
                    .probe
                    .streams
                    .iter()
                    .find(|stream| stream.index == index)
            })
            .map_or(&asset.probe.global_tags, |stream| &stream.tags);
        ui.collapsing("Current tags", |ui| {
            for (name, value) in original {
                ui.label(format!("{name} = {value}"));
            }
        });
        let mut deleted = None;
        for (index, edit) in self.edits.iter_mut().enumerate() {
            ui.push_id(index, |ui| {
                ui.horizontal_wrapped(|ui| {
                    changed |= ui
                        .add(
                            egui::TextEdit::singleline(&mut edit.key)
                                .hint_text("Tag name")
                                .char_limit(64),
                        )
                        .changed();
                    changed |= ui.checkbox(&mut edit.remove, "Remove tag").changed();
                    changed |= ui
                        .add_enabled(
                            !edit.remove,
                            egui::TextEdit::singleline(&mut edit.value)
                                .hint_text("Value")
                                .char_limit(1024),
                        )
                        .changed();
                    if ui.small_button("Delete edit").clicked() {
                        deleted = Some(index);
                    }
                });
            });
        }
        if let Some(index) = deleted {
            self.edits.remove(index);
            changed = true;
        }
        if ui
            .add_enabled(self.edits.len() < 32, egui::Button::new("Add tag edit"))
            .clicked()
        {
            self.edits.push(MetadataEdit::default());
            changed = true;
        }
        changed
    }
}
fn indices(text: &str) -> Result<Vec<u32>, String> {
    if text.trim().is_empty() {
        return Ok(Vec::new());
    }
    text.split(',')
        .map(str::trim)
        .map(|value| {
            if value.is_empty() || !value.bytes().all(|byte| byte.is_ascii_digit()) {
                return Err(format!("Invalid original stream index: {value}"));
            }
            value
                .parse::<u32>()
                .map_err(|_| format!("Invalid original stream index: {value}"))
        })
        .collect()
}
fn values(text: &str) -> Vec<String> {
    text.split(',')
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(str::to_owned)
        .collect()
}

fn selector(mode: usize, text: &str) -> Result<Selector, String> {
    Ok(match mode {
        0 => Selector::All,
        1 => Selector::None,
        2 => Selector::Languages {
            values: values(text),
        },
        3 => Selector::SourceIndices {
            values: indices(text)?,
        },
        5 => Selector::ExcludeTypeOrdinals {
            values: indices(text)?,
        },
        6 => Selector::ExactLanguages {
            values: values(text),
        },
        _ => Selector::TitleContainsAny {
            values: text
                .lines()
                .map(str::trim)
                .filter(|value| !value.is_empty())
                .map(str::to_owned)
                .collect(),
        },
    })
}
fn selection(
    ui: &mut egui::Ui,
    id: &str,
    mode: &mut usize,
    text: &mut String,
    no_match: &mut NoMatch,
) -> bool {
    let mut changed = false;
    let choices = [
        "All tracks",
        "No tracks",
        "Language codes",
        "Original stream indices",
        "Title contains",
        "Remove by track position",
        "Exact MuxCls language codes",
    ];
    ui.horizontal(|ui| {
        egui::ComboBox::from_id_salt(id)
            .selected_text(choices[*mode])
            .show_ui(ui, |ui| {
                for (index, label) in choices.iter().enumerate() {
                    changed |= ui.selectable_value(mode, index, *label).changed();
                }
            });
        if *mode > 1 {
            changed |= ui
                .add(
                    egui::TextEdit::singleline(text)
                        .char_limit(4096)
                        .hint_text(match *mode {
                            2 | 6 => "Codes: eng, fas, und",
                            3 => "Indices: 0, 2, 5",
                            5 => "Zero-based positions, such as 0, 2",
                            _ => "Original title contains",
                        }),
                )
                .changed();
        }
    });
    ui.horizontal(|ui| {
        ui.small(if *mode == 5 {
            "When a requested track position is missing"
        } else {
            "When the requested selection matches nothing:"
        });
        egui::ComboBox::from_id_salt((id, "no-match"))
            .selected_text(match no_match {
                NoMatch::SkipFile => "Skip file",
                NoMatch::AllowEmpty => "Allow empty",
                NoMatch::Reject => "Reject",
            })
            .show_ui(ui, |ui| {
                changed |= ui
                    .selectable_value(no_match, NoMatch::SkipFile, "Skip file")
                    .changed();
                changed |= ui
                    .selectable_value(no_match, NoMatch::AllowEmpty, "Allow empty")
                    .changed();
                changed |= ui
                    .selectable_value(no_match, NoMatch::Reject, "Reject")
                    .changed();
            });
    });
    changed
}
fn tag(
    ui: &mut egui::Ui,
    id: impl std::hash::Hash + std::fmt::Debug,
    label: &str,
    mode: &mut usize,
    text: &mut String,
) -> bool {
    let mut changed = false;
    ui.horizontal(|ui| {
        ui.label(label);
        egui::ComboBox::from_id_salt(id)
            .selected_text(["Keep", "Set", "Clear"][*mode])
            .show_ui(ui, |ui| {
                for (index, label) in ["Keep", "Set", "Clear"].iter().enumerate() {
                    changed |= ui.selectable_value(mode, index, *label).changed();
                }
            });
        if *mode == 1 {
            changed |= ui
                .add(
                    egui::TextEdit::singleline(text)
                        .char_limit(4096)
                        .desired_width(200.0),
                )
                .changed();
        }
    });
    changed
}
fn patch(mode: usize, text: &str) -> TagPatch {
    match mode {
        1 => TagPatch::Set { value: text.into() },
        2 => TagPatch::Clear,
        _ => TagPatch::Keep,
    }
}
impl WizApp {
    pub(super) fn cleanup_collision_control(&mut self, ui: &mut egui::Ui) -> bool {
        use nw_domain::plans::CollisionPolicy;
        let mut replace = self.cleanup_collision == CollisionPolicy::ReplaceReviewed;
        let changed = ui
            .checkbox(&mut replace, "Replace only the reviewed existing output")
            .changed();
        if changed {
            self.cleanup_collision = if replace {
                CollisionPolicy::ReplaceReviewed
            } else {
                CollisionPolicy::NoReplace
            };
        }
        changed
    }

    pub(super) fn review_cleanup(&mut self, ctx: &egui::Context) {
        if !self.cleanup_actions_allowed(ctx)
            || !self.workspace_switch_allowed()
            || self.output.trim().is_empty()
        {
            return;
        }
        let Some(asset) = self.selected_asset() else {
            return;
        };
        match self.normalized_intent() {
            Ok(intent) => {
                let mut input = json!({
                    "asset_id":asset.id,"output":self.output,"intent":intent,
                    "file_times":self.file_times,"execution_limits":self.execution_limits,
                });
                if !self.cleanup_collision.is_no_replace() {
                    input["overwrite"] = json!(self.cleanup_collision);
                }
                self.query("streams.clean", input, Action::Plan(self.generation), ctx);
            }

            Err(error) => self.error = Some(error),
        }
    }

    pub(super) fn normalized_intent(&self) -> Result<CleanIntent, String> {
        let mut intent = self.intent.clone();
        intent.audio_selection.selector = selector(self.audio_mode, &self.audio_values)?;
        intent.subtitle_selection.selector = selector(self.subtitle_mode, &self.subtitle_values)?;
        intent.audio_order = indices(&self.audio_order)?;
        intent.subtitle_order = indices(&self.subtitle_order)?;
        intent.stream_tag_patches = self
            .patches
            .iter()
            .map(|form| {
                Ok(StreamTagPatch {
                    kind: match form.kind {
                        0 => StreamKind::Audio,
                        1 => StreamKind::Subtitle,
                        2 => StreamKind::Video,
                        3 => StreamKind::Attachment,
                        4 => StreamKind::Data,
                        _ => StreamKind::Unknown,
                    },
                    source_indices: indices(&form.indices)?,
                    original_languages: values(&form.languages),
                    language: patch(form.language_mode, &form.language),
                    title: patch(form.title_mode, &form.title),
                })
            })
            .collect::<Result<Vec<_>, String>>()?;
        Ok(intent)
    }
    pub(super) fn cleanup(&mut self, ui: &mut egui::Ui, asset: &Asset) {
        let t = self.current_tokens();
        let display_title = if asset.display_name.is_empty() {
            file_name(&asset.identity.path)
        } else {
            &asset.display_name
        };
        ui.horizontal(|ui| {
            ui.add(
                egui::Label::new(
                    egui::RichText::new(display_title)
                        .size(14.5)
                        .family(egui::FontFamily::Name("Bold".into()))
                        .color(t.text),
                )
                .truncate(),
            )
            .on_hover_text(display_title);
            crate::theme::numeric_chip(
                ui,
                t,
                &format!("{} str", asset.probe.streams.len()),
                68.0,
                &format!("{} stream(s) in container", asset.probe.streams.len()),
            );
        });
        ui.add_space(4.0);
        egui::ScrollArea::vertical().id_salt("cleanup-form").auto_shrink([false, false]).show(ui,|ui| {
            crate::theme::card_frame(t).show(ui, |ui| {
                egui::CollapsingHeader::new("Original stream inventory").default_open(true).show(ui,|ui| {
                    let first = self.stream_page.saturating_mul(64);
                    egui::ScrollArea::horizontal().id_salt("original-streams-scroll").show(ui, |ui| {
                        egui::Grid::new("original-streams")
                            .striped(true)
                            .min_col_width(48.0)
                            .spacing([12.0, 5.0])
                            .show(ui,|ui| {
                                for label in ["Index","Kind","Codec","Language","Title"] {
                                    ui.label(egui::RichText::new(label).strong().color(t.text_dim));
                                }
                                ui.end_row();
                                for stream in asset.probe.streams.iter().skip(first).take(64) {
                                    let idx = stream.index.to_string();
                                    crate::theme::numeric_chip(ui, t, &idx, 52.0, &format!("Stream index {idx}"));
                                    ui.label(egui::RichText::new(format!("{:?}",stream.kind)).color(t.text));
                                    ui.add(egui::Label::new(egui::RichText::new(&stream.codec).monospace().color(t.info)).truncate()).on_hover_text(&stream.codec);
                                    let lang = stream.tags.get("language").map_or("und",String::as_str);
                                    ui.add(egui::Label::new(egui::RichText::new(lang).monospace().color(t.text_dim)).truncate()).on_hover_text(lang);
                                    let title = stream.tags.get("title").map_or("",String::as_str);
                                    ui.add(egui::Label::new(egui::RichText::new(title).color(t.text_dim)).truncate()).on_hover_text(title);
                                    ui.end_row();
                                }
                            });
                    });
                    if asset.probe.streams.len() > 64 {
                        ui.add_space(4.0);
                        ui.horizontal(|ui| {
                            if ui.add_enabled(self.stream_page>0,egui::Button::new("Previous streams")).clicked(){self.stream_page-=1;}
                            crate::theme::numeric_chip(
                                ui,
                                t,
                                &format!("Page {}", self.stream_page+1),
                                78.0,
                                &format!("Showing {}–{} of {}", first + 1, (first + 64).min(asset.probe.streams.len()), asset.probe.streams.len()),
                            );
                            if ui.add_enabled(first+64<asset.probe.streams.len(),egui::Button::new("Next streams")).clicked(){self.stream_page+=1;}
                        });
                    }
                });
            });
            ui.add_space(6.0);
            self.chapter_controls(ui, asset);
            if asset.probe.format == "wav" {
                ui.collapsing("WAVE cues", |ui| {
                    if ui.add_enabled(!self.waiting, egui::Button::new("Read cue metadata")).clicked() {
                        self.query("chapters.wave_cues", json!({"id":asset.id}), Action::WaveCues, ui.ctx());
                    }
                    if let Some(inventory) = &self.wave_cues {
                        if inventory.cues.is_empty() {
                            ui.label("No cue points.");
                        } else {
                            ui.label(format!("{} Hz", inventory.sample_rate_hz));
                            for cue in &inventory.cues {
                                ui.horizontal(|ui| {
                                    ui.strong(cue.label.as_deref().unwrap_or("Cue"));
                                    ui.label(format!("Sample {}", cue.sample_offset));
                                    if let Some(length) = cue.sample_count {
                                        ui.label(format!("{length} samples"));
                                    }
                                });
                            }
                        }
                    }
                });
            }
            ui.separator();
            let mut changed = false;
            ui.strong("Audio selection"); changed |= selection(ui,"audio-selection",&mut self.audio_mode,&mut self.audio_values,&mut self.intent.audio_selection.no_match);
            ui.horizontal(|ui| {ui.label("Audio order");changed |= ui.add(egui::TextEdit::singleline(&mut self.audio_order).char_limit(4096).hint_text("Original indices; blank keeps original order")).changed();});
            ui.add_space(8.0);
            ui.strong("Subtitle selection"); changed |= selection(ui,"subtitle-selection",&mut self.subtitle_mode,&mut self.subtitle_values,&mut self.intent.subtitle_selection.no_match);
            ui.horizontal(|ui| {ui.label("Subtitle order");changed |= ui.add(egui::TextEdit::singleline(&mut self.subtitle_order).char_limit(4096).hint_text("Original indices; blank keeps original order")).changed();});
            egui::CollapsingHeader::new("Preservation").default_open(true).show(ui,|ui| {
                ui.horizontal_wrapped(|ui| {
                    changed |= ui.checkbox(&mut self.intent.preservation.additional_video,"Additional video").changed();
                    changed |= ui.checkbox(&mut self.intent.preservation.attached_pictures,"Cover pictures").changed();
                    changed |= ui.checkbox(&mut self.intent.preservation.attachments,"Attachments").changed();
                    changed |= ui.checkbox(&mut self.intent.preservation.data,"Data streams").changed();
                    changed |= ui.checkbox(&mut self.intent.preservation.unknown,"Unknown streams").changed();
                    changed |= ui.checkbox(&mut self.intent.preservation.global_tags,"Global tags").changed();
                    changed |= ui.checkbox(&mut self.intent.preservation.stream_tags,"Stream tags").changed();
                    changed |= ui.checkbox(&mut self.intent.preservation.dispositions,"Dispositions").changed();
                    changed |= ui.checkbox(&mut self.intent.preservation.chapters,"Chapters").changed();
                    ui.label("File timestamps");
                    let label = match self.file_times {
                        nw_domain::file_times::FileTimeRequest::New => "New timestamps",
                        nw_domain::file_times::FileTimeRequest::PreserveBestEffort => "Preserve timestamps",
                        nw_domain::file_times::FileTimeRequest::RequireReviewed => "Require reviewed timestamps",
                    };
                    egui::ComboBox::from_id_salt("cleanup-file-times").selected_text(label).show_ui(ui, |ui| {
                        changed |= ui.selectable_value(&mut self.file_times, nw_domain::file_times::FileTimeRequest::PreserveBestEffort, "Preserve timestamps").changed();
                        changed |= ui.selectable_value(&mut self.file_times, nw_domain::file_times::FileTimeRequest::RequireReviewed, "Require reviewed timestamps").changed();
                        changed |= ui.selectable_value(&mut self.file_times, nw_domain::file_times::FileTimeRequest::New, "New timestamps").changed();
                    }).response.on_hover_text("Preserve source access and modification times where supported. Required mode restores the reviewed values before publication; later file reads can change access time.");
                });
            });
            egui::CollapsingHeader::new("Language and title edits").show(ui,|ui| {
                ui.small("Rules match the original inventory. Later explicit field edits take precedence.");
                let mut remove = None;
                for (index,form) in self.patches.iter_mut().enumerate() {
                    ui.group(|ui| {
                        ui.horizontal(|ui| {
                            ui.strong(format!("Rule {}",index+1));
                            let kinds = ["Audio","Subtitle","Video","Attachment","Data","Unknown"];
                            egui::ComboBox::from_id_salt(("patch-kind",index)).selected_text(kinds[form.kind]).show_ui(ui,|ui| { for (kind, label) in kinds.iter().enumerate() { changed |= ui.selectable_value(&mut form.kind,kind,*label).changed(); } });
                            if ui.small_button("Remove").clicked(){remove=Some(index);}
                        });
                        ui.horizontal(|ui| {ui.label("Original indices");changed |= ui.add(egui::TextEdit::singleline(&mut form.indices).hint_text("Blank means all matching tracks").char_limit(4096)).changed();});
                        ui.horizontal(|ui| {ui.label("Original languages");changed |= ui.add(egui::TextEdit::singleline(&mut form.languages).hint_text("Optional: eng, fas, und").char_limit(4096)).changed();});
                        changed |= tag(ui,("patch-language",index),"Language",&mut form.language_mode,&mut form.language);
                        changed |= tag(ui,("patch-title",index),"Title",&mut form.title_mode,&mut form.title);
                    });
                }
                if let Some(index) = remove {self.patches.remove(index);changed=true;}
                if ui.add_enabled(self.patches.len()<256,egui::Button::new("Add tag rule")).clicked(){self.patches.push(PatchForm::default());changed=true;}
            });
            ui.separator();
            crate::theme::card_frame(t).show(ui, |ui| {
                ui.horizontal(|ui| {
                    let out_lbl = ui.label(egui::RichText::new("Output").color(t.text_dim));
                    let out_edit = ui.add(
                        egui::TextEdit::singleline(&mut self.output)
                            .hint_text("Output file path")
                            .desired_width(f32::INFINITY)
                            .char_limit(16384),
                    )
                    .labelled_by(out_lbl.id);
                    changed |= out_edit.changed();
                });
                changed |= self.cleanup_collision_control(ui);
                ui.small("Changed layouts require an admitted preservation profile for the output container.");
                if changed {self.changed();}
                ui.add_space(4.0);
                ui.horizontal_wrapped(|ui| {
                    let plan_ready = !self.waiting && self.pending.is_none() && !self.output.trim().is_empty();
                    if crate::theme::primary_button(ui, t, plan_ready, "Review cleanup plan").clicked() {
                        self.review_cleanup(ui.ctx());
                    }
                    if ui.add_enabled(!self.waiting && self.pending.is_none(), egui::Button::new("Selection report")).clicked() {
                        match self.normalized_intent() {
                            Ok(intent) => self.query("streams.clean.report", json!({"asset_ids":[asset.id],"intent":intent}), Action::SelectionReport(self.generation), ui.ctx()),
                            Err(error) => self.error = Some(error),
                        }
                    }
                });
            });
            ui.add_space(6.0);
            let budget_changed = ui.collapsing("Execution limits", |ui| {
                let mut changed = deadline_control(ui, "Probe and output inspection", &mut self.execution_limits.probe);
                changed |= deadline_control(ui, "Copy, remux and each packet scan", &mut self.execution_limits.operation);
                ui.small("Seconds per stage. Disabled requires protected local-owner authority. Copy waits for any admitted filesystem call to return.");
                changed
            }).body_returned.unwrap_or(false);
            let disposition_ready = self.request_idle() && !self.output.trim().is_empty();
            let (disposition_changed, review_disposition) =
                dispositions::controls(ui, asset, &mut self.intent.disposition_patches, disposition_ready);
            if budget_changed || disposition_changed { self.changed(); }
            if review_disposition { self.review_disposition(ui.ctx()); }
            ui.collapsing("Metadata changes", |ui| {
                if self.metadata.controls(ui, asset) { self.changed(); }
                if ui.add_enabled(!self.waiting && self.pending.is_none() && !self.output.trim().is_empty() && !self.metadata.edits.is_empty(), egui::Button::new("Review tag changes")).clicked() {
                    match self.metadata.patch() {
                        Ok(patch) => self.query("metadata.patch", json!({"asset_id": asset.id, "output": self.output, "patch": patch}), Action::Plan(self.generation), ui.ctx()),
                        Err(error) => self.error = Some(error),
                    }
                }
            });
            self.video_signaling_panel(ui, asset);
            self.preview_source_panel(ui, asset);
            ui.collapsing("Import chapters", |ui| {
                let document_changed = ui.add(egui::TextEdit::multiline(&mut self.chapter_document)
                    .hint_text("Paste FFmetadata").desired_rows(4)
                    .char_limit(nw_domain::chapters::MAX_TEXT_BYTES)).changed();
                let policy_changed = ui.checkbox(&mut self.chapter_global_tags, "Apply document's container tags").changed();
                if document_changed || policy_changed { self.changed(); }
                if ui.add_enabled(!self.waiting && self.pending.is_none() && !self.output.trim().is_empty() && !self.chapter_document.trim().is_empty(), egui::Button::new("Review chapter import")).clicked() {
                    self.query("chapters.import", json!({"asset_id":asset.id,"output":self.output,"ffmetadata":self.chapter_document,"include_global_metadata":self.chapter_global_tags}), Action::Plan(self.generation), ui.ctx());
                }
            });
            self.inventory_report_panel(ui, asset);
            self.cover_extract_panel(ui, asset);
            self.source_contact_sheet_panel(ui, asset);
            self.cover_add_panel(ui, asset);
            self.declared_video_panel(ui, asset);
        });
    }
}

fn deadline_control(
    ui: &mut egui::Ui,
    label: &str,
    policy: &mut nw_domain::execution::DeadlinePolicy,
) -> bool {
    use nw_domain::execution::DeadlinePolicy;
    let before = *policy;
    ui.horizontal(|ui| {
        let lbl = ui.label(label);
        let mut disabled = policy.disabled();
        if ui
            .checkbox(&mut disabled, "Disabled")
            .labelled_by(lbl.id)
            .changed()
        {
            *policy = if disabled {
                DeadlinePolicy::Disabled
            } else {
                DeadlinePolicy::Finite { seconds: 120 }
            };
        }
        if let DeadlinePolicy::Finite { seconds } = policy {
            ui.add_sized(
                [92.0, 22.0],
                egui::DragValue::new(seconds).range(1..=604800).suffix(" s"),
            )
            .labelled_by(lbl.id);
        }
    });
    *policy != before
}

#[cfg(test)]
mod validation_tests {
    use super::*;
    #[test]
    fn malformed_index_csv_never_executes_a_valid_subset() {
        assert_eq!(indices("0, 2").unwrap(), vec![0, 2]);
        assert!(indices("  ").unwrap().is_empty());
        for value in ["0,,2", "0,2,", ",0", "-1", "+1", "1.5", "1e3", "4294967296"] {
            assert!(indices(value).is_err(), "{value}");
        }
    }
}
