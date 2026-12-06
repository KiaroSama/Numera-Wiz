//! Prepare and save authenticated media inventory without rendering it in the editor.
use super::*;
use nw_domain::{
    download::{InlineDocument, inline_document_for_request},
    reports::registered_inventory::{COMMAND, Format, Input},
};
use std::sync::{Arc, Mutex};

type SaveResult = Arc<Mutex<Option<Result<String, String>>>>;

struct PendingSave {
    asset_id: String,
    source_sha256: String,
    result: SaveResult,
}

#[derive(Default)]
pub(crate) struct InventoryReport {
    format: Format,
    document: Option<InlineDocument>,
    pending_save: Option<PendingSave>,
    notice: Option<String>,
}

impl InventoryReport {
    pub(crate) fn reset_source(&mut self) {
        self.format = Format::default();
        self.document = None;
        self.notice = None;
    }

    #[cfg(test)]
    pub(crate) fn prepared_sha256(&self) -> Option<&str> {
        self.document
            .as_ref()
            .map(|document| document.sha256.as_str())
    }

    pub(crate) fn save_notice(&self) -> Option<&str> {
        self.notice.as_deref()
    }
}

impl WizApp {
    pub(crate) fn receive_inventory_save(&mut self) {
        let Some(pending) = self.inventory_report.pending_save.as_ref() else {
            return;
        };
        let Some(saved) = pending
            .result
            .lock()
            .ok()
            .and_then(|mut result| result.take())
        else {
            return;
        };
        let current = self.selected_asset().is_some_and(|asset| {
            asset.id == pending.asset_id && asset.identity.sha256 == pending.source_sha256
        });
        self.inventory_report.pending_save = None;
        if current {
            self.inventory_report.notice = Some(match saved {
                Ok(destination) => format!("Saved verified file to {destination}"),
                Err(error) => error,
            });
        }
    }

    pub(super) fn inventory_report_panel(&mut self, ui: &mut egui::Ui, asset: &Asset) {
        ui.collapsing("Media inventory report", |ui| {
            let idle = self.request_idle() && self.inventory_report.pending_save.is_none();
            let mut format = self.inventory_report.format;
            ui.add_enabled_ui(idle, |ui| {
                egui::ComboBox::from_id_salt("media-inventory-format")
                    .selected_text(label(format))
                    .show_ui(ui, |ui| {
                        for choice in [Format::Html, Format::Text, Format::Json] {
                            ui.selectable_value(&mut format, choice, label(choice));
                        }
                    });
            });
            self.set_inventory_format(format);

            let label = label(format);
            if ui
                .add_enabled(idle, egui::Button::new(format!("Prepare {label}")))
                .clicked()
            {
                self.prepare_inventory_report(asset, ui.ctx());
            }
            if self.inventory_report.document.is_some()
                && ui
                    .add_enabled(idle, egui::Button::new(format!("Save {label}")))
                    .clicked()
            {
                self.save_inventory_report(ui.ctx());
            }
        });
        if let Some(notice) = self.inventory_report.save_notice() {
            ui.label(notice);
        }
    }

    pub(crate) fn set_inventory_format(&mut self, format: Format) {
        if self.inventory_report.format != format {
            self.inventory_report.format = format;
            self.inventory_report.document = None;
            self.inventory_report.notice = None;
        }
    }

    pub(crate) fn prepare_inventory_report(&mut self, asset: &Asset, ctx: &egui::Context) {
        self.inventory_report.document = None;
        self.inventory_report.notice = None;
        self.query(
            COMMAND,
            json!(Input {
                asset_id: asset.id.clone(),
                format: self.inventory_report.format,
            }),
            Action::InventoryReport,
            ctx,
        );
    }

    pub(crate) fn save_inventory_report(&mut self, ctx: &egui::Context) {
        if !self.request_idle() || self.inventory_report.pending_save.is_some() {
            return;
        }
        let (Some(asset), Some(document)) = (
            self.selected_asset(),
            self.inventory_report.document.clone(),
        ) else {
            return;
        };
        let slot = Arc::new(Mutex::new(None));
        self.inventory_report.pending_save = Some(PendingSave {
            asset_id: asset.id.clone(),
            source_sha256: asset.identity.sha256.clone(),
            result: slot.clone(),
        });
        self.inventory_report.notice = None;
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

    pub(crate) fn accept_inventory_report(
        &mut self,
        request: &nw_domain::commands::Request,
        result: serde_json::Value,
        receipt: Option<&str>,
    ) -> Result<(), String> {
        let asset = self
            .selected_asset()
            .ok_or("Media report has no selected asset")?;
        let input: Input =
            serde_json::from_value(request.params.clone()).map_err(|error| error.to_string())?;
        if receipt.is_some()
            || request.command.id != COMMAND
            || input.asset_id != asset.id
            || input.format != self.inventory_report.format
            || result["asset_id"] != asset.id
            || result["source_sha256"] != asset.identity.sha256
        {
            return Err("Media report belongs to a different source or request".into());
        }
        self.inventory_report.document = Some(
            inline_document_for_request(request, &result)
                .map_err(|error| error.message)?
                .ok_or("Owner did not return a media inventory document")?,
        );
        Ok(())
    }
}

fn label(format: Format) -> &'static str {
    match format {
        Format::Html => "HTML",
        Format::Text => "Text",
        Format::Json => "JSON",
    }
}
