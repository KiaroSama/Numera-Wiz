//! Compose the shared workspace and handle frame input.
use super::*;

const CLEANUP_TEXT_SHORTCUT_HINT: &str =
    "Finish editing the text field before using Cleanup shortcuts.";

#[cfg(all(windows, target_arch = "x86_64"))]
use std::sync::atomic::{AtomicBool, Ordering};

#[cfg(all(windows, target_arch = "x86_64"))]
type FrameObserver = Box<dyn FnOnce(Arc<egui::ColorImage>) + Send>;

#[cfg(all(windows, target_arch = "x86_64"))]
pub(super) struct NativeStartupFrame {
    initial_request_id: Option<String>,
    observer: Option<FrameObserver>,
    workspace_drawn: Arc<AtomicBool>,
}

#[cfg(all(windows, target_arch = "x86_64"))]
impl WizApp {
    /// Arm the one-shot observer while the initial asset request is pending.
    pub fn observe_native_startup_frame(
        &mut self,
        observer: impl FnOnce(Arc<egui::ColorImage>) + Send + 'static,
    ) {
        if self.sequence == 1
            && self.native_startup_frame.is_none()
            && self.assets_snapshot.is_none()
            && let Some(pending) = &self.pending
            && pending.action == Action::Assets
            && pending.request.command.id == "assets.list"
        {
            self.native_startup_frame = Some(NativeStartupFrame {
                initial_request_id: Some(pending.request.request_id.clone()),
                observer: Some(Box::new(observer)),
                workspace_drawn: Arc::new(AtomicBool::new(false)),
            });
        }
    }

    fn initial_native_asset_request_pending(&self) -> bool {
        let initial = self
            .native_startup_frame
            .as_ref()
            .and_then(|frame| frame.initial_request_id.as_deref());
        initial.is_some_and(|id| {
            self.pending
                .as_ref()
                .is_some_and(|pending| pending.request.request_id == id)
        })
    }

    fn capture_native_startup_frame(&mut self, ctx: &egui::Context) {
        if ctx.viewport_id() != egui::ViewportId::ROOT
            || !self.assets.is_empty()
            || !self.source.is_empty()
            || self.folder.open
            || self.batch.open
            || self.event_window.open
            || self.artifact_manifest.is_some()
        {
            return;
        }
        let extent = ctx.viewport_rect().size() * ctx.pixels_per_point();
        let width = extent.x.ceil();
        let height = extent.y.ceil();
        if !(1.0..=4096.0).contains(&width)
            || !(1.0..=4096.0).contains(&height)
            || width * height > 8_388_608.0
        {
            return;
        }
        if let Some(frame) = &mut self.native_startup_frame {
            frame.workspace_drawn.store(true, Ordering::Release);
            if frame.initial_request_id.is_none()
                && let Some(observer) = frame.observer.take()
            {
                let workspace_drawn = Arc::clone(&frame.workspace_drawn);
                ctx.request_screenshot(move |image| {
                    // Glow executes the request on a later redraw. Require the same workspace then.
                    if workspace_drawn.load(Ordering::Acquire) {
                        observer(image);
                    }
                });
            }
        }
    }
}

impl WizApp {
    pub(super) fn consume_cleanup_shortcuts(
        &mut self,
        ctx: &egui::Context,
        text_was_focused: bool,
    ) {
        if self.projects.active || self.command_workspace.open || self.folder.open {
            return;
        }
        let review = egui::KeyboardShortcut::new(
            egui::Modifiers {
                shift: true,
                ..egui::Modifiers::COMMAND
            },
            egui::Key::Enter,
        );
        let run = egui::KeyboardShortcut::new(egui::Modifiers::COMMAND, egui::Key::Enter);
        let (review_pressed, run_pressed) = ctx.input_mut(|input| {
            let review_pressed = input.consume_shortcut(&review);
            let run_pressed = !review_pressed && input.consume_shortcut(&run);
            (review_pressed, run_pressed)
        });
        if !review_pressed && !run_pressed {
            return;
        }
        let text_focused = ctx.text_edit_focused();
        if text_was_focused || text_focused {
            if text_focused {
                self.status = CLEANUP_TEXT_SHORTCUT_HINT.into();
                ctx.request_repaint();
            }
        } else if review_pressed {
            self.review_cleanup(ctx);
        } else {
            self.run_reviewed(ctx);
        }
    }

    fn consume_file_drop(&mut self, ctx: &egui::Context) {
        let dropped = ctx.input_mut(|input| std::mem::take(&mut input.raw.dropped_files));
        if dropped.is_empty() || !self.intake_allowed(ctx) {
            return;
        }
        #[cfg(target_arch = "wasm32")]
        if let Some(file) = dropped.iter().find_map(|file| file.web_file().cloned()) {
            self.waiting = true;
            self.error = None;
            self.status = "Uploading media to the local engine…".into();
            let inbox = self.inbox.clone();
            let repaint = ctx.clone();
            self.client.upload_dropped(
                file,
                Box::new(move |response| {
                    if let Ok(mut slot) = inbox.lock() {
                        *slot = Some(Received {
                            request_id: None,
                            action: Action::Intake,
                            response,
                        });
                    }
                    repaint.request_repaint();
                }),
            );
            return;
        }
        if let Some(file) = dropped.iter().find(|file| file.path().is_absolute()) {
            let path = file.path();
            if let Some(path) = path.to_str() {
                self.source = path.into();
                self.mutate(
                    "assets.register",
                    json!({"path":self.source}),
                    Action::Register,
                    ctx,
                );
            } else {
                self.error = Some("This native path needs the lossless path adapter.".into());
            }
        }
    }
}

impl eframe::App for WizApp {
    fn raw_input_hook(&mut self, _ctx: &egui::Context, input: &mut egui::RawInput) {
        // egui's repeat tracking needs the same key on press and release, even
        // when Shift is released first. Typed punctuation arrives as Event::Text.
        for event in &mut input.events {
            if let egui::Event::Key {
                key,
                physical_key: Some(egui::Key::Semicolon),
                modifiers,
                ..
            } = event
                && *key == egui::Key::Colon
                && modifiers.shift
            {
                *key = egui::Key::Semicolon;
            }
        }
    }

    fn logic(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.projects.program_save.receive();
        self.source_preview.save.receive();
        let saved = self.save_inbox.lock().ok().and_then(|mut slot| slot.take());
        if let Some(saved) = saved {
            self.save_control = None;
            self.save_status = match saved {
                Ok(receipt) => {
                    let warning = if receipt.warnings.is_empty() {
                        String::new()
                    } else {
                        format!(" Warning: {}", receipt.warnings.join(", "))
                    };
                    format!(
                        "Saved {} verified bytes to {}.{}",
                        receipt.encoded_byte_count, receipt.destination, warning
                    )
                }
                Err(error) => match error.strip_prefix("PUBLICATION_DURABILITY_UNCONFIRMED: ") {
                    Some(installed) => installed.to_owned(),
                    None => format!("Client copy did not finish: {error}"),
                },
            };
        }
        #[cfg(all(windows, target_arch = "x86_64"))]
        let initial_native_asset_request = self.initial_native_asset_request_pending();
        self.receive(ctx);
        #[cfg(all(windows, target_arch = "x86_64"))]
        if initial_native_asset_request
            && self
                .assets_snapshot
                .as_ref()
                .is_some_and(|snapshot| !snapshot.is_empty())
            && let Some(frame) = &mut self.native_startup_frame
        {
            frame.initial_request_id = None;
        }
        self.command_workspace.receive_save();
        self.receive_inventory_save();
        if !self.command_workspace.open {
            self.schedule_projects(ctx);
            self.schedule_output(ctx);
            self.schedule_batch(ctx);
        }
        if !self.projects.active
            && !self.command_workspace.open
            && !self.waiting
            && self.pending.is_none()
            && self.jobs.iter().any(|job| !job.state.terminal())
        {
            if self.last_jobs.elapsed() >= Duration::from_secs(1) {
                self.refresh_jobs(ctx);
            }
            ctx.request_repaint_after(Duration::from_millis(250));
        }
    }
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        #[cfg(all(windows, target_arch = "x86_64"))]
        if let Some(frame) = &self.native_startup_frame {
            frame.workspace_drawn.store(false, Ordering::Release);
        }
        self.consume_file_drop(ui.ctx());
        let cleanup_was_active =
            !self.projects.active && !self.command_workspace.open && !self.folder.open;
        let text_was_focused = ui.ctx().text_edit_focused();
        if self.folder.open
            && ui
                .ctx()
                .input_mut(|input| input.consume_key(egui::Modifiers::NONE, egui::Key::Escape))
        {
            self.close_folder();
        } else if (self.batch.open || self.artifact_manifest.is_some())
            && ui
                .ctx()
                .input_mut(|input| input.consume_key(egui::Modifiers::NONE, egui::Key::Escape))
        {
            if self.batch.open {
                self.batch.open = false;
            } else {
                self.artifact_manifest = None;
            }
        }
        if self.folder.open {
            ui.disable();
        }
        egui::Panel::top("navigation").show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.heading("Numera Wiz");
                ui.separator();
                if self.command_workspace.open {
                    ui.strong("Commands");
                    if ui
                        .add_enabled(
                            self.can_close_commands(),
                            egui::Button::new("Return to workspace"),
                        )
                        .clicked()
                    {
                        self.close_commands(ui.ctx());
                    }
                    return;
                }
                ui.strong("Media tools");
                ui.separator();
                ui.label("Stream Cleanup");
                ui.separator();
                if self.projects.active {
                    ui.strong("Projects");
                    if ui
                        .add_enabled(self.request_idle(), egui::Button::new("Return to Cleanup"))
                        .clicked()
                    {
                        self.leave_projects(ui.ctx());
                    }
                } else if ui
                    .add_enabled(
                        self.workspace_switch_allowed(),
                        egui::Button::new("Projects"),
                    )
                    .clicked()
                {
                    self.enter_projects(ui.ctx());
                }
                self.folder_controls(ui);
                if ui
                    .add_enabled(
                        self.workspace_switch_allowed(),
                        egui::Button::new("Commands"),
                    )
                    .clicked()
                {
                    self.open_commands(ui.ctx());
                }
                if ui
                    .add_enabled(self.workspace_switch_allowed(), egui::Button::new("Events"))
                    .clicked()
                {
                    self.event_window.open = true;
                }
            });
        });
        self.present_event_window(ui.ctx());
        if self.command_workspace.open {
            self.command_workspace_ui(ui);
            return;
        }
        if self.projects.active {
            self.project_workspace(ui);
            return;
        }
        egui::Panel::bottom("job-queue")
            .default_size(160.0)
            .resizable(true)
            .show(ui, |ui| self.jobs(ui));
        egui::Panel::left("media-panel")
            .default_size(260.0)
            .resizable(true)
            .show(ui, |ui| self.catalog(ui));
        egui::Panel::right("plan-panel")
            .default_size(340.0)
            .resizable(true)
            .show(ui, |ui| self.plan_panel(ui));
        egui::CentralPanel::default().show(ui,|ui| {
            ui.heading("Stream Cleanup");
            ui.label("Inspect the original streams, select what to keep, then review the plan before running it.");
            ui.separator();
            if ui.add_enabled(self.intake_allowed(ui.ctx()),egui::Button::new("Choose media…")).clicked(){
                self.choose_media(ui.ctx());
            }
            ui.horizontal(|ui| {
                ui.label("Input");
                ui.add(egui::TextEdit::singleline(&mut self.source).hint_text("Absolute path granted to this session").desired_width((ui.available_width()-150.0).max(80.0)));
                let path_ready = self.request_idle() && !self.source.trim().is_empty();
                if ui.add_enabled(path_ready, egui::Button::new("Add media")).clicked() {
                    self.mutate("assets.register", json!({"path": self.source}), Action::Register, ui.ctx());
                }
                if ui.add_enabled(path_ready, egui::Button::new("Probe")).clicked() {
                    self.source_probe = None;
                    self.query("media.probe", json!({"path": self.source}), Action::ProbePath, ui.ctx());
                }
            });
            if self.status == CLEANUP_TEXT_SHORTCUT_HINT && !self.waiting {
                ui.label(CLEANUP_TEXT_SHORTCUT_HINT);
            }
            if let Some(probe) = &self.source_probe {
                ui.collapsing("Probe report", |ui| {
                    ui.label(&probe.path);
                    egui::ScrollArea::both().id_salt("source-probe").max_height(220.0).show(ui, |ui| {
                        ui.add(egui::Label::new(egui::RichText::new(&probe.report).monospace()).selectable(true));
                    });
                });
            }
            if let Some(asset) = self.selected_asset() { self.cleanup(ui,&asset); }
            else { ui.add_space(30.0); ui.label("Choose a file, drop media here, or enter an authorized engine path."); }
            ui.separator();
            if self.waiting {
                ui.label("Working with the local engine…");
            } else if self.status != CLEANUP_TEXT_SHORTCUT_HINT {
                ui.label(&self.status);
            }
            if let Some(error) = &self.error { ui.colored_label(egui::Color32::from_rgb(237,143,112),error); }
            if !self.waiting && let Some(pending) = &self.pending {
                let request = pending.request.clone(); let action = pending.action;
                if ui.button("Reconnect and retry the same request").clicked() { self.dispatch(request,action,ui.ctx()); }
            }
            egui::CollapsingHeader::new("Command details").show(ui,|ui| {
                if ui.add_enabled(!self.waiting && self.pending.is_none(),egui::Button::new("Inspect available operations")).clicked() { self.query("commands.list",json!({}),Action::Inspect,ui.ctx()); }
                egui::ScrollArea::vertical().max_height(180.0).show(ui,|ui| { ui.add(egui::TextEdit::multiline(&mut self.inspect).code_editor().interactive(false).desired_width(f32::INFINITY)); });
            });
            self.capability_panel(ui);
            self.config_import_panel(ui);
            if let Some(asset) = self.selected_asset() {
                self.ale_panel(ui);
                self.volume_panel(ui, &asset);
                self.extraction_panel(ui, &asset);
                self.reference_panel(ui, &asset);
                self.observations_panel(ui, &asset);
                self.track_append_panel(ui, &asset);
                self.packet_cut_panel(ui, &asset);
                self.normalize_panel(ui, &asset);
                self.audio_edit_panel(ui, &asset);
                self.subtitle_burn_panel(ui, &asset);
                self.media_join_panel(ui, &asset);
                self.video_retime_panel(ui, &asset);
                self.avc_export_panel(ui, &asset);
                self.scenes_panel(ui, &asset);
            }
        });
        if !self.folder.open {
            self.batch_window(ui.ctx());
        }
        self.folder_window(ui.ctx());
        if cleanup_was_active {
            // Widgets can acquire text focus during this input pass.
            self.consume_cleanup_shortcuts(ui.ctx(), text_was_focused);
        }
        #[cfg(all(windows, target_arch = "x86_64"))]
        if self.native_startup_frame.is_some() {
            self.capture_native_startup_frame(ui.ctx());
        }
    }
}
