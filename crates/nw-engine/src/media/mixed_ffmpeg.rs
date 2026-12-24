//! Closed FFmpeg composition for reviewed picture and mixed PCM windows.
pub(super) mod caption_mux;
mod compiler_graph;
mod frame_export;
mod gif_export;
mod held_preview;
mod interval_clock;
mod mix_peak;
mod stage_clock;
mod verification;
mod windowed_stage;
use super::video_cadence::{
    SampleWindow as PictureWindow, VideoCadence, WindowCadence, WindowTiming,
    activation_expression, is_uncovered_sample,
};
use super::{
    BrowserSegment, Listing,
    browser_preview::{append_browser_audio, append_browser_output},
    identities, listing,
    normalized_pair::presentation::NativePreviewProfile,
    picture_effects,
};
use crate::{
    Engine, Observer, OutputDestination, PublicationStaging, VerifiedOutput, admission, blocking,
    publish_output,
};
use compiler_graph::{Inputs, compose_filtergraph, compose_picture_chains, mixed_filtergraph};
pub use gif_export::ObservedGif;
use nw_domain::{
    DomainError, Result,
    media::{
        AudioLayout, BoundSource, CapturedOccurrence, MediaPlanV2, MixedCapture, MixedGraph,
        MixedTools, OccurrenceSource, compile_mixed_graph,
    },
    mux::StreamKind,
    preview::ProgramPreviewResolution,
    projects,
    records::{Asset, FileIdentity, NativeObjectIdentity},
    time::Rational,
};
use nw_platform::{
    files::{self, DirectoryStamp, SourceStamp},
    process::{self, AsyncChunkSink, StreamLimits},
};
use sha2::{Digest, Sha256};
use stage_clock::StageClock;
use std::{
    collections::BTreeMap,
    io::{Seek, Write},
    path::Path,
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};
use tokio_util::sync::CancellationToken;

pub const MIXED_FILTERS: &[&str] = &[
    "adelay",
    "aformat",
    "amix",
    "anullsrc",
    "aresample",
    "asetpts",
    "atrim",
    "color",
    "concat",
    "format",
    "fps",
    "pad",
    "scale",
    "setpts",
    "setsar",
    "settb",
    "trim",
];

pub struct StagedMixedInput {
    stage: tempfile::NamedTempFile,
    original: SourceStamp,
    source_identity: FileIdentity,
    source_probe_sha256: String,
    identity: FileIdentity,
    asset_id: String,
    stream_indices: Vec<u32>,
    clock: StageClock,
    window: Option<windowed_stage::WindowScope>,
}

impl StagedMixedInput {
    pub fn path(&self) -> &Path {
        self.stage.path()
    }

    pub async fn revalidate(&self, cancel: &CancellationToken) -> Result<()> {
        self.original.revalidate()?;
        let path = self.stage.path().to_owned();
        let file = self.stage.as_file().try_clone().map_err(files::io_error)?;
        let identity = self.identity.clone();
        let cancel = cancel.clone();
        blocking(move || {
            let stamp = SourceStamp::capture_open_resolved(&path, file)?;
            let limit = nw_domain::media_execution::exact(&identity.bytes)?;
            if stamp.identity_with_limit(&cancel, limit)? != identity {
                return Err(DomainError::new(
                    "SOURCE_CHANGED",
                    "Normalized source differs from its retained bytes",
                ));
            }
            Ok(())
        })
        .await?;
        self.original.revalidate()
    }

    pub fn retain(self) -> Result<()> {
        self.stage
            .keep()
            .map_err(|problem| files::io_error(problem.error))?;
        Ok(())
    }
}

pub struct VerifiedMixedCandidate {
    file: tempfile::NamedTempFile,
    identity: FileIdentity,
    proof: MixedSignalProof,
}

pub struct MixedSignalProof {
    pub video_frames: u64,
    pub audio_samples: u64,
    pub video_sha256: String,
    pub pcm_sha256: String,
    pub captions: Option<(usize, String)>,
}

impl VerifiedMixedCandidate {
    pub fn proof(&self) -> &MixedSignalProof {
        &self.proof
    }
}

pub struct MixedProcessLimits<'a> {
    pub workspace: &'a DirectoryStamp,
    pub max_bytes: u64,
    pub deadline: Duration,
    pub cancel: CancellationToken,
}

pub struct NativePreviewOutput<'a> {
    pub profile: NativePreviewProfile,
    pub sink: Box<dyn AsyncChunkSink>,
    pub limits: MixedProcessLimits<'a>,
}

pub struct MixedPublishRequest<'a> {
    pub candidate: VerifiedMixedCandidate,
    pub originals: Vec<StagedMixedInput>,
    pub output: &'a Path,
    pub parent: &'a NativeObjectIdentity,
    pub job_id: &'a str,
    pub cancel: CancellationToken,
    pub observer: Observer,
}

struct AudioExtent {
    input: usize,
    index: usize,
    channels: u64,
    samples: u64,
    sample_rate: u32,
    stream_start: Rational,
}

struct MixedFiltergraph {
    script: String,
    audio_extents: Vec<AudioExtent>,
}

fn invalid(message: &'static str) -> DomainError {
    DomainError::new("INVALID_PLAN", message)
}

fn source_probe_sha256(asset: &Asset) -> Result<String> {
    let encoded =
        serde_json::to_vec(&asset.probe).map_err(|_| invalid("Cannot encode original probe"))?;
    Ok(nw_domain::projects::hash(&encoded))
}

fn uncertain(error: &DomainError) -> bool {
    matches!(
        error.code.as_str(),
        "TREE_TERMINATION_UNCERTAIN"
            | "PROCESS_WAIT_FAILED"
            | "PROCESS_CAPTURE_FAILED"
            | "PROCESS_LAUNCH_FAILED"
    )
}

fn retain_candidate_on_error<T>(
    result: Result<T>,
    candidate: tempfile::NamedTempFile,
) -> Result<(T, tempfile::NamedTempFile)> {
    match result {
        Ok(proof) => Ok((proof, candidate)),
        Err(error) => {
            if uncertain(&error) && candidate.keep().is_err() {
                tracing::error!(
                    "Could not retain the mixed render candidate after uncertain process settlement"
                );
            }
            Err(error)
        }
    }
}

fn retain_preview_inputs(sidecar: tempfile::NamedTempFile, staged: Vec<StagedMixedInput>) {
    if sidecar.keep().is_err() {
        tracing::error!("Could not retain the preview composition graph for process settlement");
    }
    for input in staged {
        if input.retain().is_err() {
            tracing::error!("Could not retain a preview composition input for process settlement");
        }
    }
}

#[derive(Default)]
struct PictureClocks {
    whole: BTreeMap<(usize, usize), VideoCadence>,
    windows: BTreeMap<usize, WindowCadence>,
}

impl PictureClocks {
    fn check_variable_sidecar(&self, script: &str) -> Result<()> {
        if script.len() > nw_domain::media::MAX_PLAN_BYTES
            && self
                .windows
                .values()
                .any(|clock| matches!(&clock.timing, WindowTiming::Variable { .. }))
        {
            return Err(DomainError::new(
                "RESOURCE_LIMIT",
                "Mixed filtergraph exceeds the reviewed media budget",
            ));
        }
        Ok(())
    }
}

impl Engine {
    async fn measure_picture_clocks(
        &self,
        picture: (&MixedCapture, &[nw_domain::media::VideoSpan]),
        sources: &[BoundSource],
        assets: &[&Asset],
        staged: &[StagedMixedInput],
        remaining: impl Fn() -> Result<Duration>,
        cancel: &CancellationToken,
    ) -> Result<PictureClocks> {
        let requests = compiler_graph::picture_clock_requests(picture, sources, assets)?;
        let mut optional_budget = Duration::from_secs(3);
        let mut clocks = PictureClocks::default();
        for (input, (asset, stage)) in assets.iter().zip(staged).enumerate() {
            for (ordinal, stream) in sources
                .iter()
                .filter(|stream| stream.asset_id == asset.id)
                .enumerate()
            {
                if let Some(scope) = &stage.window {
                    let observed = self
                        .picture_window_cadences(
                            (asset, stream),
                            (stage, ordinal),
                            &[(0, scope.samples)],
                            &remaining,
                            cancel,
                        )
                        .await?;
                    clocks.windows.extend(observed);
                    continue;
                }
                let key = (input, ordinal);
                let mut fallback = false;
                if let Some(windows) = requests.windows.get(&key) {
                    let required = requests.fallback_to_whole.contains(&key);
                    let budget = clock_probe_budget(remaining()?, required, optional_budget);
                    if required || budget >= Duration::from_secs(1) {
                        let started = Instant::now();
                        let observed = self
                            .picture_window_cadences(
                                (asset, stream),
                                (stage, ordinal),
                                windows,
                                &|| clock_probe_time(started, budget),
                                cancel,
                            )
                            .await;
                        if !required {
                            optional_budget = optional_budget.saturating_sub(started.elapsed());
                        }
                        match observed {
                            Ok(window_cadences) => clocks.windows.extend(window_cadences),
                            Err(error)
                                if required
                                    && error.code == "UNSUPPORTED_SOURCE_CLOCK"
                                    && !is_uncovered_sample(&error) =>
                            {
                                fallback = true;
                            }
                            Err(error) if !required && optional_clock_unavailable(&error) => {
                                identities(self, cancel.clone()).await?;
                                stage.revalidate(cancel).await?;
                            }
                            Err(error) => return Err(error),
                        }
                    }
                }
                let whole = requests.whole.get(&key).copied();
                if !fallback && whole.is_none() {
                    continue;
                }
                let required = fallback || whole.unwrap_or(false);
                let probe_budget = clock_probe_budget(remaining()?, required, optional_budget);
                if !required && probe_budget < Duration::from_secs(1) {
                    continue;
                }
                let started = Instant::now();
                let time = || clock_probe_time(started, probe_budget);
                let observed = async {
                    let path = Path::new(&asset.identity.path);
                    let original =
                        SourceStamp::capture_open_resolved(path, stage.original.try_clone_file()?)?;
                    let (cadence, _) = self
                        .original_video_cadence(
                            asset,
                            original,
                            stream.stream_index,
                            stream.time_base,
                            time()?,
                            cancel,
                        )
                        .await?;
                    let carrier = SourceStamp::capture_open_resolved(
                        stage.path(),
                        stage.stage.as_file().try_clone().map_err(files::io_error)?,
                    )?;
                    let mut file = carrier.try_clone_file()?;
                    file.rewind().map_err(files::io_error)?;
                    let measured = self
                        .measure_video_clock(
                            admission::Input {
                                file,
                                demuxer: "nut",
                            },
                            &carrier,
                            u32::try_from(ordinal)
                                .map_err(|_| invalid("Invalid staged video ordinal"))?,
                            time()?,
                            cancel,
                        )
                        .await?;
                    Ok::<_, DomainError>((cadence, measured))
                }
                .await;
                if !required {
                    optional_budget = optional_budget.saturating_sub(started.elapsed());
                }
                let (cadence, measured) = match observed {
                    Ok(measured) => measured,
                    Err(error) if !required && optional_clock_unavailable(&error) => {
                        identities(self, cancel.clone()).await?;
                        stage.revalidate(cancel).await?;
                        continue;
                    }
                    Err(error) => return Err(error),
                };
                cadence.verify_carrier(measured, stage.clock.offset_seconds().unwrap_or(0))?;
                clocks.whole.insert(key, cadence);
            }
        }
        Ok(clocks)
    }
}

fn clock_probe_budget(remaining: Duration, required: bool, optional_budget: Duration) -> Duration {
    if required {
        remaining
    } else {
        remaining
            .saturating_sub(Duration::from_secs(4))
            .min(optional_budget)
    }
}

fn clock_probe_time(started: Instant, budget: Duration) -> Result<Duration> {
    budget
        .checked_sub(started.elapsed())
        .filter(|left| !left.is_zero())
        .ok_or_else(|| {
            DomainError::new(
                "PROCESS_TIMEOUT",
                "Picture clock observation exceeded its admission deadline",
            )
        })
}

fn optional_clock_unavailable(error: &DomainError) -> bool {
    // Incomplete observation preserves the existing integral route. A proved
    // gap or endpoint is a source result, and custody failures still propagate.
    !is_uncovered_sample(error)
        && matches!(
            error.code.as_str(),
            "UNSUPPORTED_SOURCE_CLOCK" | "PROCESS_TIMEOUT" | "INVALID_PROBE"
        )
}

async fn validate_staged_inputs(
    sources: &[BoundSource],
    assets: &[&Asset],
    staged: &[StagedMixedInput],
    cancel: &CancellationToken,
) -> Result<()> {
    validate_staged_inputs_for(sources, assets, staged, None, cancel).await
}

async fn validate_staged_inputs_for(
    sources: &[BoundSource],
    assets: &[&Asset],
    staged: &[StagedMixedInput],
    export: Option<(&MediaPlanV2, &DirectoryStamp)>,
    cancel: &CancellationToken,
) -> Result<()> {
    if assets.len() != staged.len() {
        return Err(invalid(
            "Mixed original set differs from admitted staged inputs",
        ));
    }
    for (asset, stage) in assets.iter().zip(staged) {
        if let Some(scope) = &stage.window {
            let (plan, workspace) =
                export.ok_or_else(|| invalid("Windowed input requires its reviewed export"))?;
            plan.validate_hash()?;
            if scope.plan_id != plan.id
                || scope.plan_hash != plan.hash
                || stage.path().parent() != Some(workspace.path())
            {
                return Err(invalid(
                    "Windowed input differs from its reviewed export or workspace",
                ));
            }
        }
        let streams = sources.iter().filter(|stream| stream.asset_id == asset.id);
        if stage.source_identity != asset.identity
            || stage.source_probe_sha256 != source_probe_sha256(asset)?
            || streams.clone().any(|stream| {
                stream.content_sha256 != stage.source_identity.sha256
                    || stream.probe_sha256 != stage.source_probe_sha256
            })
        {
            return Err(DomainError::new(
                "SOURCE_CHANGED",
                "Normalized picture belongs to a different registered source or probe",
            ));
        }
        if asset.id != stage.asset_id
            || stage.clock != StageClock::choose(streams.clone())?
            || !streams
                .map(|stream| stream.stream_index)
                .eq(stage.stream_indices.iter().copied())
        {
            return Err(invalid(
                "Normalized stream order differs from the reviewed physical inputs",
            ));
        }
        stage.revalidate(cancel).await?;
    }
    Ok(())
}

fn composition_invocation(
    workspace: &DirectoryStamp,
    staged: &[StagedMixedInput],
    script: &str,
) -> Result<(tempfile::NamedTempFile, Vec<String>)> {
    let mut graph = tempfile::Builder::new()
        .prefix(".numera-owned-mixed-filter-")
        .tempfile_in(workspace.path())
        .map_err(files::io_error)?;
    graph
        .write_all(script.as_bytes())
        .map_err(files::io_error)?;
    graph.as_file().sync_all().map_err(files::io_error)?;
    let mut args = [
        "-hide_banner",
        "-nostdin",
        "-v",
        "error",
        "-xerror",
        "-y",
        "-copyts",
        "-max_alloc",
    ]
    .map(String::from)
    .to_vec();
    args.extend([
        nw_domain::media::MIXED_FFV1_ALLOCATION_BYTES.to_string(),
        "-filter_complex_threads".into(),
        "1".into(),
    ]);
    for stage in staged {
        args.extend(
            [
                "-protocol_whitelist",
                "file",
                "-format_whitelist",
                "nut",
                "-threads",
                "1",
                "-f",
                "nut",
                "-i",
            ]
            .map(String::from),
        );
        args.push(format!("file:{}", files::path_text(stage.path())?));
    }
    args.extend(["-/filter_complex".into(), files::path_text(graph.path())?]);
    Ok((graph, args))
}

fn browser_program_invocation(
    workspace: &DirectoryStamp,
    staged: &[StagedMixedInput],
    mut script: String,
    continuous_samples: Option<u64>,
    resolution: ProgramPreviewResolution,
) -> Result<(tempfile::NamedTempFile, Vec<String>)> {
    let (width, height) = resolution.dimensions();
    script.push_str(&format!(
        concat!(
            ";\n[outv]scale={width}:{height}:force_original_aspect_ratio=decrease:force_divisible_by=2:",
            "flags=lanczos:out_color_matrix=bt709:in_range=full:out_range=limited,format=yuv420p,",
            "pad={width}:{height}:(ow-iw)/2:(oh-ih)/2:black,setsar=1,",
            "setparams=range=limited:color_primaries=bt709:color_trc=bt709:colorspace=bt709[viewv]",
        ),
        width = width,
        height = height,
    ));
    let audio = if let Some(samples) = continuous_samples {
        let sample_rate = nw_domain::preview::program_delivery::PROGRAM_AUDIO_RATE;
        script.push_str(&format!(";\n[outa]aresample={sample_rate}:out_sample_fmt=fltp:out_chlayout=stereo,atrim=end_sample={samples},asetpts=N/SR/TB[viewa]"));
        "[viewa]"
    } else {
        "[outa]"
    };
    let (sidecar, mut args) = composition_invocation(workspace, staged, &script)?;
    args.extend(["-map", "[viewv]", "-map", audio].map(str::to_owned));
    append_browser_audio(&mut args);
    args.extend(["-maxrate:v", "2M", "-bufsize:v", "2M", "-g", "60"].map(str::to_owned));
    append_browser_output(&mut args);
    Ok((sidecar, args))
}

impl Engine {
    pub async fn qualify_mixed_compiler(
        &self,
        gain_required: bool,
        capture: &MixedCapture,
        cancel: CancellationToken,
    ) -> Result<MixedTools> {
        let qualified = self.qualify_media_compiler(cancel.clone()).await?;
        let available = listing(self, "-filters", Listing::Filters, cancel.clone()).await?;
        let picture_filters = picture_effects::required_capture_filters(capture);
        if MIXED_FILTERS.iter().any(|name| !available.contains(*name))
            || (gain_required && !available.contains("volume"))
            || picture_filters
                .iter()
                .any(|name| !available.contains(*name))
        {
            return Err(DomainError::new(
                "COMPONENT_UNAVAILABLE",
                "Selected FFmpeg lacks a required mixed composition filter",
            ));
        }
        identities(self, cancel).await?;
        // A revised profile binds approved plans to the proportional square-pixel fit.
        let mut profile = if picture_effects::generated_alpha::uses_curved_alpha(capture) {
            b"NumeraWiz.MixedEncodedRgb8CurvedSourceOver.v1\0".to_vec()
        } else {
            match capture.composition {
                Some(projects::CompositionPolicy::EncodedRgb8StraightSourceOverV1) => {
                    b"NumeraWiz.MixedEncodedRgb8SourceOver.v1\0".to_vec()
                }
                None => b"NumeraWiz.MixedOpaqueFfv1Pcm.v3\0".to_vec(),
            }
        };
        for name in MIXED_FILTERS {
            profile.extend_from_slice(name.as_bytes());
            profile.push(0);
        }
        if gain_required {
            profile.extend_from_slice(b"volume\0");
        }
        for name in picture_filters {
            profile.extend_from_slice(name.as_bytes());
            profile.push(0);
        }
        Ok(MixedTools {
            ffmpeg: qualified.ffmpeg,
            ffprobe: qualified.ffprobe,
            profile_sha256: nw_domain::projects::hash(&profile),
        })
    }
}
