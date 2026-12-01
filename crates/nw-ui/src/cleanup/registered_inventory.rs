//! Prepare and save authenticated HTML inventory without rendering it in the editor.
use super::*;
use nw_domain::{
    download::{InlineDocument, inline_document},
    reports::registered_inventory::COMMAND,
};
use std::sync::{Arc, Mutex};

type SaveResult = Arc<Mutex<Option<Result<String, String>>>>;

#[derive(Default)]
pub(crate) struct InventoryReport {
    document: Option<InlineDocument>,
    pending_save: Option<SaveResult>,
    notice: Option<String>,
}

impl WizApp {
    pub(super) fn inventory_report_panel(&mut self, ui: &mut egui::Ui, asset: &Asset) {
        let saved = self
            .inventory_report
            .pending_save
            .as_ref()
            .and_then(|slot| slot.lock().ok()?.take());
        if let Some(saved) = saved {
            self.inventory_report.pending_save = None;
            self.inventory_report.notice = Some(match saved {
                Ok(destination) => format!("Saved verified file to {destination}"),
                Err(error) => error,
            });
        }

        ui.collapsing("Media inventory report", |ui| {
            let idle = self.request_idle() && self.inventory_report.pending_save.is_none();
            if ui
                .add_enabled(idle, egui::Button::new("Prepare HTML"))
                .clicked()
            {
                self.inventory_report.document = None;
                self.inventory_report.notice = None;
                self.query(
                    COMMAND,
                    json!({"asset_id":asset.id}),
                    Action::InventoryReport,
                    ui.ctx(),
                );
            }
            if let Some(document) = &self.inventory_report.document
                && ui
                    .add_enabled(idle, egui::Button::new("Save HTML"))
                    .clicked()
            {
                let slot = Arc::new(Mutex::new(None));
                self.inventory_report.pending_save = Some(slot.clone());
                self.inventory_report.notice = None;
                let ctx = ui.ctx().clone();
                self.client.save_inline_document(
                    document.clone(),
                    Box::new(move |result| {
                        if let Ok(mut saved) = slot.lock() {
                            *saved = Some(result);
                        }
                        ctx.request_repaint();
                    }),
                );
            }
            if let Some(notice) = &self.inventory_report.notice {
                ui.label(notice);
            }
        });
    }

    pub(crate) fn accept_inventory_report(
        &mut self,
        request: &nw_domain::commands::Request,
        result: serde_json::Value,
        receipt: Option<&str>,
    ) -> Result<(), String> {
        let asset = self
            .selected_asset()
            .ok_or("Media report has no selected asset")?;
        if receipt.is_some()
            || request.command.id != COMMAND
            || request.params["asset_id"] != asset.id
            || result["asset_id"] != asset.id
            || result["source_sha256"] != asset.identity.sha256
        {
            return Err("Media report belongs to a different source or request".into());
        }
        self.inventory_report.document = Some(
            inline_document(COMMAND, &result)
                .map_err(|error| error.message)?
                .ok_or("Owner did not return an HTML report")?,
        );
        Ok(())
    }
}
