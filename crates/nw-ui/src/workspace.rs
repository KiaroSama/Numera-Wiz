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
        if self.request_idle() {
            if self.prefs_save_pending {
                self.prefs_save_pending = false;
                if let Ok(params) = serde_json::to_value(&self.prefs) {
                    self.query(
                        nw_domain::preferences::SET_COMMAND,
                        params,
                        Action::PreferencesSet,
                        ctx,
                    );
                }
            } else if !self.prefs_loaded && self.assets_snapshot.is_some() {
                self.prefs_loaded = true;
                self.query(
                    nw_domain::preferences::GET_COMMAND,
                    json!({}),
                    Action::PreferencesGet,
                    ctx,
                );
            }
        }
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
        self.draw_ui(ui);
    }
}

impl WizApp {
    pub(super) fn close_transient_overlays(&mut self) {
        self.palette.open = false;
        self.quick_export.open = false;
        self.prefs_open = false;
        self.donate_open = false;
        self.about_open = false;
    }

    pub(super) fn handle_studio_layout_shortcuts(&mut self, ctx: &egui::Context) {
        use egui::{Key, Modifiers};
        if crate::shortcuts_input::layout_independent_key_pressed(
            ctx,
            Key::Comma,
            Modifiers::COMMAND,
        ) {
            let next = !self.prefs_open;
            self.close_transient_overlays();
            self.prefs_open = next;
            return;
        }
        if crate::shortcuts_input::layout_independent_key_pressed(ctx, Key::K, Modifiers::COMMAND) {
            let next = !self.palette.open;
            self.close_transient_overlays();
            if next {
                self.palette.open_palette();
            }
            return;
        }
        if ctx.egui_wants_keyboard_input()
            || self.prefs_open
            || self.palette.open
            || self.donate_open
            || self.about_open
        {
            return;
        }
        if crate::shortcuts_input::layout_independent_key_pressed(ctx, Key::V, Modifiers::NONE) {
            self.dock.tool = crate::studio_dock::TimelineTool::Select;
            self.dock.active_tool = crate::icons_tools::ToolId::Selection;
            self.status = self.dock.active_tool.hint().into();
        } else if crate::shortcuts_input::layout_independent_key_pressed(
            ctx,
            Key::A,
            Modifiers::SHIFT,
        ) {
            self.dock.tool = crate::studio_dock::TimelineTool::TrackSelect;
            self.dock.active_tool = crate::icons_tools::ToolId::TrackSelectBackward;
            self.status = self.dock.active_tool.hint().into();
        } else if crate::shortcuts_input::layout_independent_key_pressed(
            ctx,
            Key::A,
            Modifiers::NONE,
        ) {
            self.dock.tool = crate::studio_dock::TimelineTool::TrackSelect;
            self.dock.active_tool = crate::icons_tools::ToolId::TrackSelectForward;
            self.status = self.dock.active_tool.hint().into();
        } else if crate::shortcuts_input::layout_independent_key_pressed(
            ctx,
            Key::B,
            Modifiers::NONE,
        ) {
            self.dock.tool = crate::studio_dock::TimelineTool::Ripple;
            self.dock.active_tool = crate::icons_tools::ToolId::Ripple;
            self.status = self.dock.active_tool.hint().into();
        } else if crate::shortcuts_input::layout_independent_key_pressed(
            ctx,
            Key::N,
            Modifiers::NONE,
        ) {
            self.dock.tool = crate::studio_dock::TimelineTool::Roll;
            self.dock.active_tool = crate::icons_tools::ToolId::Rolling;
            self.status = self.dock.active_tool.hint().into();
        } else if crate::shortcuts_input::layout_independent_key_pressed(
            ctx,
            Key::R,
            Modifiers::NONE,
        ) {
            self.dock.tool = crate::studio_dock::TimelineTool::RateStretch;
            self.dock.active_tool = crate::icons_tools::ToolId::RateStretch;
            self.status = self.dock.active_tool.hint().into();
        } else if crate::shortcuts_input::layout_independent_key_pressed(
            ctx,
            Key::C,
            Modifiers::NONE,
        ) {
            self.dock.tool = crate::studio_dock::TimelineTool::Razor;
            self.dock.active_tool = crate::icons_tools::ToolId::Razor;
            self.status = self.dock.active_tool.hint().into();
        } else if crate::shortcuts_input::layout_independent_key_pressed(
            ctx,
            Key::Y,
            Modifiers::NONE,
        ) {
            self.dock.tool = crate::studio_dock::TimelineTool::Slip;
            self.dock.active_tool = crate::icons_tools::ToolId::Slip;
            self.status = self.dock.active_tool.hint().into();
        } else if crate::shortcuts_input::layout_independent_key_pressed(
            ctx,
            Key::U,
            Modifiers::NONE,
        ) {
            self.dock.tool = crate::studio_dock::TimelineTool::Slide;
            self.dock.active_tool = crate::icons_tools::ToolId::Slide;
            self.status = self.dock.active_tool.hint().into();
        } else if crate::shortcuts_input::layout_independent_key_pressed(
            ctx,
            Key::P,
            Modifiers::NONE,
        ) {
            self.dock.active_tool = crate::icons_tools::ToolId::Pen;
            self.status = self.dock.active_tool.hint().into();
        } else if crate::shortcuts_input::layout_independent_key_pressed(
            ctx,
            Key::H,
            Modifiers::NONE,
        ) {
            self.dock.tool = crate::studio_dock::TimelineTool::Hand;
            self.dock.active_tool = crate::icons_tools::ToolId::Hand;
            self.status = self.dock.active_tool.hint().into();
        } else if crate::shortcuts_input::layout_independent_key_pressed(
            ctx,
            Key::Z,
            Modifiers::NONE,
        ) {
            self.dock.tool = crate::studio_dock::TimelineTool::Zoom;
            self.dock.active_tool = crate::icons_tools::ToolId::Zoom;
            self.status = self.dock.active_tool.hint().into();
        } else if crate::shortcuts_input::layout_independent_key_pressed(
            ctx,
            Key::T,
            Modifiers::NONE,
        ) {
            self.dock.active_tool = crate::icons_tools::ToolId::Type;
            self.status = self.dock.active_tool.hint().into();
        } else if crate::shortcuts_input::layout_independent_key_pressed(
            ctx,
            Key::S,
            Modifiers::NONE,
        ) {
            self.dock.snap_enabled = !self.dock.snap_enabled;
            self.status = if self.dock.snap_enabled {
                "Timeline snap enabled".into()
            } else {
                "Timeline snap disabled".into()
            };
        } else if crate::shortcuts_input::layout_independent_key_pressed(
            ctx,
            Key::K,
            Modifiers::NONE,
        ) || crate::shortcuts_input::layout_independent_key_pressed(
            ctx,
            Key::Space,
            Modifiers::NONE,
        ) {
            self.dock.playing = !self.dock.playing;
        } else if crate::shortcuts_input::layout_independent_key_pressed(
            ctx,
            Key::J,
            Modifiers::NONE,
        ) {
            self.dock.playhead_frame = (self.dock.playhead_frame - 15).max(0);
        } else if crate::shortcuts_input::layout_independent_key_pressed(
            ctx,
            Key::L,
            Modifiers::NONE,
        ) {
            self.dock.playhead_frame += 15;
        } else if crate::shortcuts_input::layout_independent_key_pressed(
            ctx,
            Key::I,
            Modifiers::NONE,
        ) {
            self.project_dirty = true;
            self.status = "In point marked".into();
        } else if crate::shortcuts_input::layout_independent_key_pressed(
            ctx,
            Key::O,
            Modifiers::NONE,
        ) {
            self.project_dirty = true;
            self.status = "Out point marked".into();
        } else if crate::shortcuts_input::layout_independent_key_pressed(
            ctx,
            Key::M,
            Modifiers::NONE,
        ) {
            self.project_dirty = true;
            self.status = "Marker added at playhead".into();
        }
    }

    pub(super) fn draw_ui(&mut self, ui: &mut egui::Ui) {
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
        let t = self.current_tokens();
        if self.titlebar_sync_pending || self.startup_maximize_pending {
            if ui.ctx().cumulative_pass_nr() >= 2 {
                if self.titlebar_sync_pending {
                    self.titlebar_sync_pending = false;
                    self.sync_native_window_chrome(ui.ctx());
                }
                if self.startup_maximize_pending {
                    self.startup_maximize_pending = false;
                    ui.ctx()
                        .send_viewport_cmd(egui::ViewportCommand::Maximized(true));
                    ui.ctx().request_repaint();
                }
            } else {
                ui.ctx().request_repaint();
            }
        }
        self.render_custom_titlebar(ui);
        self.status_bar(ui);
        self.handle_studio_layout_shortcuts(ui.ctx());
        self.present_event_window(ui.ctx());
        self.present_command_palette(ui.ctx());
        self.present_quick_export(ui.ctx());
        self.present_preferences_dialog(ui.ctx());
        self.present_donate_dialog(ui.ctx());
        self.present_about_dialog(ui.ctx(), t);
        self.render_studio_dialog(ui.ctx(), t);
        self.render_ext_home_overlay(ui.ctx(), t);
        self.intercept_unsaved_close(ui.ctx());
        self.present_unsaved_exit_dialog(ui.ctx());
        self.handle_studio_panel_shortcuts(ui.ctx());
        if self.command_workspace.open {
            self.command_workspace_ui(ui);
            self.theme_sweep.paint(ui.ctx());
            return;
        }
        if self.projects.active {
            self.project_workspace(ui);
            self.theme_sweep.paint(ui.ctx());
            return;
        }
        if self.effects_ui.open {
            self.effects_workspace_ui(ui);
            self.theme_sweep.paint(ui.ctx());
            return;
        }
        if self.studio_mode == crate::studio_dock::StudioMode::Edit {
            egui::CentralPanel::default()
                .frame(egui::Frame::NONE.fill(t.app_bg))
                .show(ui, |ui| self.render_reference_edit_workspace(ui));
            if !self.folder.open {
                self.batch_window(ui.ctx());
            }
            self.folder_window(ui.ctx());
            self.theme_sweep.paint(ui.ctx());
            #[cfg(all(windows, target_arch = "x86_64"))]
            if self.native_startup_frame.is_some() {
                self.capture_native_startup_frame(ui.ctx());
            }
            return;
        }
        if self.studio_mode == crate::studio_dock::StudioMode::Export {
            let adv_id = ui.scope_id().with("nw-export-adv-tab");
            let mut adv = ui
                .ctx()
                .data(|d| d.get_temp::<bool>(adv_id))
                .unwrap_or(false);
            egui::Panel::top("nw-export-subtabs").show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.selectable_value(&mut adv, false, "Studio Presets");
                    ui.selectable_value(&mut adv, true, "Advanced FFmpeg Studio");
                });
            });
            ui.ctx().data_mut(|d| d.insert_temp(adv_id, adv));
            if adv {
                self.export_studio_ui(ui);
            } else {
                egui::CentralPanel::default()
                    .frame(
                        egui::Frame::NONE
                            .fill(t.app_bg)
                            .inner_margin(egui::Margin::same(10)),
                    )
                    .show(ui, |ui| {
                        let ctx = ui.ctx().clone();
                        self.render_ext_export_workspace(ui, &ctx, t);
                    });
            }
            if !self.folder.open {
                self.batch_window(ui.ctx());
            }
            self.folder_window(ui.ctx());
            self.theme_sweep.paint(ui.ctx());
            return;
        }
        let gap = t.gap as i8;
        egui::Panel::bottom("job-queue")
            .default_size(168.0)
            .resizable(true)
            .frame(theme::panel_frame(t, false).outer_margin(egui::Margin::symmetric(gap, gap)))
            .show(ui, |ui| self.jobs(ui));
        egui::Panel::left("media-panel")
            .default_size(268.0)
            .min_size(210.0)
            .resizable(true)
            .frame(theme::panel_frame(t, false).outer_margin(egui::Margin {
                left: gap,
                right: 0,
                top: gap,
                bottom: 0,
            }))
            .show(ui, |ui| self.catalog(ui));
        egui::Panel::right("plan-panel")
            .default_size(340.0)
            .min_size(260.0)
            .resizable(true)
            .frame(
                theme::panel_frame(t, self.plan.is_some()).outer_margin(egui::Margin {
                    left: 0,
                    right: gap,
                    top: gap,
                    bottom: 0,
                }),
            )
            .show(ui, |ui| self.plan_panel(ui));
        egui::CentralPanel::default()
            .frame(theme::panel_frame(t, true).outer_margin(egui::Margin {
                left: gap,
                right: gap,
                top: gap,
                bottom: 0,
            }))
            .show(ui, |ui| {
                egui::ScrollArea::vertical()
                    .id_salt("studio-central-scroll")
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        theme::section_header(
                            ui,
                            t,
                            self.studio_tool.title(),
                            self.studio_tool.summary(),
                        );
                        self.media_tool_rail(ui);
                        ui.add_space(10.0);
                        self.source_intake_card(ui, t);
                        ui.add_space(8.0);
                        if self.status == CLEANUP_TEXT_SHORTCUT_HINT && !self.waiting {
                            theme::status_pill(ui, t, CLEANUP_TEXT_SHORTCUT_HINT, theme::Tone::Info);
                            ui.add_space(4.0);
                        } else if self.waiting {
                            theme::status_pill(ui, t, "Working with local engine…", theme::Tone::Info);
                            ui.add_space(4.0);
                        } else if !self.status.is_empty() && self.status != "Ready" {
                            ui.label(egui::RichText::new(&self.status).color(t.text_dim));
                            ui.add_space(4.0);
                        }
                        if let Some(error) = &self.error {
                            theme::card_frame(t).show(ui, |ui| {
                                ui.horizontal_wrapped(|ui| {
                                    theme::status_pill(ui, t, "Error", theme::Tone::Danger);
                                    ui.colored_label(t.danger, error);
                                });
                            });
                            ui.add_space(6.0);
                        }
                        if !self.waiting
                            && let Some(pending) = &self.pending
                        {
                            let request = pending.request.clone();
                            let action = pending.action;
                            if theme::primary_button(
                                ui,
                                t,
                                true,
                                "Reconnect and retry request",
                            )
                            .clicked()
                            {
                                self.dispatch(request, action, ui.ctx());
                            }
                            ui.add_space(6.0);
                        }
                        match self.studio_tool {
                            studio_shell::MediaToolTab::StreamCleanup => {
                                if let Some(asset) = self.selected_asset() {
                                    theme::card_frame(t).show(ui, |ui| {
                                        self.cleanup(ui, &asset);
                                    });
                                } else {
                                    self.empty_media_card(ui, t);
                                }
                            }
                            studio_shell::MediaToolTab::ProbeAndReports => {
                                theme::card_frame(t).show(ui, |ui| {
                                    self.ale_panel(ui);
                                    if let Some(asset) = self.selected_asset() {
                                        self.observations_panel(ui, &asset);
                                        self.reference_panel(ui, &asset);
                                    } else {
                                        ui.label(
                                            egui::RichText::new(
                                                "Select a registered file to inspect stream observations or reference metrics.",
                                            )
                                            .color(t.text_dim),
                                        );
                                    }
                                    ui.add_space(6.0);
                                    egui::CollapsingHeader::new("Command details").show(ui, |ui| {
                                        if ui
                                            .add_enabled(
                                                !self.waiting && self.pending.is_none(),
                                                egui::Button::new("Inspect available operations"),
                                            )
                                            .clicked()
                                        {
                                            self.query("commands.list", json!({}), Action::Inspect, ui.ctx());
                                        }
                                        egui::ScrollArea::vertical().max_height(180.0).show(ui, |ui| {
                                            ui.add(
                                                egui::TextEdit::multiline(&mut self.inspect)
                                                    .code_editor()
                                                    .interactive(false)
                                                    .desired_width(f32::INFINITY),
                                            );
                                        });
                                    });
                                });
                            }
                            studio_shell::MediaToolTab::CutAndJoin => {
                                if let Some(asset) = self.selected_asset() {
                                    theme::card_frame(t).show(ui, |ui| {
                                        self.packet_cut_panel(ui, &asset);
                                        self.media_join_panel(ui, &asset);
                                        self.track_append_panel(ui, &asset);
                                    });
                                } else {
                                    self.empty_media_card(ui, t);
                                }
                            }
                            studio_shell::MediaToolTab::Audio => {
                                if let Some(asset) = self.selected_asset() {
                                    theme::card_frame(t).show(ui, |ui| {
                                        self.volume_panel(ui, &asset);
                                        self.normalize_panel(ui, &asset);
                                        self.audio_edit_panel(ui, &asset);
                                    });
                                } else {
                                    self.empty_media_card(ui, t);
                                }
                            }
                            studio_shell::MediaToolTab::VideoAndEncode => {
                                if let Some(asset) = self.selected_asset() {
                                    theme::card_frame(t).show(ui, |ui| {
                                        self.avc_export_panel(ui, &asset);
                                        self.video_retime_panel(ui, &asset);
                                        self.scenes_panel(ui, &asset);
                                    });
                                } else {
                                    self.empty_media_card(ui, t);
                                }
                            }
                            studio_shell::MediaToolTab::SubtitlesAndCovers => {
                                if let Some(asset) = self.selected_asset() {
                                    theme::card_frame(t).show(ui, |ui| {
                                        self.subtitle_burn_panel(ui, &asset);
                                        self.extraction_panel(ui, &asset);
                                    });
                                } else {
                                    self.empty_media_card(ui, t);
                                }
                            }
                            studio_shell::MediaToolTab::QuickTools => {
                                self.render_donor_tools_panel(ui);
                            }
                            studio_shell::MediaToolTab::System => {
                                self.gpu_panel(ui);
                                theme::card_frame(t).show(ui, |ui| {
                                    self.capability_panel(ui);
                                    self.config_import_panel(ui);
                                });
                            }
                        }
                    });
            });
        if !self.folder.open {
            self.batch_window(ui.ctx());
        }
        self.folder_window(ui.ctx());
        if cleanup_was_active {
            // Widgets can acquire text focus during this input pass.
            self.consume_cleanup_shortcuts(ui.ctx(), text_was_focused);
        }
        self.theme_sweep.paint(ui.ctx());
        #[cfg(all(windows, target_arch = "x86_64"))]
        if self.native_startup_frame.is_some() {
            self.capture_native_startup_frame(ui.ctx());
        }
    }
}
