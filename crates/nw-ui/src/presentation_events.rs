//! Shared recent-activity view for the native and browser command clients.
use super::*;
use nw_domain::{commands, events};

const DEFAULT_LIMIT: usize = 64;

#[derive(Default)]
pub(super) struct EventWindow {
    pub(super) open: bool,
    outcome: Option<events::Outcome>,
    prefix: String,
    limit: Option<usize>,
    page: Option<events::Page>,
    cleared: Option<usize>,
}

impl EventWindow {
    fn filter(&self) -> events::Filter {
        events::Filter {
            outcome: self.outcome,
            command_prefix: (!self.prefix.is_empty()).then(|| self.prefix.clone()),
        }
    }
}

impl WizApp {
    pub(super) fn present_event_window(&mut self, ctx: &egui::Context) {
        if !self.event_window.open {
            return;
        }
        let ready = self.request_idle();
        let mut open = true;
        let mut refresh = false;
        let mut clear = None;
        let error = self.error.as_deref();
        let state = &mut self.event_window;
        egui::Window::new("Events")
            .open(&mut open)
            .order(egui::Order::Foreground)
            .collapsible(false)
            .default_width(520.0)
            .show(ctx, |ui| {
                ui.add_enabled_ui(ready, |ui| {
                    let before = state.filter();
                    ui.horizontal(|ui| {
                        for (outcome, label) in [
                            (None, "All outcomes"),
                            (Some(events::Outcome::Completed), "Completed"),
                            (Some(events::Outcome::Failed), "Failed"),
                        ] {
                            ui.selectable_value(&mut state.outcome, outcome, label);
                        }
                    });
                    ui.add(
                        egui::TextEdit::singleline(&mut state.prefix)
                            .hint_text("Command prefix")
                            .char_limit(64),
                    );
                    let limit_changed = ui
                        .horizontal(|ui| {
                            ui.label("Maximum entries");
                            ui.add(
                                egui::DragValue::new(state.limit.get_or_insert(DEFAULT_LIMIT))
                                    .range(1..=events::MAX_PAGE),
                            )
                            .changed()
                        })
                        .inner;
                    if before != state.filter() || limit_changed {
                        state.page = None;
                        state.cleared = None;
                    }
                    ui.horizontal(|ui| {
                        refresh = ui.button("Refresh events").clicked();
                        if let Some(page) =
                            state.page.as_ref().filter(|page| !page.entries.is_empty())
                            && ui.button("Clear matching events").clicked()
                        {
                            clear = Some(events::ClearInput {
                                owner_epoch: page.owner_epoch.clone(),
                                through: page.through,
                                filter: page.filter.clone(),
                            });
                        }
                    });
                });
                if let Some(count) = state.cleared {
                    ui.label(format!("Cleared {count} events from this view"));
                }
                if let Some(error) = error {
                    ui.label(error);
                }
                if let Some(page) = &state.page {
                    if page.entries.is_empty() {
                        ui.label("No matching events");
                    }
                    egui::ScrollArea::vertical()
                        .max_height(360.0)
                        .show(ui, |ui| {
                            egui::Grid::new("recent-command-events")
                                .striped(true)
                                .show(ui, |ui| {
                                    for row in &page.entries {
                                        ui.label(row.sequence.to_string());
                                        ui.monospace(&row.command);
                                        ui.label(&row.code);
                                        ui.end_row();
                                    }
                                });
                        });
                }
            });
        state.open = open;
        if !open {
            return;
        }
        if refresh {
            let filter = state.filter();
            let limit = state.limit.unwrap_or(DEFAULT_LIMIT);
            match filter.validate() {
                Ok(()) => self.query(
                    events::LIST,
                    json!(events::ListInput { filter, limit }),
                    Action::PresentationEvents,
                    ctx,
                ),
                Err(error) => self.error = Some(error.to_string()),
            }
        } else if let Some(input) = clear {
            self.query(events::CLEAR, json!(input), Action::PresentationEvents, ctx);
        }
    }

    pub(super) fn accept_presentation_events(
        &mut self,
        result: Value,
        request: &Request,
    ) -> Result<(), String> {
        let invalid = || "Event result differs from the captured request".to_owned();
        match request.command.id.as_str() {
            events::LIST => {
                let captured: events::ListInput =
                    commands::parse(request.params.clone()).map_err(|error| error.to_string())?;
                let page: events::Page =
                    commands::parse(result).map_err(|error| error.to_string())?;
                nw_domain::projects::validate_id(&page.owner_epoch)
                    .map_err(|error| error.message)?;
                if page.filter != captured.filter
                    || page.entries.len() > captured.limit
                    || page.entries.first().map_or(0, |row| row.sequence.0) != page.through.0
                    || page
                        .entries
                        .windows(2)
                        .any(|rows| rows[0].sequence <= rows[1].sequence)
                    || page.entries.iter().any(|row| !page.filter.matches(row))
                {
                    return Err(invalid());
                }
                self.event_window.page = Some(page);
                self.event_window.cleared = None;
            }
            events::CLEAR => {
                let captured: events::ClearInput =
                    commands::parse(request.params.clone()).map_err(|error| error.to_string())?;
                let result: events::Cleared =
                    commands::parse(result).map_err(|error| error.to_string())?;
                if captured.through != result.through {
                    return Err(invalid());
                }
                self.event_window.page = None;
                self.event_window.cleared = Some(result.cleared);
            }
            _ => return Err(invalid()),
        }
        Ok(())
    }
}
