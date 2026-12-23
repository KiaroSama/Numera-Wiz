//! Review one captured program mix range in the shared project editor.
use super::*;
use nw_domain::{
    audio_analysis::Decibels,
    projects::{
        EntityId,
        mix_peak::{COMMAND, Input, Review, SAMPLE_RATE, gain_for},
    },
};

pub(super) struct Draft {
    target_centidbfs: i16,
    pub(super) review: Option<Review>,
}

impl Default for Draft {
    fn default() -> Self {
        Self {
            target_centidbfs: -602,
            review: None,
        }
    }
}

fn dbfs(peak: &Decibels) -> String {
    match peak {
        Decibels::Silence => "Silence".into(),
        Decibels::Finite { micro_db } => format!("{:.4} dBFS", *micro_db as f64 / 1_000_000.0),
    }
}

impl WizApp {
    pub(super) fn project_mix_peak_controls(
        &mut self,
        ui: &mut egui::Ui,
        group: &Group,
        sequence: &str,
    ) {
        ui.collapsing("Mix peak review", |ui| {
            ui.horizontal_wrapped(|ui| {
                ui.label("Target (hundredths of a dBFS)");
                ui.add(
                    egui::DragValue::new(&mut self.projects.mix_peak.target_centidbfs)
                        .range(-4800..=-100),
                );
            });
            let input = EntityId::parse(sequence).and_then(|sequence_id| {
                let input = Input {
                    sequence_id,
                    revision: Revision::parse(&group.key.revision)?,
                    range: group.view.range,
                    target_centidbfs: self.projects.mix_peak.target_centidbfs,
                };
                input.validate()?;
                Ok(input)
            });
            if let Err(error) = &input {
                ui.small(&error.message);
            }
            if ui
                .add_enabled(
                    self.project_ready() && input.is_ok(),
                    egui::Button::new("Measure mix peak"),
                )
                .clicked()
                && let Ok(input) = input
            {
                self.submit_mix_peak(group, &input, ui.ctx());
            }
            if let Some(review) = self.projects.mix_peak.review.as_ref().filter(|review| {
                review.project_id.as_str() == group.key.project
                    && review.sequence_id.as_str() == sequence
                    && review.revision.to_string() == group.key.revision
                    && review.range == group.view.range
                    && review.target_centidbfs == self.projects.mix_peak.target_centidbfs
            }) {
                ui.label(format!("Measured peak · {}", dbfs(&review.original_peak)));
                if let Some(prediction) = &review.prediction {
                    ui.label(format!(
                        "Proposed gain · {:+.2} dB",
                        f64::from(prediction.gain_centidb) / 100.0
                    ));
                    ui.label(format!(
                        "Remeasured peak · {}",
                        dbfs(&prediction.measured_peak)
                    ));
                }
            }
        });
    }

    pub(super) fn submit_mix_peak(&mut self, group: &Group, input: &Input, ctx: &egui::Context) {
        self.projects.mix_peak.review = None;
        self.query_with_project(
            COMMAND,
            json!(input),
            Some(ProjectRef {
                id: group.key.project.clone(),
                expected_revision: None,
            }),
            self.project_action(Phase::MixPeak),
            ctx,
        );
    }

    pub(super) fn accept_mix_peak(
        &mut self,
        result: Value,
        request: &Request,
        receipt: Option<&str>,
    ) -> Result<(), String> {
        let review: Review = serde_json::from_value(result).map_err(|e| e.to_string())?;
        let input: Input =
            serde_json::from_value(request.params.clone()).map_err(|e| e.to_string())?;
        let group = self
            .projects
            .group
            .as_ref()
            .ok_or("No displayed mix peak sequence")?;
        let span = input
            .range
            .end
            .checked_sub(input.range.start)
            .map_err(|e| e.message)?;
        let grid = Rational::new(i64::from(SAMPLE_RATE), 1).map_err(|e| e.message)?;
        let samples = nw_domain::projects::grid_tick(span, grid).map_err(|e| e.message)?;
        let gain =
            gain_for(input.target_centidbfs, &review.original_peak).map_err(|e| e.message)?;
        if receipt.is_some()
            || request.command.id != COMMAND
            || request
                .project
                .as_ref()
                .is_none_or(|project| project.id != group.key.project)
            || review.project_id.as_str() != group.key.project
            || group.view.sequence.as_deref() != Some(review.sequence_id.as_str())
            || review.sequence_id != input.sequence_id
            || review.revision != input.revision
            || review.revision.to_string() != group.key.revision
            || review.range != input.range
            || review.target_centidbfs != input.target_centidbfs
            || review.sample_rate != SAMPLE_RATE
            || review.samples_per_channel != samples
            || review
                .prediction
                .as_ref()
                .map(|prediction| prediction.gain_centidb)
                != gain
        {
            return Err("Mix peak review differs from the captured sequence or gain".into());
        }
        self.projects.mix_peak.review = Some(review);
        Ok(())
    }
}
