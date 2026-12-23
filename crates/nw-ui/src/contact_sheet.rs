use super::*;
use nw_domain::{
    contact_sheet::{COMMAND, Export, Input, Sample},
    download::{InlineDocument, inline_document},
};

type PendingSave = Arc<Mutex<Option<Result<String, String>>>>;

#[derive(Default)]
pub(super) struct Draft {
    stream_index: Option<u32>,
    sheet: Option<(Vec<Sample>, InlineDocument)>,
    pending: Option<PendingSave>,
    notice: Option<String>,
}

impl WizApp {
    pub(super) fn source_contact_sheet_panel(&mut self, ui: &mut egui::Ui, asset: &Asset) {
        let streams: Vec<_> = asset
            .probe
            .streams
            .iter()
            .filter_map(|stream| {
                let input = Input {
                    asset_id: asset.id.clone(),
                    stream_index: stream.index,
                };
                input.clock(asset).ok().map(|_| stream.index)
            })
            .collect();
        if streams.is_empty() {
            return;
        }
        let idle = self.request_idle();
        ui.collapsing("Source contact sheet", |ui| {
            let state = &mut self.contact_sheet;
            let previous = state.stream_index;
            egui::ComboBox::from_id_salt("contact-sheet-source-stream")
                .selected_text(previous.map_or_else(
                    || "Select a video stream".into(),
                    |index| format!("Stream {index}"),
                ))
                .show_ui(ui, |ui| {
                    for index in streams {
                        ui.selectable_value(
                            &mut state.stream_index,
                            Some(index),
                            format!("Stream {index}"),
                        );
                    }
                });
            if previous != state.stream_index {
                state.sheet = None;
                state.notice = None;
            }
            if let Some(result) = state
                .pending
                .as_ref()
                .and_then(|pending| pending.lock().ok()?.take())
            {
                state.pending = None;
                state.notice = Some(match result {
                    Ok(path) => format!("Saved contact sheet to {path}"),
                    Err(error) => error,
                });
            }
            if let Some(stream_index) = state.stream_index
                && ui
                    .add_enabled(
                        idle && state.pending.is_none(),
                        egui::Button::new("Prepare contact sheet"),
                    )
                    .clicked()
            {
                state.sheet = None;
                state.notice = None;
                let input = Input {
                    asset_id: asset.id.clone(),
                    stream_index,
                };
                self.query(COMMAND, json!(input), Action::ContactSheet, ui.ctx());
            }
            let state = &mut self.contact_sheet;
            if let Some((samples, document)) = &state.sheet {
                for sample in samples {
                    ui.small(format!(
                        "{}% · frame {} at {}/{} s",
                        sample.percentage,
                        sample.frame_index,
                        sample.observed_pts.numerator(),
                        sample.observed_pts.denominator()
                    ));
                }
                if ui
                    .add_enabled(
                        idle && state.pending.is_none(),
                        egui::Button::new("Save contact sheet…"),
                    )
                    .clicked()
                {
                    let slot = Arc::new(Mutex::new(None));
                    state.pending = Some(slot.clone());
                    let repaint = ui.ctx().clone();
                    self.client.save_inline_document(
                        document.clone(),
                        Box::new(move |result| {
                            if let Ok(mut pending) = slot.lock() {
                                *pending = Some(result);
                            }
                            repaint.request_repaint();
                        }),
                    );
                }
            }
            if let Some(notice) = &state.notice {
                ui.small(notice);
            }
        });
    }

    pub(super) fn accept_source_contact_sheet(
        &mut self,
        request: &Request,
        result: Value,
        receipt_id: Option<&str>,
    ) -> Result<(), String> {
        let asset = self
            .selected_asset()
            .ok_or("Select a registered source first")?;
        let input: Input =
            serde_json::from_value(request.params.clone()).map_err(|error| error.to_string())?;
        let sheet: Export =
            serde_json::from_value(result.clone()).map_err(|error| error.to_string())?;
        if receipt_id.is_some()
            || self.contact_sheet.stream_index != Some(input.stream_index)
            || sheet.selection != input
            || sheet.source_sha256 != asset.identity.sha256
            || sheet.clock != input.clock(&asset).map_err(|error| error.message)?
        {
            return Err(
                "The contact sheet response differs from the selected original stream".into(),
            );
        }
        let document = inline_document(COMMAND, &result)
            .map_err(|error| error.message)?
            .ok_or("The owner returned no verified contact sheet")?;
        self.contact_sheet.sheet = Some((sheet.samples, document));
        Ok(())
    }
}
