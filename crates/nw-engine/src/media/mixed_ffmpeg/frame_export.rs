//! Encode the normal mixed picture graph at sequence resolution.
use super::*;
use crate::media::preview::{ObservedPng, verify_rgba_png};
use nw_domain::{
    media::compile_mixed_picture, media_execution::exact, preview::MAX_INLINE_PNG_BYTES,
};

impl Engine {
    pub async fn export_mixed_picture_png(
        &self,
        capture: &MixedCapture,
        output_frame: u64,
        sources: &[BoundSource],
        assets: &[&Asset],
        staged: Vec<StagedMixedInput>,
        limits: MixedProcessLimits<'_>,
    ) -> Result<ObservedPng> {
        let started = Instant::now();
        let MixedProcessLimits {
            workspace,
            max_bytes,
            deadline,
            cancel,
        } = limits;
        let output_limit = max_bytes.min(MAX_INLINE_PNG_BYTES as u64) as usize;
        if output_limit == 0 {
            return Err(DomainError::new(
                "RESOURCE_LIMIT",
                "Still export requires a nonzero PNG byte budget",
            ));
        }
        let video = compile_mixed_picture(capture)?;
        let last = video
            .last()
            .ok_or_else(|| invalid("Still cadence has no picture span"))?;
        if output_frame >= exact(&last.start_frame)? + exact(&last.frame_count)? {
            return Err(invalid(
                "Still output frame is outside the captured picture span",
            ));
        }
        self.require_picture_effect_filters(
            picture_effects::required_capture_filters(capture),
            cancel.clone(),
        )
        .await?;
        validate_staged_inputs(sources, assets, &staged, &cancel).await?;
        let clocks = self
            .measure_picture_clocks(
                (capture, &video),
                sources,
                assets,
                &staged,
                || {
                    deadline
                        .checked_sub(started.elapsed())
                        .filter(|left| !left.is_zero())
                        .ok_or_else(|| {
                            DomainError::new(
                                "PROCESS_TIMEOUT",
                                "Still export exceeded its deadline",
                            )
                        })
                },
                &cancel,
            )
            .await?;
        let inputs = Inputs::new(capture, sources, assets)?;
        let mut chains = compose_picture_chains(capture, &video, &inputs, &clocks)?;
        chains.push(format!(
            "[outv]trim=start_frame={output_frame}:end_frame={},setpts=PTS-STARTPTS,sidedata=mode=delete[png]",
            output_frame + 1,
        ));
        let script = chains.join(";\n");
        clocks.check_variable_sidecar(&script)?;
        workspace.revalidate()?;
        let (sidecar, mut args) = composition_invocation(workspace, &staged, &script)?;
        let output = [
            "-map",
            "[png]",
            "-map_metadata",
            "-1",
            "-map_chapters",
            "-1",
            "-frames:v",
            "1",
            "-threads",
            "1",
            "-c:v",
            "png",
            "-pix_fmt",
            "rgba",
            "-f",
            "image2pipe",
            "pipe:1",
        ];
        let graph = serde_json::to_vec(&("NumeraWiz.SequencePngRgba8.v1", script, output))
            .map_err(|_| invalid("Still export graph identity is unavailable"))?;
        args.extend(output.map(str::to_owned));
        identities(self, cancel.clone()).await?;
        let ticket = self.process_budget.acquire(&cancel).await?;
        let Some(left) = deadline
            .checked_sub(started.elapsed())
            .filter(|left| !left.is_zero())
        else {
            return ticket.finish(Err(DomainError::new(
                "PROCESS_TIMEOUT",
                "Still export exceeded its deadline",
            )));
        };
        let result = process::run(
            Path::new(&self.ffmpeg.path),
            &args,
            left,
            output_limit,
            cancel.clone(),
        )
        .await;
        let encoded = match ticket.finish(result) {
            Ok(output) => output.stdout,
            Err(error) => {
                if uncertain(&error) {
                    retain_preview_inputs(sidecar, staged);
                }
                return Err(error);
            }
        };
        validate_staged_inputs(sources, assets, &staged, &cancel).await?;
        workspace.revalidate()?;
        identities(self, cancel.clone()).await?;
        verify_rgba_png(
            &encoded,
            capture.settings.width,
            capture.settings.height,
            &cancel,
        )?;
        Ok(ObservedPng {
            bytes: encoded,
            timing: None,
            graph_sha256: nw_domain::projects::hash(&graph),
        })
    }
}
