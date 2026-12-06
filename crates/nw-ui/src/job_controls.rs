//! Render producer jobs and control verified client copies.
use super::*;

impl WizApp {
    fn save_artifact(
        &mut self,
        manifest: nw_domain::artifacts::ArtifactManifest,
        ctx: &egui::Context,
    ) {
        if self.projects.active || !self.request_idle() || self.save_control.is_some() {
            return;
        }
        #[cfg(not(target_arch = "wasm32"))]
        let destination =
            (!self.save_destination.trim().is_empty()).then(|| self.save_destination.clone());
        #[cfg(target_arch = "wasm32")]
        let destination = None;
        let control = Arc::new(nw_domain::download::SaveControl::default());
        self.save_control = Some(control.clone());
        self.save_status = "Selecting a client destination and verifying its artifact copy…".into();
        let inbox = self.save_inbox.clone();
        let repaint = ctx.clone();
        self.client.save_artifact(
            manifest,
            destination,
            control,
            Box::new(move |result| {
                if let Ok(mut slot) = inbox.lock() {
                    *slot = Some(result);
                }
                repaint.request_repaint();
            }),
        );
    }
    fn save_controls(&mut self, ui: &mut egui::Ui) {
        if let Some(control) = &self.save_control {
            ui.horizontal(|ui| {
                ui.label(format!("Client copy: {} bytes", control.copied()));
                if control.is_cancelling() {
                    ui.label("Cancelling; waiting for active writes and cleanup…");
                } else if ui.button("Cancel client copy").clicked() {
                    self.save_status = if control.cancel() {
                        "Cancellation requested; waiting for active writes and cleanup.".into()
                    } else {
                        "Client publication is already underway; waiting for its result.".into()
                    };
                }
            });
            ui.ctx().request_repaint_after(Duration::from_millis(100));
        }
        if !self.save_status.is_empty() {
            ui.label(&self.save_status);
        }
    }
    pub(super) fn run_reviewed(&mut self, ctx: &egui::Context) {
        if self.cleanup_actions_allowed(ctx)
            && !self.folder.open
            && !self.waiting
            && self.pending.is_none()
            && let Some(plan) = self.plan.clone()
        {
            self.mutate(
                "jobs.submit",
                json!({"plan_id":plan.id,"plan_hash":plan.hash}),
                Action::Submit,
                ctx,
            );
        }
    }
    pub(super) fn jobs(&mut self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            ui.heading("Jobs");
            if ui
                .add_enabled(
                    !self.waiting && self.pending.is_none(),
                    egui::Button::new("Refresh jobs"),
                )
                .clicked()
            {
                self.refresh_jobs(ui.ctx());
            }
            if self.jobs_cursor.is_some()
                && ui
                    .add_enabled(
                        !self.waiting && self.pending.is_none(),
                        egui::Button::new("Next jobs page"),
                    )
                    .clicked()
            {
                self.query(
                    "jobs.list",
                    json!({"cursor":self.jobs_cursor}),
                    Action::Jobs,
                    ui.ctx(),
                );
            }
        });
        let mut cancel = None;
        let mut artifact = None;
        let mut inspect_job = None;
        egui::ScrollArea::vertical()
            .id_salt("jobs")
            .max_height(145.0)
            .show(ui, |ui| {
                for job in &self.jobs {
                    ui.horizontal(|ui| {
                        ui.monospace(job.id.chars().take(8).collect::<String>());
                        ui.label(job.state.label());
                        ui.label(&job.output_name);
                        if !job.state.terminal()
                            && let Some(progress) = &job.remux_progress
                        {
                            ui.small(format!(
                                "FFmpeg time: {} us | output: {} bytes",
                                progress
                                    .reported_out_time_us
                                    .as_deref()
                                    .unwrap_or("unknown"),
                                progress.output_bytes.as_deref().unwrap_or("unknown"),
                            ));
                        }
                        if !job.state.terminal()
                            && let Some(progress) = &job.progress
                        {
                            let stage = match progress.stage {
                                nw_domain::execution::ProgressStage::CopyBytes => "Copy",
                                nw_domain::execution::ProgressStage::VerifyStagingBytes => {
                                    "Verify saved bytes"
                                }
                                nw_domain::execution::ProgressStage::VerifySourceBytes => {
                                    "Recheck source"
                                }
                            };
                            ui.small(format!(
                                "{stage}: {} / {} bytes",
                                progress.completed_bytes, progress.total_bytes
                            ));
                        }
                        if job.state.succeeded()
                            && ui
                                .add_enabled(
                                    !self.waiting && self.pending.is_none(),
                                    egui::Button::new("Output details"),
                                )
                                .clicked()
                        {
                            artifact = Some(job.artifact_id.clone());
                        }
                        if !job.state.terminal()
                            && ui
                                .add_enabled(
                                    !self.waiting && self.pending.is_none(),
                                    egui::Button::new("Cancel"),
                                )
                                .clicked()
                        {
                            cancel = Some(job.id.clone());
                        }
                        if ui
                            .add_enabled(
                                !self.waiting && self.pending.is_none(),
                                egui::Button::new("Job details"),
                            )
                            .clicked()
                        {
                            inspect_job = Some(job.id.clone());
                        }
                        if job.warning_count > 0 {
                            ui.colored_label(
                                egui::Color32::from_rgb(237, 177, 99),
                                format!("{} warning(s)", job.warning_count),
                            );
                        }
                    });
                    if let Some(error) = &job.error_code {
                        ui.colored_label(egui::Color32::from_rgb(237, 143, 112), error);
                    }
                }
                if self.jobs.is_empty() {
                    ui.label(
                        "Accepted jobs appear here. Closing this window does not cancel them.",
                    );
                }
            });
        if let Some(id) = inspect_job {
            self.query("jobs.inspect", json!({"id":id}), Action::Inspect, ui.ctx());
        }
        if let Some(id) = artifact {
            self.query(
                "artifacts.manifest",
                json!({"artifact_id":id}),
                Action::ArtifactManifest,
                ui.ctx(),
            );
        }
        let mut open = self.artifact_manifest.is_some();
        let mut save = None;
        if !self.folder.open
            && let Some(manifest) = self.artifact_manifest.clone()
        {
            egui::Window::new("Output details").default_pos(egui::pos2(24.0, 260.0))
                .default_width(720.0).open(&mut open).show(ui.ctx(), |ui| {
                ui.label(format!("Verified bytes: {}", manifest.encoded_byte_count));
                ui.label("SHA-256"); ui.monospace(&manifest.sha256);
                ui.label(format!("Job: {}", manifest.job_id));
                #[cfg(not(target_arch = "wasm32"))]
                {
                    ui.label("Client destination");
                    ui.add(egui::TextEdit::singleline(&mut self.save_destination)
                        .id(egui::Id::unique("artifact-save-destination"))
                        .hint_text("Absolute new file path; leave blank for the Save As dialog")
                        .desired_width(f32::INFINITY));
                    ui.small("An existing native destination is preserved.");
                }
                let save_button = ui.add_enabled(self.save_control.is_none(), egui::Button::new("Save verified copy…"));
                #[cfg(target_arch = "wasm32")]
                if self.focus_artifact_save {
                    save_button.request_focus();
                    self.focus_artifact_save = false;
                }
                if save_button.clicked() {
                    save = Some(manifest.clone());
                }
                if ui.button("Copy manifest URI").clicked() { ui.ctx().copy_text(manifest.manifest_uri.clone()); }
                ui.small("Reading this output requires current job access. A copied URI does not grant access.");
            });
        }
        if let Some(manifest) = save {
            self.save_artifact(manifest, ui.ctx());
        }
        if !open {
            self.artifact_manifest = None;
        }
        self.save_controls(ui);
        if !self.folder.open {
            self.selection_report_window(ui.ctx());
        }
        if let Some(id) = cancel {
            self.mutate("jobs.cancel", json!({"id":id}), Action::Cancel, ui.ctx());
        }
    }
}
