//! Prepare, copy and save the selected registered asset's verified ALE document.
use super::{Action, WizApp};
use eframe::egui;
use nw_domain::{
    commands::Request,
    download::{InlineDocument, inline_document},
    interchange::ale::{Export, Rate},
};
use serde_json::{Value, json};
use std::sync::{Arc, Mutex};

const COMMAND: &str = "interchange.ale.export";
type SaveResult = Arc<Mutex<Option<Result<String, String>>>>;

#[derive(Default)]
pub(super) struct AleExport {
    rate: Rate,
    document: Option<InlineDocument>,
    pending_save: Option<SaveResult>,
    notice: Option<String>,
}

impl AleExport {
    pub(super) fn clear_document(&mut self) {
        self.document = None;
        self.notice = None;
    }

    pub(super) fn set_rate(&mut self, rate: Rate) {
        if self.rate != rate {
            self.rate = rate;
            self.clear_document();
        }
    }

    pub(super) fn copy_text(&self) -> Option<&str> {
        std::str::from_utf8(&self.document.as_ref()?.bytes).ok()
    }

    pub(super) fn notice(&self) -> Option<&str> {
        self.notice.as_deref()
    }
}

impl WizApp {
    pub(super) fn prepare_ale(&mut self, ctx: &egui::Context) {
        if !self.request_idle() || self.ale_export.pending_save.is_some() {
            return;
        }
        let Some(asset) = self.selected_asset() else {
            return;
        };
        self.ale_export.clear_document();
        self.query(
            COMMAND,
            json!({"asset_ids":[asset.id],"frame_rate":self.ale_export.rate}),
            Action::AleDocument,
            ctx,
        );
    }

    pub(super) fn accept_ale(
        &mut self,
        request: &Request,
        result: Value,
        receipt: Option<&str>,
    ) -> Result<(), String> {
        let asset = self.selected_asset().ok_or("ALE has no selected asset")?;
        let export: Export = serde_json::from_value(result.clone()).map_err(|e| e.to_string())?;
        if receipt.is_some()
            || request.command.id != COMMAND
            || request.params["asset_ids"] != json!([asset.id])
            || request.params["frame_rate"] != json!(self.ale_export.rate)
            || export.asset_ids.as_slice() != [asset.id.as_str()]
            || export.frame_rate != self.ale_export.rate
        {
            return Err("ALE document belongs to a different asset or log FPS".into());
        }
        self.ale_export.document = Some(
            inline_document(COMMAND, &result)
                .map_err(|error| error.message)?
                .ok_or("Owner did not return a verified ALE document")?,
        );
        self.status = "Avid Log Exchange document is ready.".into();
        Ok(())
    }

    pub(super) fn save_ale(&mut self, ctx: &egui::Context) {
        if !self.request_idle() || self.ale_export.pending_save.is_some() {
            return;
        }
        let Some(document) = self.ale_export.document.clone() else {
            return;
        };
        let slot = Arc::new(Mutex::new(None));
        self.ale_export.pending_save = Some(slot.clone());
        self.ale_export.notice = None;
        let ctx = ctx.clone();
        self.client.save_inline_document(
            document,
            Box::new(move |result| {
                if let Ok(mut saved) = slot.lock() {
                    *saved = Some(result);
                }
                ctx.request_repaint();
            }),
        );
    }

    pub(super) fn receive_ale_save(&mut self) {
        let saved = self
            .ale_export
            .pending_save
            .as_ref()
            .and_then(|slot| slot.lock().ok()?.take());
        if let Some(saved) = saved {
            self.ale_export.pending_save = None;
            self.ale_export.notice = Some(match saved {
                Ok(destination) => format!("Saved ALE to {destination}"),
                Err(error) => error,
            });
        }
    }

    pub(super) fn ale_panel(&mut self, ui: &mut egui::Ui) {
        self.receive_ale_save();
        egui::CollapsingHeader::new("Avid Log Exchange").show(ui, |ui| {
            let idle = self.request_idle() && self.ale_export.pending_save.is_none();
            ui.horizontal(|ui| {
                ui.label("Log FPS");
                let mut rate = self.ale_export.rate;
                egui::ComboBox::from_id_salt("ale-log-fps")
                    .selected_text(rate.label())
                    .show_ui(ui, |ui| {
                        for candidate in Rate::ALL {
                            ui.selectable_value(&mut rate, candidate, candidate.label());
                        }
                    });
                self.ale_export.set_rate(rate);
                if ui
                    .add_enabled(idle, egui::Button::new("Prepare ALE"))
                    .clicked()
                {
                    self.prepare_ale(ui.ctx());
                }
                if let Some(text) = self.ale_export.copy_text() {
                    if ui
                        .add_enabled(idle, egui::Button::new("Copy ALE"))
                        .clicked()
                    {
                        ui.ctx().copy_text(text.to_owned());
                    }
                    if ui
                        .add_enabled(idle, egui::Button::new("Save ALE"))
                        .clicked()
                    {
                        self.save_ale(ui.ctx());
                    }
                }
            });
            if let Some(notice) = self.ale_export.notice() {
                ui.label(notice);
            }
        });
    }
}
