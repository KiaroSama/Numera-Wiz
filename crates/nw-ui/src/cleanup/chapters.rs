//! Display and copy verified chapter documents from the canonical owner queries.
use super::*;
use nw_domain::{
    chapters::{Inventory, MAX_TEXT_BYTES},
    commands::{self, Request},
    download::{InlineDocument, inline_document},
    time::TimeRange,
};
use serde_json::Value;

#[derive(Default)]
pub(crate) struct ChapterExchange {
    pub(crate) inventory: Option<Inventory>,
    pub(crate) document: Option<InlineDocument>,
    include_global_metadata: bool,
    ranges: String,
}

impl WizApp {
    pub(super) fn chapter_controls(&mut self, ui: &mut egui::Ui, asset: &Asset) {
        if asset.probe.chapters.as_array().is_none_or(Vec::is_empty) {
            return;
        }
        ui.collapsing("Chapters", |ui| {
            let idle = self.request_idle();
            if ui
                .add_enabled(idle, egui::Button::new("Read chapters"))
                .clicked()
            {
                self.chapter_exchange.inventory = None;
                self.query(
                    "chapters.inspect",
                    json!({"id":asset.id}),
                    Action::ChapterExchange,
                    ui.ctx(),
                );
            }
            if ui
                .add_enabled(
                    idle,
                    egui::Checkbox::new(
                        &mut self.chapter_exchange.include_global_metadata,
                        "Include container tags in export",
                    ),
                )
                .changed()
            {
                self.chapter_exchange.document = None;
            }
            if ui
                .add_enabled(idle, egui::Button::new("Prepare FFmetadata"))
                .clicked()
            {
                self.request_chapter_export(asset, None, ui.ctx());
            }
            ui.collapsing("Retime chapter document", |ui| {
                ui.label("Retained source ranges (JSON)");
                let ranges = &mut self.chapter_exchange.ranges;
                if ui
                    .add_enabled(
                        idle,
                        egui::TextEdit::multiline(ranges)
                            .desired_rows(3)
                            .char_limit(16_384),
                    )
                    .changed()
                {
                    self.chapter_exchange.document = None;
                }
                if ui
                    .add_enabled(
                        idle && !ranges.trim().is_empty(),
                        egui::Button::new("Prepare retimed FFmetadata"),
                    )
                    .clicked()
                {
                    match commands::decode_json(ranges.as_bytes())
                        .and_then(commands::parse::<Vec<TimeRange>>)
                    {
                        Ok(ranges) => self.request_chapter_export(asset, Some(ranges), ui.ctx()),
                        Err(error) => self.error = Some(error.message),
                    }
                }
            });
            if let Some(document) = &self.chapter_exchange.document
                && ui.button("Copy FFmetadata").clicked()
                && let Ok(text) = std::str::from_utf8(&document.bytes)
            {
                ui.ctx().copy_text(text.to_owned());
            }
            if ui
                .add_enabled(
                    idle && !self.output.trim().is_empty(),
                    egui::Button::new("Review chapter removal"),
                )
                .clicked()
            {
                self.query(
                    "chapters.remove",
                    json!({"asset_id":asset.id,"output":self.output}),
                    Action::Plan(self.generation),
                    ui.ctx(),
                );
            }
            if let Some(inventory) = &self.chapter_exchange.inventory {
                if inventory.chapters.is_empty() {
                    ui.label("No chapters in the registered source.");
                }
                egui::ScrollArea::vertical()
                    .id_salt("chapter-inventory")
                    .max_height(200.0)
                    .show(ui, |ui| {
                        for chapter in &inventory.chapters {
                            if let Some(title) = chapter.tags.get("title") {
                                ui.strong(title);
                            }
                            ui.label(format!(
                                "{}–{} ticks ({} / {} seconds per tick)",
                                chapter.start_ticks,
                                chapter.end_ticks,
                                chapter.time_base.numerator(),
                                chapter.time_base.denominator()
                            ));
                        }
                    });
            }
        });
    }

    fn request_chapter_export(
        &mut self,
        asset: &Asset,
        ranges: Option<Vec<TimeRange>>,
        ctx: &egui::Context,
    ) {
        self.chapter_exchange.document = None;
        let mut params = json!({"asset_id":asset.id,"include_global_metadata":self.chapter_exchange.include_global_metadata});
        if let Some(ranges) = ranges {
            params["keep_ranges"] = json!(ranges);
        }
        self.query("chapters.export", params, Action::ChapterExchange, ctx);
    }

    pub(crate) fn accept_chapter_exchange(
        &mut self,
        request: &Request,
        result: Value,
        receipt: Option<&str>,
    ) -> Result<(), String> {
        let asset = self
            .selected_asset()
            .ok_or("Chapter response has no selected source")?;
        let (asset_field, command) = match request.command.id.as_str() {
            "chapters.inspect" => ("id", "chapters.inspect"),
            "chapters.export" => ("asset_id", "chapters.export"),
            _ => return Err("Unrecognized chapter response".into()),
        };
        if receipt.is_some()
            || request.params[asset_field] != asset.id
            || result["asset_id"] != asset.id
            || result["source_sha256"] != asset.identity.sha256
        {
            return Err("Chapter response belongs to a different source or request".into());
        }
        if command == "chapters.inspect" {
            let inventory: Inventory = commands::parse(result).map_err(|error| error.message)?;
            self.chapter_exchange.inventory = Some(inventory);
        } else {
            let document = inline_document(command, &result)
                .map_err(|error| error.message)?
                .filter(|document| document.bytes.len() <= MAX_TEXT_BYTES)
                .ok_or("Owner chapter document exceeds the admitted bound")?;
            self.chapter_exchange.document = Some(document);
        }
        Ok(())
    }
}
