//! Render producer jobs and control verified client copies.
use super::{
    theme::{self, Tone},
    *,
};

fn job_state_tone(state: &jobs::State) -> Tone {
    use nw_domain::{media_execution::MediaJobState, records::JobState};
    match state {
        jobs::State::Legacy(JobState::Succeeded) | jobs::State::Media(MediaJobState::Succeeded) => {
            Tone::Success
        }
        jobs::State::Legacy(JobState::Failed | JobState::Cancelled | JobState::Interrupted)
        | jobs::State::Media(
            MediaJobState::Failed | MediaJobState::Cancelled | MediaJobState::Interrupted,
        ) => Tone::Danger,
        jobs::State::Legacy(JobState::Running | JobState::Verifying | JobState::Publishing)
        | jobs::State::Media(
            MediaJobState::Preparing
            | MediaJobState::Running
            | MediaJobState::Verifying
            | MediaJobState::Publishing,
        ) => Tone::Info,
        jobs::State::Media(MediaJobState::Cancelling) => Tone::Warning,
        jobs::State::Legacy(JobState::Queued | JobState::Skipped)
        | jobs::State::Media(MediaJobState::Queued) => Tone::Neutral,
    }
}

fn format_bytes_str(raw: &str) -> String {
    raw.parse::<u64>()
        .map(theme::format_bytes)
        .unwrap_or_else(|_| raw.to_owned())
}

fn format_us_str(raw: &str) -> String {
    raw.parse::<i64>()
        .map(theme::format_duration_us)
        .unwrap_or_else(|_| raw.to_owned())
}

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
        let t = self.current_tokens();
        if let Some(control) = &self.save_control {
            ui.horizontal(|ui| {
                let copied = control.copied();
                ui.label(egui::RichText::new("Client copy").color(t.text_dim));
                theme::numeric_chip(
                    ui,
                    t,
                    &theme::format_bytes(copied),
                    104.0,
                    &format!("{copied} bytes copied"),
                );
                if control.is_cancelling() {
                    theme::status_pill(ui, t, "Cancelling…", Tone::Warning);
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
            ui.add(
                egui::Label::new(egui::RichText::new(&self.save_status).color(t.text_dim))
                    .wrap_mode(egui::TextWrapMode::Wrap),
            );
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
        let t = self.current_tokens();
        let idle = !self.waiting && self.pending.is_none();
        ui.horizontal(|ui| {
            ui.label(
                egui::RichText::new("Jobs")
                    .size(15.5)
                    .family(egui::FontFamily::Name("Bold".into()))
                    .color(t.text),
            );
            theme::numeric_chip(
                ui,
                t,
                &self.jobs.len().to_string(),
                52.0,
                &format!("{} job(s) shown", self.jobs.len()),
            );
            if ui
                .add_enabled(idle, egui::Button::new("Refresh jobs"))
                .clicked()
            {
                self.refresh_jobs(ui.ctx());
            }
            if self.jobs_cursor.is_some()
                && ui
                    .add_enabled(idle, egui::Button::new("Next jobs page"))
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
            .max_height(155.0)
            .auto_shrink([false, false])
            .show(ui, |ui| {
                for (row_idx, job) in self.jobs.iter().enumerate() {
                    let row_bg = if row_idx % 2 == 0 {
                        t.card_bg
                    } else {
                        t.row_alt
                    };
                    egui::Frame::NONE
                        .fill(row_bg)
                        .stroke(egui::Stroke::new(1.0, t.border_subtle))
                        .corner_radius(egui::CornerRadius::same(t.radius_sm))
                        .inner_margin(egui::Margin::symmetric(8, 4))
                        .show(ui, |ui| {
                            ui.set_max_width(ui.available_width());
                            ui.horizontal_wrapped(|ui| {
                                let short_id: String = job.id.chars().take(8).collect();
                                theme::numeric_chip(ui, t, &short_id, 84.0, &job.id);
                                theme::status_pill(
                                    ui,
                                    t,
                                    &job.state.label(),
                                    job_state_tone(&job.state),
                                );
                                ui.add(
                                    egui::Label::new(
                                        egui::RichText::new(&job.output_name).color(t.text),
                                    )
                                    .truncate(),
                                )
                                .on_hover_text(&job.output_name);
                                if !job.state.terminal()
                                    && let Some(progress) = &job.remux_progress
                                {
                                    let out_time = progress
                                        .reported_out_time_us
                                        .as_deref()
                                        .map(format_us_str)
                                        .unwrap_or_else(|| "—".into());
                                    let out_bytes = progress
                                        .output_bytes
                                        .as_deref()
                                        .map(format_bytes_str)
                                        .unwrap_or_else(|| "—".into());
                                    theme::numeric_chip(
                                        ui,
                                        t,
                                        &out_time,
                                        102.0,
                                        &format!(
                                            "FFmpeg time: {} us",
                                            progress
                                                .reported_out_time_us
                                                .as_deref()
                                                .unwrap_or("unknown")
                                        ),
                                    );
                                    theme::numeric_chip(
                                        ui,
                                        t,
                                        &out_bytes,
                                        96.0,
                                        &format!(
                                            "Output: {} bytes",
                                            progress.output_bytes.as_deref().unwrap_or("unknown")
                                        ),
                                    );
                                }
                                if !job.state.terminal()
                                    && let Some(progress) = &job.progress
                                {
                                    let stage = match progress.stage {
                                        nw_domain::execution::ProgressStage::CopyBytes => "Copy",
                                        nw_domain::execution::ProgressStage::VerifyStagingBytes => {
                                            "Verify saved"
                                        }
                                        nw_domain::execution::ProgressStage::VerifySourceBytes => {
                                            "Recheck source"
                                        }
                                    };
                                    let done = format_bytes_str(&progress.completed_bytes);
                                    let total = format_bytes_str(&progress.total_bytes);
                                    theme::numeric_chip(
                                        ui,
                                        t,
                                        &format!("{stage}: {done} / {total}"),
                                        180.0,
                                        &format!(
                                            "{stage}: {} / {} bytes",
                                            progress.completed_bytes, progress.total_bytes
                                        ),
                                    );
                                }
                                if job.warning_count > 0 {
                                    theme::status_pill(
                                        ui,
                                        t,
                                        &format!("{} warn", job.warning_count),
                                        Tone::Warning,
                                    )
                                    .on_hover_text(format!("{} warning(s)", job.warning_count));
                                }
                                if job.state.succeeded()
                                    && ui
                                        .add_enabled(idle, egui::Button::new("Output details"))
                                        .clicked()
                                {
                                    artifact = Some(job.artifact_id.clone());
                                }
                                if !job.state.terminal()
                                    && ui.add_enabled(idle, egui::Button::new("Cancel")).clicked()
                                {
                                    cancel = Some(job.id.clone());
                                }
                                if ui
                                    .add_enabled(idle, egui::Button::new("Job details"))
                                    .clicked()
                                {
                                    inspect_job = Some(job.id.clone());
                                }
                            });
                            if let Some(error) = &job.error_code {
                                ui.add(
                                    egui::Label::new(
                                        egui::RichText::new(error)
                                            .size(11.5)
                                            .monospace()
                                            .color(t.danger),
                                    )
                                    .truncate(),
                                )
                                .on_hover_text(error);
                            }
                        });
                    ui.add_space(3.0);
                }
                if self.jobs.is_empty() {
                    ui.label(
                        egui::RichText::new(
                            "Accepted jobs appear here. Closing this window does not cancel them.",
                        )
                        .color(t.text_dim),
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
            egui::Window::new("Output details")
                .default_pos(egui::pos2(24.0, 260.0))
                .default_width(720.0)
                .open(&mut open)
                .show(ui.ctx(), |ui| {
                    ui.horizontal(|ui| {
                        ui.label(egui::RichText::new("Verified size").color(t.text_dim));
                        theme::numeric_chip(
                            ui,
                            t,
                            &format_bytes_str(&manifest.encoded_byte_count.to_string()),
                            120.0,
                            &format!("Verified bytes: {}", manifest.encoded_byte_count),
                        );
                    });
                    ui.label(egui::RichText::new("SHA-256").color(t.text_dim));
                    ui.add(
                        egui::Label::new(egui::RichText::new(&manifest.sha256).monospace())
                            .selectable(true)
                            .wrap_mode(egui::TextWrapMode::Wrap),
                    );
                    ui.horizontal(|ui| {
                        ui.label(egui::RichText::new("Job").color(t.text_dim));
                        theme::numeric_chip(ui, t, &manifest.job_id, 280.0, &manifest.job_id);
                    });
                    #[cfg(not(target_arch = "wasm32"))]
                    {
                        let dest_lbl = ui.label("Client destination");
                        ui.add(
                            egui::TextEdit::singleline(&mut self.save_destination)
                                .id(egui::Id::unique("artifact-save-destination"))
                                .hint_text(
                                    "Absolute new file path; leave blank for the Save As dialog",
                                )
                                .desired_width(f32::INFINITY),
                        )
                        .labelled_by(dest_lbl.id);
                        ui.small("An existing native destination is preserved.");
                    }
                    let save_button = theme::primary_button(
                        ui,
                        t,
                        self.save_control.is_none(),
                        "Save verified copy…",
                    );
                    #[cfg(target_arch = "wasm32")]
                    if self.focus_artifact_save {
                        save_button.request_focus();
                        self.focus_artifact_save = false;
                    }
                    if save_button.clicked() {
                        save = Some(manifest.clone());
                    }
                    if ui.button("Copy manifest URI").clicked() {
                        ui.ctx().copy_text(manifest.manifest_uri.clone());
                    }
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
