//! Inspect source packet and decoded-frame observations in either client.
use super::{Action, WizApp};
use eframe::egui;
use nw_domain::{
    mux::StreamKind,
    records::Asset,
    stream_observations::{Detail, Input, Kind, MAX_ROWS, Report},
    time::Rational,
};
use serde_json::{Value, json};

pub(super) struct ObservationUi {
    active: Option<Input>,
    report: Option<Report>,
    stream: Option<u32>,
    first: u32,
    limit: u32,
    kind: Kind,
}

impl Default for ObservationUi {
    fn default() -> Self {
        Self {
            active: None,
            report: None,
            stream: None,
            first: 0,
            limit: 16,
            kind: Kind::default(),
        }
    }
}

fn time(value: Option<Rational>) -> String {
    value.map_or_else(
        || "—".into(),
        |at| format!("{}/{} s", at.numerator(), at.denominator()),
    )
}

impl WizApp {
    pub(super) fn observations_panel(&mut self, ui: &mut egui::Ui, asset: &Asset) {
        ui.collapsing("Packets and decoded frames", |ui| {
            let idle = self.request_idle();
            let state = &mut self.observations;
            let mut changed = false;
            let mut scan = false;
            let allowed = |stream: &nw_domain::mux::Stream, kind| {
                !stream.attached_picture()
                    && stream.kind != StreamKind::Attachment
                    && (kind == Kind::Packets
                        || matches!(stream.kind, StreamKind::Video | StreamKind::Audio))
            };
            ui.add_enabled_ui(idle, |ui| {
                ui.horizontal_wrapped(|ui| {
                    changed |= ui
                        .radio_value(&mut state.kind, Kind::Packets, "Packets")
                        .changed();
                    changed |= ui
                        .radio_value(&mut state.kind, Kind::Frames, "Frames")
                        .changed();
                    let streams = asset
                        .probe
                        .streams
                        .iter()
                        .filter(|stream| allowed(stream, state.kind))
                        .collect::<Vec<_>>();
                    if !streams
                        .iter()
                        .any(|stream| Some(stream.index) == state.stream)
                    {
                        state.stream = streams.first().map(|stream| stream.index);
                    }
                    let Some(stream) = &mut state.stream else {
                        ui.label("No eligible stream");
                        return;
                    };
                    egui::ComboBox::from_id_salt("observation-stream")
                        .selected_text(format!("Stream {stream}"))
                        .show_ui(ui, |ui| {
                            for candidate in streams {
                                changed |= ui
                                    .selectable_value(
                                        stream,
                                        candidate.index,
                                        format!("{} · {}", candidate.index, candidate.codec),
                                    )
                                    .changed();
                            }
                        });
                    ui.label("First row");
                    changed |= ui.add(egui::DragValue::new(&mut state.first)).changed();
                    let rows_label = ui.label("Rows");
                    changed |= ui
                        .add(egui::DragValue::new(&mut state.limit).range(1..=MAX_ROWS))
                        .labelled_by(rows_label.id)
                        .changed();
                    scan = ui.button("Scan stream").clicked();
                });
            });
            if changed {
                state.report = None;
            }
            if scan {
                self.scan_stream_observations(asset, ui.ctx());
            }
            if let Some(report) = &self.observations.report {
                ui.label(format!("{} observed in the stream", report.observed));
                if report.rows.is_empty() {
                    ui.label("No rows at this position");
                }
                egui::ScrollArea::vertical()
                    .id_salt("observation-rows")
                    .max_height(220.0)
                    .show(ui, |ui| {
                        for row in &report.rows {
                            ui.horizontal_wrapped(|ui| {
                                ui.label(format!(
                                    "{} · PTS {} · DTS {} · duration {}",
                                    row.ordinal,
                                    time(row.pts),
                                    time(row.dts),
                                    time(row.duration),
                                ));
                                match &row.detail {
                                    Detail::Packet {
                                        bytes,
                                        flags,
                                        data_sha256,
                                    } => {
                                        ui.label(format!("{bytes} bytes · {flags}"))
                                            .on_hover_text(data_sha256.as_str());
                                    }
                                    Detail::Frame {
                                        key_frame,
                                        picture_type,
                                        width,
                                        height,
                                        samples_per_channel,
                                    } => {
                                        if *key_frame {
                                            ui.label("Key frame");
                                        }
                                        if let Some(kind) = picture_type {
                                            ui.label(kind.as_str());
                                        }
                                        if let (Some(width), Some(height)) = (width, height) {
                                            ui.label(format!("{width} × {height}"));
                                        }
                                        if let Some(samples) = samples_per_channel {
                                            ui.label(format!("{samples} samples per channel"));
                                        }
                                    }
                                }
                            });
                        }
                    });
            }
        });
    }

    fn scan_stream_observations(&mut self, asset: &Asset, ctx: &egui::Context) {
        let state = &mut self.observations;
        state.report = None;
        let Some(stream_index) = state.stream else {
            return;
        };
        let input = Input {
            asset_id: asset.id.clone(),
            stream_index,
            kind: state.kind,
            first: state.first,
            limit: state.limit,
        };
        if let Err(error) = input.window() {
            self.error = Some(format!("{}: {}", error.code, error.message));
            return;
        }
        state.active = Some(input.clone());
        self.query(
            "media.analyze.stream",
            json!(input),
            Action::StreamObservations,
            ctx,
        );
    }

    pub(super) fn accept_stream_observations(&mut self, result: Value) -> Result<(), String> {
        let report: Report = serde_json::from_value(result).map_err(|error| error.to_string())?;
        if self
            .selected_asset()
            .is_some_and(|asset| asset.identity.sha256 == report.source_sha256)
            && self.observations.active.as_ref() == Some(&report.selection)
        {
            self.observations.report = Some(report);
        }
        Ok(())
    }
}

#[cfg(test)]
pub(super) fn exercise_stream_rows(
    app: &mut WizApp,
    port: &crate::root_test_cases::Port,
    ctx: &egui::Context,
    asset: &Asset,
) {
    app.select_asset(asset, ctx);
    assert_eq!(app.observations.limit, 16);
    app.observations.stream = Some(0);
    app.observations.first = 1;
    for (limit, kind, returned_limit) in [
        (2, Kind::Packets, 2),
        (MAX_ROWS, Kind::Frames, MAX_ROWS - 1),
        (MAX_ROWS, Kind::Frames, MAX_ROWS),
    ] {
        app.observations.kind = kind;
        app.observations.limit = limit;
        app.scan_stream_observations(asset, ctx);
        let expected = Input {
            asset_id: asset.id.clone(),
            stream_index: 0,
            kind,
            first: 1,
            limit,
        };
        let returned = Input {
            limit: returned_limit,
            ..expected.clone()
        };
        let request = port.complete(json!({
            "selection": returned, "source_sha256": asset.identity.sha256,
            "ffprobe_sha256": "aa".repeat(32), "time_base": {"num": "1", "den": "1000"},
            "observed": "1", "rows": [],
        }));
        assert_eq!(request.command.id, "media.analyze.stream");
        assert_eq!(request.command.version, 1);
        assert_eq!(request.params, json!(expected));
        assert!(request.project.is_none());
        assert!(request.replay_scope.is_none());
        assert!(request.idempotency_key.is_none());
        app.receive(ctx);
        assert_eq!(
            app.observations
                .report
                .as_ref()
                .map(|report| &report.selection),
            (returned_limit == limit).then_some(&expected),
        );
    }
    for limit in [0, MAX_ROWS + 1] {
        app.observations.limit = limit;
        app.scan_stream_observations(asset, ctx);
        assert!(app.request_idle());
        assert!(
            app.error
                .as_deref()
                .is_some_and(|error| error.starts_with("INVALID_RANGE"))
        );
    }
    app.error = None;
}
