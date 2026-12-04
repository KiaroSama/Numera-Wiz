//! Measure a held linear mix and remeasure an independently rendered proposed gain.
use super::*;
use crate::media::volume::audio_statistics;
use compiler_graph::compose_audio_chains;
use nw_domain::{
    audio_analysis::Decibels,
    projects::mix_peak::{Input, MAX_ORIGINALS, Prediction, Review, SAMPLE_RATE, gain_for},
};

const ASTATS: &str = "astats@numera_mix_peak=metadata=0:reset=0:measure_perchannel=none:measure_overall=Peak_level+RMS_level+Number_of_samples";

fn deadline_exceeded() -> DomainError {
    DomainError::new(
        "PROCESS_TIMEOUT",
        "Mix peak review exceeded its complete deadline",
    )
}

impl Engine {
    pub async fn review_mix_peak(
        &self,
        capture: &MixedCapture,
        sources: &[BoundSource],
        assets: &[&Asset],
        mut staged: Vec<StagedMixedInput>,
        input: &Input,
        limits: MixedProcessLimits<'_>,
    ) -> Result<Review> {
        input.validate()?;
        if capture.project_revision != input.revision
            || capture.sequence_id != input.sequence_id
            || capture.range != input.range
            || capture.settings.sample_rate != SAMPLE_RATE
            || !matches!(capture.settings.audio_layout, AudioLayout::Stereo)
            || assets.len() > MAX_ORIGINALS
        {
            return Err(invalid(
                "Mix peak admission requires its exact 48 kHz stereo capture",
            ));
        }
        let MixedProcessLimits {
            workspace,
            deadline,
            cancel,
            ..
        } = limits;
        let started = Instant::now();
        let remaining = || {
            deadline
                .checked_sub(started.elapsed())
                .filter(|left| !left.is_zero())
                .ok_or_else(deadline_exceeded)
        };
        let graph = compile_mixed_graph(capture)?;
        let samples = nw_domain::media_execution::exact(&graph.output_samples)?;
        let available = listing(self, "-filters", Listing::Filters, cancel.clone()).await?;
        if !available.contains("astats") || !available.contains("volume") {
            return Err(DomainError::new(
                "COMPONENT_UNAVAILABLE",
                "Mix peak review requires astats and volume",
            ));
        }
        validate_staged_inputs(sources, assets, &staged, &cancel).await?;
        let indices = Inputs::new(capture, sources, assets)?;
        let end = format!("aformat=sample_fmts=flt,asetpts=N/SR/TB,{ASTATS}[outa]");
        let (baseline, extents) = compose_audio_chains(capture, &graph, &indices, &end)?;
        self.verify_mixed_extents(&staged, extents, remaining, &cancel)
            .await?;
        let peak = self
            .sample_peak(
                baseline,
                &mut staged,
                workspace,
                samples,
                remaining,
                &cancel,
            )
            .await?;
        let prediction = if let Some(gain) = gain_for(input.target_centidbfs, &peak)? {
            let gain_abs = gain.unsigned_abs();
            let sign = if gain < 0 { "-" } else { "" };
            let end = format!(
                "volume={sign}{}.{:02}dB:precision=float,aformat=sample_fmts=s16,{end}",
                gain_abs / 100,
                gain_abs % 100
            );
            let (adjusted, _) = compose_audio_chains(capture, &graph, &indices, &end)?;
            let measured_peak = self
                .sample_peak(
                    adjusted,
                    &mut staged,
                    workspace,
                    samples,
                    remaining,
                    &cancel,
                )
                .await?;
            Some(Prediction {
                gain_centidb: gain,
                measured_peak,
            })
        } else {
            None
        };
        validate_staged_inputs(sources, assets, &staged, &cancel).await?;
        workspace.revalidate()?;
        identities(self, cancel).await?;
        remaining()?;
        Ok(Review {
            project_id: capture.project_id.clone(),
            sequence_id: capture.sequence_id.clone(),
            revision: capture.project_revision,
            range: capture.range,
            target_centidbfs: input.target_centidbfs,
            sample_rate: SAMPLE_RATE,
            samples_per_channel: samples,
            original_peak: peak,
            prediction,
        })
    }

    async fn sample_peak(
        &self,
        chains: Vec<String>,
        staged: &mut Vec<StagedMixedInput>,
        workspace: &DirectoryStamp,
        samples: u64,
        remaining: impl Fn() -> Result<Duration>,
        cancel: &CancellationToken,
    ) -> Result<Decibels> {
        let script = chains.join(";\n");
        if script.len() > nw_domain::media::MAX_PLAN_BYTES {
            return Err(projects::limit("Mixed peak graph exceeds its byte budget"));
        }
        let (sidecar, mut args) = composition_invocation(workspace, staged, &script)?;
        let verbosity = args
            .get_mut(3)
            .filter(|value| value.as_str() == "error")
            .ok_or_else(|| invalid("Mix peak composition logger is unavailable"))?;
        *verbosity = "info".into();
        args.extend(
            [
                "-nostats",
                "-map",
                "[outa]",
                "-c:a",
                "pcm_s16le",
                "-f",
                "null",
                "-",
            ]
            .map(str::to_owned),
        );
        workspace.revalidate()?;
        identities(self, cancel.clone()).await?;
        let ticket = tokio::time::timeout(remaining()?, self.process_budget.acquire(cancel))
            .await
            .map_err(|_| deadline_exceeded())??;
        let deadline = match remaining() {
            Ok(left) => left,
            Err(error) => return ticket.finish(Err(error)),
        };
        let result = process::run_with_output_limits(
            Path::new(&self.ffmpeg.path),
            &args,
            deadline,
            64,
            16 * 1024,
            cancel.clone(),
        )
        .await;
        let output = match ticket.finish(result) {
            Ok(output) => output,
            Err(error) => {
                if uncertain(&error) {
                    retain_preview_inputs(sidecar, std::mem::take(staged));
                }
                return Err(error);
            }
        };
        match audio_statistics(&output.stderr_tail, "[astats@numera_mix_peak @ 0x") {
            Some((peak, _, observed)) if observed == samples => Ok(peak),
            _ => Err(DomainError::new(
                "MEASUREMENT_UNAVAILABLE",
                "Mix peak output does not match the captured sample count",
            )),
        }
    }
}
