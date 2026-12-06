//! Render the shared batch editor, review and accepted jobs.
use super::{Candidate, FolderBatchKind, plan_can_submit};
use crate::{Action, WizApp};
use eframe::egui;
use nw_domain::batches::{CleanupOutcome, ExtractKind};
use serde_json::json;

fn deadline_label(policy: nw_domain::execution::DeadlinePolicy) -> String {
    match policy {
        nw_domain::execution::DeadlinePolicy::Finite { seconds } => format!("{seconds} s"),
        nw_domain::execution::DeadlinePolicy::Disabled => "Disabled".into(),
    }
}
fn action_label(action: &Option<nw_domain::mux::CleanAction>) -> &'static str {
    match action {
        Some(nw_domain::mux::CleanAction::CopyUnchanged) => "Copy unchanged",
        Some(nw_domain::mux::CleanAction::Remux) => "Remux",
        Some(nw_domain::mux::CleanAction::Skip) => "Skip",
        None => "Rejected",
    }
}
fn state_label(state: &Option<nw_domain::records::JobState>) -> &'static str {
    use nw_domain::records::JobState;
    match state {
        Some(JobState::Queued) => "Queued",
        Some(JobState::Running) => "Running",
        Some(JobState::Verifying) => "Verifying",
        Some(JobState::Publishing) => "Publishing",
        Some(JobState::Succeeded) => "Succeeded",
        Some(JobState::Failed) => "Failed",
        Some(JobState::Cancelled) => "Cancelled",
        Some(JobState::Interrupted) => "Interrupted",
        Some(JobState::Skipped) => "Skipped",
        None => "Rejected during review",
    }
}

impl WizApp {
    fn explicit_batch_controls(&mut self, ui: &mut egui::Ui, idle: bool) {
        let mut changed = false;
        ui.horizontal(|ui| {
            if self.batch.extract {
                ui.label("Select each track by its one-based ordinal and give it a distinct .mkv path.");
            } else {
                ui.label("Select files with the media checkboxes. The current stream selection, file-time policy and execution limits apply to every candidate.");
            }
            changed |= ui.add_enabled(idle, egui::Checkbox::new(&mut self.batch.extract, "Extract streams")).changed();
        });
        if !self.batch.extract {
            let times = match self.file_times {
                nw_domain::file_times::FileTimeRequest::New => "New timestamps",
                nw_domain::file_times::FileTimeRequest::PreserveBestEffort => {
                    "Preserve timestamps (best effort)"
                }
                nw_domain::file_times::FileTimeRequest::RequireReviewed => {
                    "Require reviewed timestamps"
                }
            };
            ui.label(format!(
                "File times: {times} | Probe limit: {} | Operation limit: {}",
                deadline_label(self.execution_limits.probe),
                deadline_label(self.execution_limits.operation)
            ));
        }
        let mut add = None;
        let mut remove = None;
        let more_outputs = self.batch.candidates.len() < nw_domain::batches::MAX_BATCH_ITEMS;
        ui.add_enabled_ui(idle, |ui| {
            self.batch_policy_controls(ui, !self.batch.extract);
            egui::ScrollArea::vertical()
                .id_salt("batch-candidates")
                .max_height(150.0)
                .show(ui, |ui| {
                    for (index, item) in self.batch.candidates.iter_mut().enumerate() {
                        ui.push_id(index, |ui| {
                            if self.batch.extract {
                                ui.horizontal(|ui| {
                                    let selected = item.extract.kind;
                                    egui::ComboBox::from_id_salt("extract-kind")
                                        .selected_text(format!("{selected:?}"))
                                        .show_ui(ui, |ui| {
                                            ui.selectable_value(
                                                &mut item.extract.kind,
                                                ExtractKind::Video,
                                                "Video",
                                            );
                                            ui.selectable_value(
                                                &mut item.extract.kind,
                                                ExtractKind::Audio,
                                                "Audio",
                                            );
                                            ui.selectable_value(
                                                &mut item.extract.kind,
                                                ExtractKind::Subtitle,
                                                "Subtitle",
                                            );
                                        });
                                    changed |= selected != item.extract.kind;
                                    changed |= ui
                                        .add(
                                            egui::DragValue::new(&mut item.extract.ordinal)
                                                .range(1..=256)
                                                .prefix("Track "),
                                        )
                                        .changed();
                                    if ui
                                        .add_enabled(
                                            more_outputs,
                                            egui::Button::new("Add output for this file"),
                                        )
                                        .clicked()
                                    {
                                        add = Some(Candidate {
                                            asset_id: item.asset_id.clone(),
                                            name: item.name.clone(),
                                            output: String::new(),
                                            needs_output: false,
                                            extract: item.extract,
                                        });
                                    }
                                    if ui.button("Remove output").clicked() {
                                        remove = Some(index);
                                    }
                                });
                            }
                            ui.horizontal(|ui| {
                                ui.label(format!("{}. {}", index + 1, item.name));
                                changed |= ui
                                    .add(
                                        egui::TextEdit::singleline(&mut item.output)
                                            .char_limit(16384)
                                            .desired_width(620.0)
                                            .hint_text("Reviewed engine output path"),
                                    )
                                    .changed();
                            });
                        });
                    }
                });
        });
        if let Some(item) = add {
            self.batch.candidates.push(item);
            changed = true;
        }
        if let Some(index) = remove {
            self.batch.candidates.remove(index);
            changed = true;
        }
        if changed {
            self.batch.invalidate();
        }
    }

    pub(crate) fn batch_window(&mut self, ctx: &egui::Context) {
        if self.projects.active || !self.batch.open {
            return;
        }
        let mut open = true;
        let folder_kind = self.batch.folder.as_ref().map(|folder| folder.kind);
        let folder_mode = folder_kind.is_some();
        let folder_encode = matches!(folder_kind, Some(FolderBatchKind::Encode));
        let split_mode = self.batch.packet_split;
        let title = match folder_kind {
            Some(FolderBatchKind::Encode) => "Folder H.264 export",
            Some(FolderBatchKind::Extract) => "Folder stream extraction",
            Some(FolderBatchKind::Cleanup) => "Folder cleanup batch",
            None if split_mode => "Packet split",
            None if self.batch.extract => "Stream extraction batch",
            None => "Cleanup batch",
        };
        egui::Window::new(title).id(egui::Id::unique("Cleanup batch"))
            .default_pos(egui::pos2(24.0,160.0)).default_width(1040.0)
            .default_height(540.0).open(&mut open).show(ctx, |ui| {
                let idle = !self.waiting && self.pending.is_none();
                ui.horizontal(|ui| {
                    if !folder_mode && !split_mode && ui.add_enabled(idle && !self.batch.candidates.is_empty()
                        && self.batch.candidates.iter().all(|item| !item.output.is_empty() && !item.needs_output),
                        egui::Button::new("Review batch")).clicked() { self.review_batch(ui.ctx()); }
                    let eligible = self.batch.plan.as_deref().is_some_and(plan_can_submit);
                    if ui.add_enabled(idle && eligible,egui::Button::new("Run reviewed batch")).clicked() { self.run_reviewed_batch(ui.ctx()); }
                    if ui.add_enabled(idle,egui::Button::new("Refresh batch history")).clicked() {
                        self.query("batches.list",json!({"replace_snapshot":self.batch.snapshot}),Action::BatchHistory,ui.ctx());
                    }
                    if folder_mode || split_mode {
                        if ui.add_enabled(idle, egui::Button::new("Return to explicit candidates")).clicked() {
                            self.batch.folder = None;
                            self.batch.packet_split = false;
                            self.batch.invalidate();
                        }
                    } else {
                        ui.label(format!("{} explicit candidates",self.batch.candidates.len()));
                    }
                });
                if let Some(folder) = &self.batch.folder {
                    ui.label(format!("Retained folder snapshot {}", folder.snapshot.id));
                    ui.monospace(&folder.snapshot.hash);
                    ui.label(format!("Source directory: {}", folder.snapshot.root));
                    ui.label(format!("Requested output directory: {}", folder.requested_output_root));
                    ui.collapsing(format!("{} excluded snapshot rows", folder.excluded.len()), |ui| {
                        egui::ScrollArea::vertical().id_salt("folder-batch-exclusions").max_height(120.0).show(ui, |ui| {
                            for exclusion in &folder.excluded {
                                if let Some(entry) = folder.snapshot.entries.get(exclusion.index as usize) {
                                    ui.label(format!(
                                        "{} · {}",
                                        entry.relative_path,
                                        crate::folders::outcome_label(exclusion.outcome),
                                    ));
                                }
                            }
                        });
                    });
                } else if !split_mode {
                    self.explicit_batch_controls(ui, idle);
                }
                if let Some(plan) = self.batch.plan.clone() {
                    ui.separator();
                    ui.label(format!("Reviewed proposal: {}",plan.id));
                    ui.monospace(&plan.hash);
                    if !plan.unresolved.is_empty() {
                        ui.colored_label(egui::Color32::YELLOW,format!("Unresolved original indices: {:?}",plan.unresolved));
                    }
                    egui::ScrollArea::vertical().id_salt("batch-preview").max_height(170.0).show(ui,|ui| {
                        for item in &plan.items {
                            ui.horizontal(|ui| {
                                let action = if item.companion.is_some() && item.plan.is_some() {
                                    "Copy companion"
                                } else if folder_encode && item.plan.is_some() {
                                    "Encode video"
                                } else {
                                    action_label(&item.action)
                                };
                                ui.label(format!("{}. {} | {} | {} bytes",item.index+1,item.output_name,action,item.source_bytes));
                                if let Some(reference) = &item.plan
                                    && ui.add_enabled(idle,egui::Button::new("Plan details")).clicked() {
                                    self.query("plans.inspect",json!({"id":reference.id}),Action::Inspect,ui.ctx());
                                }
                            });
                            if item.output_collision_policy == Some(nw_domain::plans::CollisionPolicy::ReplaceReviewed) {
                                ui.label("Replace the reviewed existing output");
                            }
                            if (folder_mode || split_mode) && let Some(output) = &item.output_path {
                                ui.monospace(output);
                            }
                            if let Some(range) = item.packet_cut {
                                ui.label(format!("Original time {}/{} to {}/{} seconds (end exclusive)",
                                    range.start.numerator(), range.start.denominator(), range.end.numerator(), range.end.denominator()));
                            }
                            if let Some(extraction) = item.extraction {
                                ui.label(format!(
                                    "{:?} track {}{}",
                                    extraction.selector.kind,
                                    extraction.selector.ordinal,
                                    extraction.source_index.map_or_else(String::new, |index| format!(" · original stream {index}")),
                                ));
                            }
                            if let Some(error) = &item.error { ui.colored_label(egui::Color32::YELLOW,format!("{}: {}",error.code,error.message.as_deref().unwrap_or("Details require current owner access"))); }
                        }
                    });
                }
                if let Some(result) = self.batch.result.clone() {
                    ui.separator();
                    ui.strong(format!("Batch {}: {}/{} finished",result.id,result.finished,result.total));
                    ui.label(format!("{} succeeded | {} skipped | {} failed | {} cancelled | {} interrupted",
                        result.succeeded,result.skipped,result.failed,result.cancelled,result.interrupted));
                    ui.label(format!("Verified media inputs: {} bytes | outputs: {} bytes | output minus input: {} bytes",
                        result.successful_video_input_bytes,result.successful_video_output_bytes,result.successful_video_size_delta_bytes));
                    let media = &result.media;
                    if media.remuxed + media.copied_unchanged + media.skipped_no_audio_match > 0 {
                        ui.label(format!("{} remuxed | {} copied unchanged | {} skipped with no matching audio",
                            media.remuxed,media.copied_unchanged,media.skipped_no_audio_match));
                    }
                    let companions = &result.companions;
                    if companions.total > 0 {
                        ui.label(format!("Companions: {} copied | {} skipped | {} failed | {} cancelled | {} interrupted",
                            companions.copied,companions.skipped,companions.failed,companions.cancelled,companions.interrupted));
                        ui.label(format!("Verified companion inputs: {} bytes | outputs: {} bytes",
                            companions.successful_input_bytes,companions.successful_output_bytes));
                    }
                    if !result.complete && ui.add_enabled(idle,egui::Button::new("Request batch cancellation")).clicked() {
                        self.mutate("batches.cancel",json!({"id":result.id}),Action::BatchCancel,ui.ctx());
                    }
                    egui::ScrollArea::vertical().id_salt("batch-result").max_height(180.0).show(ui,|ui| {
                        if let Some(intake) = &result.folder_intake {
                            ui.collapsing(format!("{} failed folder intake rows", intake.failures.len()), |ui| {
                                ui.label(format!("Folder snapshot {}", intake.snapshot_id));
                                for failure in &intake.failures {
                                    let row = self.batch.folder.as_ref()
                                        .filter(|folder| folder.snapshot.id == intake.snapshot_id)
                                        .and_then(|folder| folder.snapshot.entries.get(failure.index as usize))
                                        .map_or_else(|| format!("Row {}", failure.index + 1), |entry| entry.relative_path.clone());
                                    ui.label(format!("{row} | {} | {}", crate::folders::outcome_label(failure.outcome), failure.error_code));
                                }
                            });
                        }
                        for item in &result.items {
                            ui.horizontal(|ui| {
                                let kind = if item.companion.is_some() { " | Companion" } else { "" };
                                let state = match item.cleanup_outcome {
                                    Some(CleanupOutcome::Remuxed) => "Remuxed",
                                    Some(CleanupOutcome::CopiedUnchanged) => "Copied unchanged",
                                    Some(CleanupOutcome::SkippedNoAudioMatch) => "Skipped with no matching audio",
                                    None => state_label(&item.state),
                                };
                                ui.label(format!("{}. {} | {state}{kind}",item.index+1,item.output_name));
                                if let Some(id) = &item.job_id
                                    && ui.add_enabled(idle,egui::Button::new("Job details")).clicked() {
                                    self.query("jobs.inspect",json!({"id":id}),Action::Inspect,ui.ctx());
                                }
                                if let Some(id) = &item.artifact_id
                                    && ui.add_enabled(idle,egui::Button::new("Output details")).clicked() {
                                    self.query("artifacts.manifest",json!({"artifact_id":id}),Action::ArtifactManifest,ui.ctx());
                                }
                            });
                            if let Some(error) = &item.error { ui.colored_label(egui::Color32::YELLOW,format!("{}: {}",error.code,error.message.as_deref().unwrap_or("Inspect the authorized child job for full details"))); }
                        }
                    });
                }
                if !self.batch.history.is_empty() {
                    ui.collapsing("Accepted batch history",|ui| {
                        let mut selected = None;
                        for item in &self.batch.history {
                            if ui.add_enabled(idle,egui::Button::new(format!("{} | {} reviewed candidates",item.id,item.total))).clicked() {
                                selected = Some(item.id.clone());
                            }
                        }
                        if let Some(id) = selected {
                            self.batch.active = Some(id.clone());
                            self.batch.result = None;
                            self.query("batches.inspect",json!({"id":id}),Action::BatchInspect,ui.ctx());
                        }
                        if self.batch.cursor.is_some() && ui.add_enabled(idle,egui::Button::new("Next batch page")).clicked() {
                            self.query("batches.list",json!({"cursor":self.batch.cursor}),Action::BatchHistory,ui.ctx());
                        }
                    });
                }
                if self.waiting { ui.label("Working with the local engine…"); }
                if !self.waiting && let Some(pending) = &self.pending {
                    let request = pending.request.clone();
                    let action = pending.action;
                    if ui.button("Reconnect and retry the same request").clicked() {
                        self.dispatch(request,action,ui.ctx());
                    }
                }

                if let Some(error) = &self.error { ui.colored_label(egui::Color32::YELLOW,error); }
                if !self.inspect.is_empty() { ui.collapsing("Selected plan or job details",|ui| {
                    egui::ScrollArea::vertical().max_height(180.0).show(ui,|ui| {
                        ui.add(egui::TextEdit::multiline(&mut self.inspect).code_editor().interactive(false).desired_width(f32::INFINITY));
                    });
                }); }
            });
        self.batch.open = open;
    }
}
