//! Capture a bin label edit from the current authorized project view.
use super::*;

pub(super) fn accepted_name(request: &Request, result: &Value) -> Result<String, String> {
    let requested = identifier(&request.params, "bin_id")?;
    let reported = identifier(&result["created"], "bin_id")?;
    if reported != requested {
        return Err("Accepted rename does not match the selected bin".into());
    }
    text(&request.params, "name", 128)
}

impl WizApp {
    pub(super) fn bin_rename_control(&mut self, ui: &mut egui::Ui, group: &Group, ready: bool) {
        if group.view.bin.is_some() {
            ui.add_enabled_ui(ready, |ui| {
                ui.menu_button("Rename current bin", |ui| {
                    ui.add(
                        egui::TextEdit::singleline(&mut self.projects.forms.bin_rename)
                            .hint_text("New bin name")
                            .char_limit(128),
                    );
                    if ui.button("Rename bin").clicked()
                        && self.project_rename_current_bin(ui.ctx())
                    {
                        ui.close();
                    }
                });
            });
        }
    }

    pub(super) fn project_rename_current_bin(&mut self, ctx: &egui::Context) -> bool {
        if !self.project_ready() {
            return false;
        }
        let Some(bin) = self
            .projects
            .group
            .as_ref()
            .and_then(|group| group.view.bin.as_deref())
        else {
            return false;
        };
        let name = &self.projects.forms.bin_rename;
        if let Err(error) = nw_domain::projects::label(name) {
            self.error = Some(error.message);
            return false;
        }
        self.mutate_project(
            nw_domain::projects::BIN_UPDATE,
            json!({"bin_id":bin,"name":name}),
            ctx,
        );
        true
    }
}
