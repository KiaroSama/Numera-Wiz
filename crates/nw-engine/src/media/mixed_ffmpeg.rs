//! Closed FFmpeg composition for reviewed picture and mixed PCM windows.
mod caption_mux;
mod compiler_graph;
mod frame_export;
mod gif_export;
mod held_preview;
mod interval_clock;
mod mix_peak;
mod stage_clock;
mod verification;
use super::video_cadence::{
    SampleWindow as PictureWindow, VideoCadence, WindowCadence, WindowTiming, activation_expression,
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
                let key = (input, ordinal);
                let mut fallback = false;
                if let Some(windows) = requests.windows.get(&key) {
                    match self
                        .picture_window_cadences(
                            (asset, stream),
                            (stage, ordinal),
                            windows,
                            &remaining,
                            cancel,
                        )
                        .await
                    {
                        Ok(window_cadences) => clocks.windows.extend(window_cadences),
                        Err(error)
                            if error.code == "UNSUPPORTED_SOURCE_CLOCK"
                                && requests.fallback_to_whole.contains(&key) =>
                        {
                            fallback = true;
                        }
                        Err(error) => return Err(error),
                    }
                }
                let whole = requests.whole.get(&key).copied();
                if !fallback && whole.is_none() {
                    continue;
                }
                let required = fallback || whole.unwrap_or(false);
                let budget = remaining()?;
                let probe_budget = if required {
                    budget
                } else {
                    budget
                        .saturating_sub(Duration::from_secs(4))
                        .min(optional_budget)
                };
                if !required && probe_budget < Duration::from_secs(1) {
                    continue;
                }
                let started = Instant::now();
                let time = || {
                    probe_budget
                        .checked_sub(started.elapsed())
                        .filter(|left| !left.is_zero())
                        .ok_or_else(|| {
                            DomainError::new(
                                "PROCESS_TIMEOUT",
                                "Picture clock observation exceeded its admission deadline",
                            )
                        })
                };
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

fn optional_clock_unavailable(error: &DomainError) -> bool {
    // Failed observation preserves the existing integral route. Custody,
    // cancellation, resource quarantine and unsettled launches still fail.
    matches!(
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
    if assets.len() != staged.len() {
        return Err(invalid(
            "Mixed original set differs from admitted staged inputs",
        ));
    }
    for (asset, stage) in assets.iter().zip(staged) {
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
) -> Result<(tempfile::NamedTempFile, Vec<String>)> {
    script.push_str(concat!(
        ";\n[outv]scale=320:180:force_original_aspect_ratio=decrease:force_divisible_by=2:",
        "flags=lanczos:out_color_matrix=bt709:in_range=full:out_range=limited,format=yuv420p,",
        "pad=320:180:(ow-iw)/2:(oh-ih)/2:black,setsar=1,",
        "setparams=range=limited:color_primaries=bt709:color_trc=bt709:colorspace=bt709[viewv]",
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
    if continuous_samples.is_some() {
        args.extend(["-maxrate:v", "2M", "-bufsize:v", "2M"].map(str::to_owned));
    }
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

    /// Create a private normalized NUT input from the retained original. The
    /// later graph executor accepts these staged objects as its only file inputs.
    pub async fn stage_mixed_original(
        &self,
        asset: &Asset,
        source: SourceStamp,
        streams: &[BoundSource],
        limits: MixedProcessLimits<'_>,
    ) -> Result<StagedMixedInput> {
        let MixedProcessLimits {
            workspace,
            max_bytes,
            deadline,
            cancel,
        } = limits;
        let started = Instant::now();
        let remaining = || {
            deadline
                .checked_sub(started.elapsed())
                .filter(|left| !left.is_zero())
                .ok_or_else(|| {
                    DomainError::new(
                        "PROCESS_TIMEOUT",
                        "Mixed input staging exceeded its deadline",
                    )
                })
        };
        let first = streams
            .first()
            .ok_or_else(|| invalid("Mixed source has no reviewed streams"))?;
        let source_probe_sha256 = source_probe_sha256(asset)?;
        if streams.iter().any(|stream| {
            stream.asset_id != asset.id
                || stream.content_sha256 != asset.identity.sha256
                || stream.probe_sha256 != source_probe_sha256
        }) || streams
            .windows(2)
            .any(|pair| pair[0].stream_index >= pair[1].stream_index)
            || max_bytes == 0
        {
            return Err(invalid("Staged mixed stream identities or ordering differ"));
        }
        let asset_id = asset.id.clone();
        let stream_indices = streams.iter().map(|stream| stream.stream_index).collect();
        let clock = StageClock::choose(streams.iter())?;
        let kind = match first.media_kind {
            nw_domain::projects::TrackKind::Video => nw_domain::mux::StreamKind::Video,
            nw_domain::projects::TrackKind::Audio => nw_domain::mux::StreamKind::Audio,
        };
        let admission::RegisteredInput {
            input,
            source,
            expected: source_identity,
            ..
        } = admission::registered_stream(asset, source, first.stream_index, kind, cancel.clone())
            .await?;
        workspace.revalidate()?;
        let stage = tempfile::Builder::new()
            .prefix(".numera-owned-mixed-input-")
            .suffix(".nut")
            .tempfile_in(workspace.path())
            .map_err(files::io_error)?;
        let path = files::path_text(stage.path())?;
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
            "-threads".into(),
            "1".into(),
        ]);
        args.extend(input.options());
        args.extend(["-i".into(), "fd:".into()]);
        for stream in streams {
            args.extend(["-map".into(), format!("0:{}", stream.stream_index)]);
        }
        args.extend(
            [
                "-map_metadata",
                "-1",
                "-map_chapters",
                "-1",
                "-c:v",
                "ffv1",
                "-threads:v",
                "1",
                "-fps_mode",
                "passthrough",
                "-enc_time_base:v",
                "demux",
                "-c:a",
                "pcm_s16le",
                "-avoid_negative_ts",
                "disabled",
            ]
            .map(String::from),
        );
        if let Some(seconds) = clock.offset_seconds() {
            args.extend(["-output_ts_offset".into(), seconds.to_string()]);
        }
        args.extend(["-f", "nut", "-fs"].map(String::from));
        args.extend([max_bytes.to_string(), path]);
        identities(self, cancel.clone()).await?;
        let (ticket, deadline) = self
            .process_budget
            .acquire_with_time(&cancel, remaining)
            .await?;
        let result = process::run_readonly(
            Path::new(&self.ffmpeg.path),
            &args,
            deadline,
            4096,
            input.file,
            cancel.clone(),
        )
        .await;
        if let Err(error) = ticket.finish(result) {
            if uncertain(&error) && stage.keep().is_err() {
                tracing::error!(
                    "Could not retain the mixed input stage after uncertain process settlement"
                );
            }
            return Err(error);
        }
        workspace.revalidate()?;
        identities(self, cancel.clone()).await?;
        let staged = blocking(move || {
            source.revalidate()?;
            let file = stage.as_file();
            file.sync_all().map_err(files::io_error)?;
            let output = SourceStamp::capture_open_resolved(
                stage.path(),
                file.try_clone().map_err(files::io_error)?,
            )?;
            if output.byte_len()? == 0 || output.byte_len()? >= max_bytes {
                return Err(invalid(
                    "Staged mixed input is empty or reached its reserved limit",
                ));
            }
            let identity = output.identity_with_limit(&cancel, max_bytes)?;
            Ok(StagedMixedInput {
                stage,
                original: source,
                source_identity,
                source_probe_sha256,
                identity,
                asset_id,
                stream_indices,
                clock,
            })
        })
        .await?;
        remaining()?;
        Ok(staged)
    }
}
