//! Unsaved-changes confirmation modal intercepting window close and File -> Exit.
use super::{WizApp, theme};
use eframe::egui::{self, CornerRadius, FontFamily, Margin, RichText, Stroke};

impl WizApp {
    /// Returns true if the close event was intercepted and cancelled to show the confirmation prompt.
    pub(super) fn intercept_unsaved_close(&mut self, ctx: &egui::Context) -> bool {
        let close_req = ctx.input(|i| i.viewport().close_requested());
        if !close_req {
            return false;
        }
        if self.prefs.confirm_unsaved_exit
            && self.has_unsaved_changes()
            && !self.allow_close_confirmed
        {
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
            self.unsaved_exit_open = true;
            return true;
        }
        false
    }

    pub(super) fn request_exit(&mut self, ctx: &egui::Context) {
        if self.prefs.confirm_unsaved_exit
            && self.has_unsaved_changes()
            && !self.allow_close_confirmed
        {
            self.unsaved_exit_open = true;
        } else {
            self.allow_close_confirmed = true;
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
        }
    }

    pub(super) fn has_unsaved_changes(&self) -> bool {
        self.project_dirty || !self.patches.is_empty() || self.metadata.has_pending_edits()
    }

    pub(super) fn active_project_label(&self) -> String {
        if let Some(name) = self.projects.active_project_name()
            && !name.is_empty()
        {
            return name.to_owned();
        }
        "current project".to_owned()
    }

    pub(super) fn present_unsaved_exit_dialog(&mut self, ctx: &egui::Context) {
        if !self.unsaved_exit_open {
            return;
        }
        if ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape)) {
            self.unsaved_exit_open = false;
            return;
        }
        let t = self.current_tokens();
        let project_name = self.active_project_label();
        let mut keep_open = self.unsaved_exit_open;
        let mut save_and_close = false;
        let mut discard_and_close = false;
        let mut cancel = false;

        egui::Window::new("Unsaved changes")
            .open(&mut keep_open)
            .collapsible(false)
            .resizable(false)
            .fixed_size(egui::vec2(460.0, 170.0))
            .anchor(egui::Align2::CENTER_CENTER, egui::vec2(0.0, 0.0))
            .frame(
                egui::Frame::NONE
                    .fill(t.card_bg)
                    .stroke(Stroke::new(1.0, t.border))
                    .corner_radius(CornerRadius::same(t.radius_md))
                    .inner_margin(Margin::same(18)),
            )
            .show(ctx, |ui| {
                ui.label(
                    RichText::new(format!("Save changes to \"{project_name}\"?"))
                        .size(t.font_size + 2.5)
                        .family(FontFamily::Name("Bold".into()))
                        .color(t.text),
                );
                ui.add_space(6.0);
                ui.label(
                    RichText::new(
                        "Your recent edits have not been saved yet. Closing now discards them.",
                    )
                    .size(t.font_size - 0.5)
                    .color(t.text_dim),
                );
                ui.add_space(16.0);
                ui.horizontal(|ui| {
                    if ui
                        .button(RichText::new("Cancel").size(t.font_size - 0.5))
                        .clicked()
                    {
                        cancel = true;
                    }
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if theme::primary_button(ui, t, true, "Save and close").clicked() {
                            save_and_close = true;
                        }
                        if ui
                            .add(
                                egui::Button::new(
                                    RichText::new("Discard changes")
                                        .size(t.font_size - 0.5)
                                        .color(t.danger),
                                )
                                .fill(t.danger_bg)
                                .stroke(Stroke::new(1.0, t.danger))
                                .corner_radius(CornerRadius::same(t.radius_sm)),
                            )
                            .clicked()
                        {
                            discard_and_close = true;
                        }
                    });
                });
            });

        if cancel || !keep_open {
            self.unsaved_exit_open = false;
        } else if save_and_close {
            self.project_dirty = false;
            self.unsaved_exit_open = false;
            self.allow_close_confirmed = true;
            self.status = format!("Saved \"{project_name}\" before closing");
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
        } else if discard_and_close {
            self.unsaved_exit_open = false;
            self.allow_close_confirmed = true;
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
        }
    }
}
