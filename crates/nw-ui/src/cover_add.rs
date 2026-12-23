use super::{Action, WizApp};
use eframe::egui;
use nw_domain::{
    cover_add::{COMMAND, Input, mp4_source_timescale},
    cover_edit::{self, RemoveInput, ReplaceInput},
    mux::StreamKind,
    records::Asset,
};
use serde_json::json;

impl WizApp {
    pub(super) fn cover_add_panel(&mut self, ui: &mut egui::Ui, asset: &Asset) {
        let trailing_cover = cover_edit::trailing_cover_index(asset);
        let matroska = matches!(asset.probe.format.as_str(), "matroska" | "matroska,webm");
        if matroska {
            if (trailing_cover.is_none()
                && asset
                    .probe
                    .streams
                    .iter()
                    .any(|stream| stream.attached_picture()))
                || !asset
                    .probe
                    .streams
                    .iter()
                    .any(|stream| stream.kind == StreamKind::Video)
            {
                return;
            }
        } else if trailing_cover.is_none() && mp4_source_timescale(asset).is_err() {
            return;
        }
        let heading = if trailing_cover.is_some() {
            "Edit cover"
        } else {
            "Add cover"
        };
        ui.collapsing(heading, |ui| {
            let idle = self.request_idle();
            let ready = idle && !self.output.trim().is_empty();
            if let Some(stream_index) = trailing_cover {
                ui.label(format!("Original cover stream {stream_index}"));
                if ui
                    .add_enabled(ready, egui::Button::new("Review cover removal"))
                    .clicked()
                {
                    self.changed();
                    self.query(
                        cover_edit::REMOVE,
                        json!(RemoveInput {
                            asset_id: asset.id.clone(),
                            stream_index,
                            output: self.output.clone(),
                        }),
                        Action::Plan(self.generation),
                        ui.ctx(),
                    );
                    return;
                }
            }
            let previous = self.cover_add_asset.clone();
            let selected = self
                .assets
                .iter()
                .find(|image| Some(&image.id) == previous.as_ref());
            ui.add_enabled_ui(idle, |ui| {
                egui::ComboBox::from_id_salt("add-cover-image")
                    .selected_text(selected.map_or("Select a registered PNG or JPEG", |image| {
                        image.display_name.as_str()
                    }))
                    .show_ui(ui, |ui| {
                        for item in self.assets.iter().filter(|item| item.id != asset.id) {
                            ui.selectable_value(
                                &mut self.cover_add_asset,
                                Some(item.id.clone()),
                                &item.display_name,
                            );
                        }
                    });
            });
            if self.cover_add_asset != previous {
                self.changed();
            }
            let action = if trailing_cover.is_some() {
                "Review cover replacement"
            } else {
                "Review cover addition"
            };
            if let Some(image_asset_id) = self.cover_add_asset.clone()
                && ui.add_enabled(ready, egui::Button::new(action)).clicked()
            {
                self.changed();
                let asset_id = asset.id.clone();
                let output = self.output.clone();
                let (command, input) = if let Some(stream_index) = trailing_cover {
                    (
                        cover_edit::REPLACE,
                        json!(ReplaceInput {
                            asset_id,
                            stream_index,
                            image_asset_id,
                            output
                        }),
                    )
                } else {
                    (
                        COMMAND,
                        json!(Input {
                            asset_id,
                            image_asset_id,
                            output
                        }),
                    )
                };
                self.query(command, input, Action::Plan(self.generation), ui.ctx());
            }
        });
    }
}
