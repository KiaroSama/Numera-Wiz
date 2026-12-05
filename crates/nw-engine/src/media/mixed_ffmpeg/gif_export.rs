use super::*;
use nw_domain::{
    gif_export::{Input, Loop, MAX_INLINE_BYTES, MAX_INTERMEDIATE_BYTES, TimedPicture},
    media::compile_mixed_picture,
};

mod artifacts;
mod verify;
use artifacts::{GifStages, retain};
use verify::verify_gif;

const PALETTE_FILTER: &str = "palettegen=stats_mode=full:reserve_transparent=0";
const ENCODE_FILTER: &str =
    "[0:v:0][1:v:0]paletteuse=dither=bayer:bayer_scale=5:diff_mode=rectangle[gif]";

pub struct ObservedGif {
    pub bytes: Vec<u8>,
    pub graph_sha256: String,
    pub edited_source_sha256: String,
    pub palette_sha256: String,
}

fn gif_time_left(started: Instant, deadline: Duration) -> Result<Duration> {
    deadline
        .checked_sub(started.elapsed())
        .filter(|left| !left.is_zero())
        .ok_or_else(|| {
            DomainError::new(
                "PROCESS_TIMEOUT",
                "GIF export exceeded its total processing deadline",
            )
        })
}

fn adapter(capture: &MixedCapture, request: &Input, timed: TimedPicture) -> String {
    let [(first_start, first_end), (second_start, second_end)] = timed.keep_ticks;
    let rate = capture.settings.frame_rate;
    let mut graph = format!(
        "[outv]select='between(n,{first_start},{})+between(n,{second_start},{})',settb={}/{},setpts=N,fps={}:round=near,scale={}:{},setsar=1,format=bgra",
        first_end - 1,
        second_end - 1,
        rate.denominator(),
        rate.numerator(),
        request.settings.fps,
        timed.width,
        timed.height,
    );
    let playback = request.settings.playback;
    if playback.boomerang {
        // Reverse only the already scaled interior, leaving one copy of each turn frame.
        graph.push_str(&format!(
            ",split=2[forward][reverse_in];\n[reverse_in]trim=start_frame=1:end_frame={},reverse,setpts=PTS-STARTPTS[backward];\n[forward][backward]concat=n=2:v=1:a=0",
            timed.selected_frames - 1,
        ));
    }
    if playback.repeat_count > 0 {
        graph.push_str(&format!(
            ",loop=loop={}:size={}:start=0",
            playback.repeat_count, timed.cycle_frames,
        ));
    }
    graph.push_str(&format!(
        ",settb=1/100,setpts=N*{},split=2[edit][hist];\n[hist]{PALETTE_FILTER}[palette]",
        timed.delay_centiseconds,
    ));
    graph
}

impl Engine {
    pub async fn export_mixed_gif(
        &self,
        capture: &MixedCapture,
        request: &Input,
        sources: &[BoundSource],
        assets: &[&Asset],
        staged: Vec<StagedMixedInput>,
        limits: MixedProcessLimits<'_>,
    ) -> Result<ObservedGif> {
        let started = Instant::now();
        let MixedProcessLimits {
            workspace,
            max_bytes,
            deadline,
            cancel,
        } = limits;
        let output_limit = max_bytes.min(MAX_INLINE_BYTES as u64) as usize;
        if output_limit == 0
            || capture.range != request.window()?
            || capture.sequence_id != request.sequence_id
            || capture.project_revision != request.revision
            || capture
                .tracks
                .iter()
                .any(|track| track.kind != nw_domain::projects::TrackKind::Video)
        {
            return Err(invalid(
                "GIF export requires its exact retained picture capture and a nonzero byte budget",
            ));
        }
        let timed = request.resolve(&capture.settings)?;
        let video = compile_mixed_picture(capture)?;
        let available = listing(self, "-filters", Listing::Filters, cancel.clone()).await?;
        if MIXED_FILTERS.iter().any(|name| !available.contains(*name))
            || ["select", "split", "palettegen", "paletteuse"]
                .iter()
                .any(|name| !available.contains(*name))
            || (request.settings.playback.boomerang && !available.contains("reverse"))
            || (request.settings.playback.repeat_count > 0 && !available.contains("loop"))
        {
            return Err(DomainError::new(
                "COMPONENT_UNAVAILABLE",
                "Selected FFmpeg lacks required GIF composition filters",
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
                || gif_time_left(started, deadline),
                &cancel,
            )
            .await?;
        let inputs = Inputs::new(capture, sources, assets)?;
        let mut chains = compose_picture_chains(capture, &video, &inputs, &clocks)?;
        chains.push(adapter(capture, request, timed));
        let script = chains.join(";\n");
        workspace.revalidate()?;
        let files = GifStages::new(workspace)?;
        let (sidecar, mut args) = composition_invocation(workspace, &staged, &script)?;
        files.append_generation(&mut args)?;
        identities(self, cancel.clone()).await?;
        let time_left = gif_time_left(started, deadline)?;
        let ticket = self.process_budget.acquire(&cancel).await?;
        let prepared = process::run(
            Path::new(&self.ffmpeg.path),
            &args,
            time_left,
            4096,
            cancel.clone(),
        )
        .await;
        if let Err(error) = ticket.finish(prepared) {
            if uncertain(&error) {
                retain_preview_inputs(sidecar, staged);
                files.retain();
            }
            return Err(error);
        }
        let artifacts = files.capture(&cancel).await?;
        let mut argv = artifacts.verified_inputs(workspace, &cancel).await?;
        argv.extend(
            [
                "-filter_complex_threads",
                "1",
                "-filter_complex",
                ENCODE_FILTER,
                "-map",
                "[gif]",
                "-map_metadata",
                "-1",
                "-map_chapters",
                "-1",
                "-c:v",
                "gif",
                "-threads:v",
                "1",
                "-fps_mode",
                "passthrough",
                "-enc_time_base:v",
                "1/100",
                "-loop",
                match request.settings.loop_mode {
                    Loop::Once => "-1",
                    Loop::Forever => "0",
                },
                "-final_delay",
            ]
            .map(str::to_owned),
        );
        argv.extend([
            timed.delay_centiseconds.to_string(),
            "-f".into(),
            "gif".into(),
            "pipe:1".into(),
        ]);
        let time_left = gif_time_left(started, deadline)?;
        let ticket = self.process_budget.acquire(&cancel).await?;
        let result = process::run(
            Path::new(&self.ffmpeg.path),
            &argv,
            time_left,
            output_limit,
            cancel.clone(),
        )
        .await;
        let bytes = match ticket.finish(result) {
            Ok(output) => output.stdout,
            Err(error) => {
                if uncertain(&error) {
                    retain(artifacts.into_files());
                }
                return Err(error);
            }
        };
        verify_gif(
            self,
            &bytes,
            timed,
            request.settings.loop_mode,
            gif_time_left(started, deadline)?,
            &cancel,
        )
        .await?;
        let hashes = artifacts.verified_hashes(&cancel).await?;
        validate_staged_inputs(sources, assets, &staged, &cancel).await?;
        workspace.revalidate()?;
        identities(self, cancel).await?;
        gif_time_left(started, deadline)?;
        let identity = serde_json::to_vec(&(
            "NumeraWiz.EditedTwoRangeGif.v1",
            script,
            request.settings,
            ENCODE_FILTER,
        ))
        .map_err(|_| invalid("GIF graph identity is unavailable"))?;
        Ok(ObservedGif {
            bytes,
            graph_sha256: nw_domain::projects::hash(&identity),
            edited_source_sha256: hashes[0].clone(),
            palette_sha256: hashes[1].clone(),
        })
    }
}
