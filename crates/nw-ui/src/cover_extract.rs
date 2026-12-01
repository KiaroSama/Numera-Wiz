use super::*;
use nw_domain::{
    cover_extract::{COMMAND, Export, ImageFormat, Input},
    download::{InlineDocument, inline_document},
};

type PendingSave = Arc<Mutex<Option<Result<String, String>>>>;

#[derive(Default)]
pub(super) struct Draft {
    stream_index: Option<u32>,
    document: Option<InlineDocument>,
    pending: Option<PendingSave>,
    notice: Option<String>,
}

impl WizApp {
    pub(super) fn cover_extract_panel(&mut self, ui: &mut egui::Ui, asset: &Asset) {
        let covers: Vec<_> = asset
            .probe
            .streams
            .iter()
            .filter_map(|stream| {
                ImageFormat::for_extraction(&asset.probe.format, stream)
                    .map(|format| (stream.index, format))
            })
            .collect();
        if covers.is_empty() {
            return;
        }
        let idle = self.request_idle();
        ui.collapsing("Attached cover", |ui| {
            let state = &mut self.cover_extract;
            let previous = state.stream_index;
            egui::ComboBox::from_id_salt("attached-cover-stream")
                .selected_text(previous.map_or_else(
                    || "Select a cover stream".into(),
                    |index| format!("Stream {index}"),
                ))
                .show_ui(ui, |ui| {
                    for (index, format) in covers {
                        let label = match format {
                            ImageFormat::Png => "PNG",
                            ImageFormat::Jpeg => "JPEG",
                        };
                        ui.selectable_value(
                            &mut state.stream_index,
                            Some(index),
                            format!("Stream {index} · {label}"),
                        );
                    }
                });
            if previous != state.stream_index {
                state.document = None;
                state.notice = None;
            }
            if let Some(result) = state
                .pending
                .as_ref()
                .and_then(|pending| pending.lock().ok()?.take())
            {
                state.pending = None;
                state.notice = Some(match result {
                    Ok(path) => format!("Saved original cover to {path}"),
                    Err(error) => error,
                });
            }
            if let Some(stream_index) = state.stream_index
                && ui
                    .add_enabled(
                        idle && state.pending.is_none(),
                        egui::Button::new("Prepare cover image"),
                    )
                    .clicked()
            {
                state.document = None;
                state.notice = None;
                let input = Input {
                    asset_id: asset.id.clone(),
                    stream_index,
                };
                self.query(COMMAND, json!(input), Action::CoverExtract, ui.ctx());
            }
            let state = &mut self.cover_extract;
            if let Some(document) = &state.document
                && ui
                    .add_enabled(
                        idle && state.pending.is_none(),
                        egui::Button::new("Save original cover…"),
                    )
                    .clicked()
            {
                let pending = Arc::new(Mutex::new(None));
                state.pending = Some(pending.clone());
                let repaint = ui.ctx().clone();
                self.client.save_inline_document(
                    document.clone(),
                    Box::new(move |result| {
                        if let Ok(mut slot) = pending.lock() {
                            *slot = Some(result);
                        }
                        repaint.request_repaint();
                    }),
                );
            }
            if let Some(notice) = &state.notice {
                ui.small(notice);
            }
        });
    }

    pub(super) fn accept_asset_cover(
        &mut self,
        request: &Request,
        result: Value,
        receipt_id: Option<&str>,
    ) -> Result<(), String> {
        let asset = self
            .selected_asset()
            .ok_or("Select a registered source first")?;
        let requested: Input =
            serde_json::from_value(request.params.clone()).map_err(|error| error.to_string())?;
        let captured: Export =
            serde_json::from_value(result.clone()).map_err(|error| error.to_string())?;
        if receipt_id.is_some()
            || self.cover_extract.stream_index != Some(requested.stream_index)
            || captured.selection != requested
            || captured.format != requested.format(&asset).map_err(|error| error.message)?
            || captured.source_sha256 != asset.identity.sha256
        {
            return Err("The cover response differs from the selected original stream".into());
        }
        self.cover_extract.document =
            inline_document(COMMAND, &result).map_err(|error| error.message)?;
        Ok(())
    }
}
