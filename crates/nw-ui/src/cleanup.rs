//! Human controls lower into the same typed cleanup intent as machine adapters.
use crate::{Action, WizApp};
mod chapters;
mod plan_review;
mod registered_inventory;
mod selection_report;
mod video_signaling;
pub(super) use chapters::ChapterExchange;
use eframe::egui;
use nw_domain::{
    dispositions::{PATCH_FLAGS, Patch as DispositionPatch},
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

fn disposition_flags(ui: &mut egui::Ui, label: &str, selected: &mut Vec<String>) -> bool {
    let mut changed = false;
    ui.menu_button(label, |ui| {
        for &name in PATCH_FLAGS {
            let mut checked = selected.iter().any(|value| value == name);
            if ui.checkbox(&mut checked, name).changed() {
                if checked {
                    selected.push(name.into());
                } else {
                    selected.retain(|value| value != name);
                }
                changed = true;
            }
        }
    });
    if !selected.is_empty() {
        ui.label(selected.join(", "));
    }
    changed
}

fn dispositions(ui: &mut egui::Ui, asset: &Asset, patches: &mut Vec<DispositionPatch>) -> bool {
    let targets = asset
        .probe
        .streams
        .iter()
        .filter(|stream| matches!(stream.kind, StreamKind::Audio | StreamKind::Subtitle))
        .collect::<Vec<_>>();
    let Some(first) = targets.first() else {
        return false;
    };
    let mut changed = false;
    ui.collapsing("Disposition changes", |ui| {
        let mut deleted = None;
        for (index, patch) in patches.iter_mut().enumerate() {
            ui.push_id(index, |ui| {
                ui.horizontal_wrapped(|ui| {
                    egui::ComboBox::from_id_salt("disposition-stream")
                        .selected_text(format!("Stream {}", patch.stream))
                        .show_ui(ui, |ui| {
                            for stream in &targets {
                                let label = format!("{} {:?}", stream.index, stream.kind);
                                changed |= ui
                                    .selectable_value(&mut patch.stream, stream.index, label)
                                    .changed();
                            }
                        });
                    changed |= ui
                        .checkbox(&mut patch.exclusive_default, "Only default of this type")
                        .changed();
                    changed |= ui
                        .checkbox(&mut patch.clear_all, "Clear all target flags")
                        .changed();
                    if ui.small_button("Remove change").clicked() {
                        deleted = Some(index);
                    }
                });
                ui.horizontal_wrapped(|ui| {
                    changed |= disposition_flags(ui, "Add flags", &mut patch.add);
                    changed |= disposition_flags(ui, "Remove flags", &mut patch.remove);
                });
            });
        }
        if let Some(index) = deleted {
            patches.remove(index);
            changed = true;
        }
        if ui
            .add_enabled(
                patches.len() < 256,
                egui::Button::new("Add disposition change"),
            )
            .clicked()
        {
            patches.push(DispositionPatch {
                stream: first.index,
                add: Vec::new(),
                remove: Vec::new(),
                clear_all: false,
                exclusive_default: false,
            });
            changed = true;
        }
    });
    changed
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
            Ok(intent) => self.query(
                "streams.clean",
                json!({"asset_id":asset.id,"output":self.output,"intent":intent,"file_times":self.file_times,"execution_limits":self.execution_limits}),
                Action::Plan(self.generation),
                ctx,
            ),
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
        ui.strong(if asset.display_name.is_empty() {
            file_name(&asset.identity.path)
        } else {
            &asset.display_name
        });
        egui::ScrollArea::vertical().id_salt("cleanup-form").show(ui,|ui| {
            egui::CollapsingHeader::new("Original stream inventory").default_open(true).show(ui,|ui| {
                let first = self.stream_page.saturating_mul(64);
                egui::Grid::new("original-streams").striped(true).show(ui,|ui| {
                    for label in ["Index","Kind","Codec","Language","Title"] {ui.strong(label);} ui.end_row();
                    for stream in asset.probe.streams.iter().skip(first).take(64) {
                        ui.monospace(stream.index.to_string());ui.label(format!("{:?}",stream.kind));ui.label(&stream.codec);ui.label(stream.tags.get("language").map_or("und",String::as_str));ui.label(stream.tags.get("title").map_or("",String::as_str));ui.end_row();
                    }
                });
                if asset.probe.streams.len() > 64 { ui.horizontal(|ui| {if ui.add_enabled(self.stream_page>0,egui::Button::new("Previous streams")).clicked(){self.stream_page-=1;}ui.label(format!("Page {}",self.stream_page+1));if ui.add_enabled(first+64<asset.probe.streams.len(),egui::Button::new("Next streams")).clicked(){self.stream_page+=1;}}); }
            });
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
            ui.horizontal(|ui| {ui.label("Output");changed |= ui.add(egui::TextEdit::singleline(&mut self.output).desired_width(f32::INFINITY).char_limit(16384)).changed();});
            ui.small("An existing destination is preserved. Changed layouts require an admitted preservation profile for the selected output container.");
            if changed {self.changed();}
            if ui.add_enabled(!self.waiting && self.pending.is_none() && !self.output.trim().is_empty(),egui::Button::new("Review cleanup plan")).clicked() {
                self.review_cleanup(ui.ctx());
            }
            if ui.add_enabled(!self.waiting && self.pending.is_none(), egui::Button::new("Selection report")).clicked() {
                match self.normalized_intent() {
                    Ok(intent) => self.query("streams.clean.report", json!({"asset_ids":[asset.id],"intent":intent}), Action::SelectionReport(self.generation), ui.ctx()),
                    Err(error) => self.error = Some(error),
                }
            }
            let budget_changed = ui.collapsing("Execution limits", |ui| {
                let mut changed = deadline_control(ui, "Probe and output inspection", &mut self.execution_limits.probe);
                changed |= deadline_control(ui, "Copy, remux and each packet scan", &mut self.execution_limits.operation);
                ui.small("Seconds per stage. Disabled requires protected local-owner authority. Copy waits for any admitted filesystem call to return.");
                changed
            }).body_returned.unwrap_or(false);
            let disposition_changed = dispositions(ui, asset, &mut self.intent.disposition_patches);
            if budget_changed || disposition_changed { self.changed(); }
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
        ui.label(label);
        let mut disabled = policy.disabled();
        if ui.checkbox(&mut disabled, "Disabled").changed() {
            *policy = if disabled {
                DeadlinePolicy::Disabled
            } else {
                DeadlinePolicy::Finite { seconds: 120 }
            };
        }
        if let DeadlinePolicy::Finite { seconds } = policy {
            ui.add(egui::DragValue::new(seconds).range(1..=604800).suffix(" s"));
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
