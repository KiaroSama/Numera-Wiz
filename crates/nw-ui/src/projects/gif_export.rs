use super::*;
use eframe::egui;
use forms::ExactForm;
use nw_domain::{
    download::{InlineDocument, inline_document},
    gif_export::{COMMAND, Export, Input, Loop, MAX_ADDITIONAL_REPEATS, PalettePolicy, Settings},
    time::TimeRange,
};
use std::sync::Mutex;

type PendingSave = Arc<Mutex<Option<Result<String, String>>>>;

pub(super) struct GifExport {
    points: [ExactForm; 4],
    settings: Settings,
    document: Option<(Input, InlineDocument)>,
    pending: Option<PendingSave>,
    notice: Option<String>,
}

impl Default for GifExport {
    fn default() -> Self {
        Self {
            points: ["0", "1", "2", "3"].map(|seconds| ExactForm::new(seconds, "1")),
            settings: Settings {
                width: 160,
                fps: 10,
                palette_policy: PalettePolicy::FullFrame,
                loop_mode: Loop::Once,
                playback: Default::default(),
            },
            document: None,
            pending: None,
            notice: None,
        }
    }
}

impl GifExport {
    fn request(&self, group: &Group) -> Result<Input, String> {
        let sequence = group
            .view
            .sequence
            .as_ref()
            .ok_or("Open a sequence first")?;
        let [first_start, first_end, second_start, second_end] = &self.points;
        let input = Input {
            sequence_id: nw_domain::projects::EntityId::parse(sequence.clone())
                .map_err(|error| error.message)?,
            revision: nw_domain::projects::Revision::parse(&group.key.revision)
                .map_err(|error| error.message)?,
            keep_ranges: [
                TimeRange {
                    start: first_start.value()?,
                    end: first_end.value()?,
                },
                TimeRange {
                    start: second_start.value()?,
                    end: second_end.value()?,
                },
            ],
            settings: self.settings,
        };
        input.window().map_err(|error| error.message)?;
        Ok(input)
    }

    fn controls(&mut self, ui: &mut egui::Ui) {
        for (label, point) in ["First start", "First end", "Second start", "Second end"]
            .into_iter()
            .zip(&mut self.points)
        {
            ui.horizontal(|ui| {
                ui.label(label);
                ui.add(
                    egui::TextEdit::singleline(&mut point.num)
                        .char_limit(20)
                        .desired_width(64.0),
                );
                ui.label("/");
                ui.add(
                    egui::TextEdit::singleline(&mut point.den)
                        .char_limit(20)
                        .desired_width(56.0),
                );
            });
        }
        ui.horizontal(|ui| {
            ui.label("Width");
            ui.add(egui::DragValue::new(&mut self.settings.width).range(16..=320));
            ui.label("Frames per second");
            egui::ComboBox::from_id_salt("timeline-gif-rate")
                .selected_text(self.settings.fps.to_string())
                .show_ui(ui, |ui| {
                    for fps in [1, 2, 4, 5, 10, 20, 25] {
                        ui.selectable_value(&mut self.settings.fps, fps, fps.to_string());
                    }
                });
            ui.selectable_value(&mut self.settings.loop_mode, Loop::Once, "Play once");
            ui.selectable_value(&mut self.settings.loop_mode, Loop::Forever, "Loop forever");
        });
        ui.horizontal(|ui| {
            ui.checkbox(&mut self.settings.playback.boomerang, "Boomerang");
            ui.label("Additional repeats");
            ui.add(
                egui::DragValue::new(&mut self.settings.playback.repeat_count)
                    .range(0..=MAX_ADDITIONAL_REPEATS),
            );
        });
    }
}

impl WizApp {
    pub(super) fn project_gif_export_panel(
        &mut self,
        ui: &mut egui::Ui,
        group: &Group,
        idle: bool,
    ) {
        ui.collapsing("Export two timeline ranges as GIF", |ui| {
            self.projects.gif_export.controls(ui);
            let request = self.projects.gif_export.request(group);
            if let Err(message) = &request {
                ui.small(message);
            }
            if ui
                .add_enabled(
                    idle && request.is_ok(),
                    egui::Button::new("Prepare timeline GIF"),
                )
                .clicked()
                && let Ok(input) = &request
            {
                self.projects.gif_export.document = None;
                self.projects.gif_export.notice = None;
                self.query_with_project(
                    COMMAND,
                    serde_json::to_value(input).expect("GIF input has a fixed wire shape"),
                    Some(ProjectRef {
                        id: group.key.project.clone(),
                        expected_revision: None,
                    }),
                    self.project_action(Phase::GifExport),
                    ui.ctx(),
                );
            }
            let state = &mut self.projects.gif_export;
            if let Some(result) = state
                .pending
                .as_ref()
                .and_then(|pending| pending.lock().ok()?.take())
            {
                state.pending = None;
                state.notice = Some(match result {
                    Ok(path) => format!("Saved timeline GIF to {path}"),
                    Err(error) => error,
                });
            }
            if let Some((prepared, document)) = &state.document
                && request.as_ref().ok() == Some(prepared)
                && !self.projects.stale
                && ui
                    .add_enabled(state.pending.is_none(), egui::Button::new("Save GIF…"))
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

    pub(super) fn accept_project_gif_export(
        &mut self,
        request: &Request,
        result: Value,
    ) -> Result<(), String> {
        let current = self
            .projects
            .group
            .as_ref()
            .ok_or("Open a sequence first")?;
        let requested: Input =
            serde_json::from_value(request.params.clone()).map_err(|error| error.to_string())?;
        let export: Export =
            serde_json::from_value(result.clone()).map_err(|error| error.to_string())?;
        if self.projects.stale
            || export.receipt.project_id.as_str() != current.key.project
            || export.receipt.input != requested
            || self.projects.gif_export.request(current)? != requested
        {
            return Err(
                "The GIF export differs from the current revision, ranges or settings".into(),
            );
        }
        let document = inline_document(COMMAND, &result)
            .map_err(|error| error.message)?
            .ok_or("The owner returned no verified GIF")?;
        self.projects.gif_export.document = Some((requested, document));
        Ok(())
    }
}
