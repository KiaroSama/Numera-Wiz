//! Ordinary composable CLI commands lower to the existing canonical request port.
use crate::{client::NativeClient, print_response};
mod asset_presets;
#[cfg(test)]
mod bin_rename_tests;
mod maintenance;
mod preview_export;
mod projects;
mod timeline;
mod viewport;
use anyhow::Result;
use clap::{Args, Subcommand};
mod events;
pub use events::Events;
pub use maintenance::Maintenance;
use nw_domain::{
    DomainError,
    commands::{self, Request, Response},
    mux::{CleanIntent, Stream},
};
pub use projects::{Bins, Clips, History, Markers, Projects, Sequences, Tracks};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{
    io::Read,
    path::{Path, PathBuf},
};
pub use timeline::Timeline;

#[derive(Args)]
pub struct MutationIdentity {
    /// Retain this principal-bound scope when retrying the operation.
    #[arg(long)]
    replay_scope: String,
    /// Reuse this exact key and parameters after a lost response.
    #[arg(long)]
    idempotency_key: String,
    #[arg(long)]
    request_id: Option<String>,
}
impl MutationIdentity {
    fn apply(self, request: &mut Request) -> Result<()> {
        request.request_id = match self.request_id {
            Some(id) => id,
            None => {
                let bytes = serde_json::to_vec(&(
                    &request.command.id,
                    &self.replay_scope,
                    &self.idempotency_key,
                ))?;
                format!("cli-{}", hex::encode(Sha256::digest(bytes)))
            }
        };
        request.replay_scope = Some(self.replay_scope);
        request.idempotency_key = Some(self.idempotency_key);
        Ok(())
    }
}
#[derive(Args)]
pub struct Page {
    #[arg(long, default_value_t = 128)]
    limit: u32,
    #[arg(long)]
    cursor: Option<String>,
    #[arg(long, conflicts_with = "cursor")]
    replace_snapshot: Option<String>,
}
impl Page {
    pub(crate) fn params(self) -> Value {
        json!({"limit":self.limit,"cursor":self.cursor,"replace_snapshot":self.replace_snapshot})
    }
}
#[derive(Args)]
pub struct ProbePolicy {
    #[arg(long, conflicts_with = "disable_probe_timeout")]
    probe_timeout_seconds: Option<u32>,
    #[arg(long)]
    disable_probe_timeout: bool,
}
impl ProbePolicy {
    fn apply(self, params: &mut Value) -> Result<()> {
        let policy = match (self.probe_timeout_seconds, self.disable_probe_timeout) {
            (Some(seconds), false) => {
                Some(nw_domain::execution::DeadlinePolicy::Finite { seconds })
            }
            (None, true) => Some(nw_domain::execution::DeadlinePolicy::Disabled),
            (None, false) => None,
            _ => {
                return Err(DomainError::new(
                    "VALIDATION_ERROR",
                    "Choose one explicit probe timeout policy",
                )
                .into());
            }
        };
        if let Some(policy) = policy {
            policy.duration()?;
            params["probe_timeout"] = serde_json::to_value(policy)?;
        }
        Ok(())
    }
}
#[derive(Subcommand)]
pub enum Media {
    /// Inspect an authorized media file without creating an asset or job.
    Probe {
        path: PathBuf,
        #[command(flatten)]
        probe: ProbePolicy,
    },
    /// Review a Matroska keyframe copy cut or an exact FFV1 picture cut.
    Cut {
        #[arg(long)]
        asset: String,
        #[arg(long)]
        start: String,
        #[arg(long)]
        end: String,
        #[arg(long)]
        out: PathBuf,
        #[arg(long)]
        drop_chapters: bool,
        #[arg(long, default_value = "copy", value_parser = ["copy", "accurate"])]
        strategy: String,
        #[arg(long)]
        video_stream: Option<u32>,
        #[arg(long)]
        drop_audio: bool,
    },
    /// Review SDR video export from a typed encode document with CPU or required NVIDIA settings.
    Encode {
        #[arg(long)]
        file: PathBuf,
    },
    /// Review a lossless FFV1 picture retime or reversal.
    Retime {
        #[arg(long)]
        file: PathBuf,
    },
    /// Review a copy-only ordered join of compatible registered Matroska files.
    Join {
        #[arg(long)]
        file: PathBuf,
    },
    /// Review multiple exact source ranges and their separate Matroska destinations.
    Split {
        #[arg(long)]
        file: PathBuf,
    },
    /// Review burning registered SubRip captions with the offline font.
    BurnSubtitles {
        #[arg(long)]
        file: PathBuf,
    },
    /// Review an ordered sample-domain edit for one original PCM audio stream.
    EditAudio {
        #[arg(long)]
        file: PathBuf,
    },
    /// Measure and review independent loudness normalization of selected PCM tracks.
    Normalize {
        #[arg(long)]
        file: PathBuf,
    },
    /// Inspect and refresh FFmpeg capabilities.
    #[command(subcommand)]
    Capabilities(Capabilities),
    /// Return one decoded preview frame from a registered video stream.
    PreviewFrame {
        #[arg(long)]
        asset: String,
        #[arg(long)]
        stream: u32,
        #[arg(long, default_value_t = 0)]
        frame: u32,
    },
    /// Prepare a temporary browser-playable excerpt from a registered source.
    PreviewSegment(preview_export::SourcePreview),
    /// Measure peak and RMS for one registered audio stream.
    AnalyzeVolume {
        #[arg(long)]
        asset: String,
        #[arg(long)]
        stream: u32,
    },
    /// Measure EBU R128 integrated loudness and true peak for one registered track.
    AnalyzeLoudness {
        #[arg(long)]
        asset: String,
        #[arg(long)]
        stream: u32,
    },
    /// Inspect measured packet or decoded frame observations for a registered stream.
    AnalyzeStream {
        #[arg(long)]
        asset: String,
        #[arg(long)]
        stream: u32,
        #[arg(long, value_enum)]
        kind: ObservationKind,
        #[arg(long, default_value_t = 0)]
        first: u32,
        #[arg(long, default_value_t = 16, value_parser = clap::value_parser!(u32).range(1..=64))]
        limit: u32,
    },
    /// Inspect FFmpeg scene candidates between two original presentation times.
    AnalyzeScenes {
        #[arg(long)]
        asset: String,
        #[arg(long)]
        stream: u32,
        #[arg(long)]
        start: String,
        #[arg(long)]
        end: String,
        #[arg(long, default_value_t = 10_000, value_parser = clap::value_parser!(u32).range(1..=100_000))]
        threshold_milli_percent: u32,
    },
    /// Compare matched video frame windows and report PSNR and SSIM.
    CompareVideo {
        #[arg(long)]
        reference: String,
        #[arg(long)]
        reference_stream: u32,
        #[arg(long, default_value_t = 0)]
        reference_start: u64,
        #[arg(long)]
        candidate: String,
        #[arg(long)]
        candidate_stream: u32,
        #[arg(long, default_value_t = 0)]
        candidate_start: u64,
        #[arg(long, default_value_t = 1, value_parser = clap::value_parser!(u32).range(1..=8))]
        frames: u32,
    },
    /// Compare decoded signal signatures for two or more original audio tracks.
    CompareAudio {
        #[arg(long)]
        asset: String,
        #[arg(long = "stream", required = true)]
        streams: Vec<u32>,
    },
}

#[derive(Subcommand)]
pub enum Previews {
    /// Observe a single registered source frame as a lossless 160 × 90 PNG.
    Observe {
        #[arg(long)]
        asset: String,
        #[arg(long)]
        stream: u32,
        #[arg(long, default_value_t = 0, value_parser = clap::value_parser!(u32).range(0..=1_000_000))]
        frame: u32,
        /// Save the verified PNG to a new client-side file.
        #[arg(long)]
        out: Option<PathBuf>,
    },
    /// Observe the selected grid frame from an exact committed sequence revision.
    ObserveTimeline {
        #[arg(long)]
        project: String,
        #[arg(long)]
        sequence: String,
        #[arg(long)]
        revision: String,
        #[arg(long)]
        at: String,
        /// Save the verified PNG to a new client-side file.
        #[arg(long)]
        out: Option<PathBuf>,
    },
    /// Render a signal scope for one exact committed timeline frame.
    Scope {
        #[arg(long)]
        project: String,
        #[arg(long)]
        sequence: String,
        #[arg(long)]
        revision: String,
        #[arg(long)]
        at: String,
        #[arg(long, value_enum)]
        kind: SignalScope,
        #[arg(long, default_value_t = 0)]
        generation: u32,
        /// Save the verified scope as a new portable RGBA PAM file.
        #[arg(long)]
        out: Option<PathBuf>,
    },
    /// Measure limited-range BT.709 code levels for one exact timeline frame.
    SignalStatistics {
        #[arg(long)]
        project: String,
        #[arg(long)]
        sequence: String,
        #[arg(long)]
        revision: String,
        #[arg(long)]
        at: String,
        #[arg(long, default_value_t = 0)]
        generation: u32,
    },
    /// Observe a half-open interval of the selected registered PCM track.
    ObserveAudio {
        #[arg(long)]
        asset: String,
        #[arg(long)]
        stream: u32,
        #[arg(long)]
        start_sample: u32,
        #[arg(long)]
        end_sample: u32,
        #[arg(long)]
        sample_rate: u32,
        #[arg(long, value_parser = ["mono", "stereo"])]
        channel_layout: String,
        /// Save the verified WAVE document to a new client-side file.
        #[arg(long)]
        out: Option<PathBuf>,
    },
}
#[derive(Clone, Copy, clap::ValueEnum)]
pub enum ObservationKind {
    Packets,
    Frames,
}

#[derive(Clone, Copy, clap::ValueEnum)]
pub enum SignalScope {
    Histogram,
    Waveform,
    RgbParade,
    Vectorscope,
}

#[derive(Subcommand)]
pub enum Capabilities {
    /// Read current component fingerprints and cached observations.
    Inspect,
    /// Inspect declarations and exercise a fixed software encode/decode path.
    Refresh {
        #[arg(long)]
        force: bool,
        /// Also run fresh probes of the default NVIDIA device with owner authority.
        #[arg(long)]
        devices: bool,
    },
    /// Clear the component cache entry matching this SHA-256 fingerprint.
    Clear {
        #[arg(long)]
        fingerprint: String,
    },
}
#[derive(Subcommand)]
pub enum Chapters {
    /// Inspect exact chapter times and tags.
    Inspect {
        #[arg(long)]
        asset: String,
    },
    /// Inspect original WAVE cue sample offsets, region lengths and labels.
    WaveCues {
        #[arg(long)]
        asset: String,
    },
    /// Return an original or retimed FFmetadata document and its SHA-256 digest.
    Export {
        #[arg(long)]
        asset: String,
        #[arg(long)]
        include_global_metadata: bool,
        /// Use a JSON file of retained source ranges to rebase the chapter clock.
        #[arg(long)]
        keep_ranges: Option<PathBuf>,
        /// Save the verified FFmetadata document to a new client-side file.
        #[arg(long)]
        out: Option<PathBuf>,
    },
    /// Review chapter replacement from a UTF-8 FFmetadata document.
    Import {
        #[arg(long)]
        asset: String,
        #[arg(long)]
        out: PathBuf,
        #[arg(long)]
        ffmetadata: PathBuf,
        #[arg(long)]
        include_global_metadata: bool,
    },
    /// Review a stream-copy plan that removes chapters.
    Remove {
        #[arg(long)]
        asset: String,
        #[arg(long)]
        out: PathBuf,
    },
}
#[derive(Subcommand)]
pub enum Metadata {
    /// Review selected container or stream tag changes from a JSON patch.
    Patch {
        #[arg(long)]
        asset: String,
        #[arg(long)]
        out: PathBuf,
        #[arg(long)]
        patch: PathBuf,
    },
}
#[derive(Clone, Copy, clap::ValueEnum)]
pub enum CliSignalRange {
    Limited,
    Full,
}

#[derive(Subcommand)]
pub enum VideoSignaling {
    /// Review a signal-only AVC range change on the selected Matroska stream.
    Patch {
        #[arg(long)]
        asset: String,
        #[arg(long)]
        out: PathBuf,
        #[arg(long)]
        stream: u32,
        #[arg(long, value_enum)]
        range: CliSignalRange,
    },
}

#[derive(Subcommand)]
pub enum Disposition {
    /// Review explicit changes to the flags on a retained audio or subtitle stream.
    Patch {
        #[arg(long)]
        asset: String,
        #[arg(long)]
        out: PathBuf,
        #[arg(long)]
        stream: u32,
        #[arg(long)]
        add: Vec<String>,
        #[arg(long)]
        remove: Vec<String>,
        #[arg(long)]
        clear_all: bool,
        #[arg(long)]
        exclusive_default: bool,
    },
}
#[derive(Subcommand)]
pub enum Assets {
    /// Register a bounded folder snapshot, retaining individual probe failures.
    RegisterFolder {
        path: PathBuf,
        #[arg(long)]
        recursive: bool,
        #[arg(long = "exclude-relative")]
        exclude_relative: Vec<String>,
        #[arg(long, default_value = "inventory", value_parser = ["inventory", "exclude"])]
        companion_policy: String,
        #[command(flatten)]
        probe: ProbePolicy,
        #[command(flatten)]
        identity: MutationIdentity,
    },
    FolderInspect {
        id: String,
    },
    Register {
        path: PathBuf,
        #[command(flatten)]
        probe: ProbePolicy,
        #[command(flatten)]
        identity: MutationIdentity,
    },
    /// Import a file and place one of its physical streams in the same project revision.
    ImportAndPlace {
        #[command(flatten)]
        context: projects::WriteContext,
        #[arg(
            long,
            conflicts_with = "upload_id",
            required_unless_present = "upload_id"
        )]
        path: Option<PathBuf>,
        #[arg(long)]
        upload_id: Option<String>,
        #[arg(long)]
        sequence: String,
        #[arg(long)]
        track: String,
        #[arg(long)]
        stream_index: u32,
        #[arg(long)]
        source_start: String,
        #[arg(long)]
        source_end: String,
        #[arg(long)]
        at: String,
        #[command(flatten)]
        probe: ProbePolicy,
    },
    List {
        #[command(flatten)]
        page: Page,
    },
    Inspect {
        id: String,
    },
    /// List or filter project items, optionally within one bin.
    Query {
        #[command(flatten)]
        context: projects::ReadContext,
        #[arg(long)]
        bin: Option<String>,
        /// UTF-8 JSON with conditions, match_all and case_sensitive.
        #[arg(long)]
        filter: Option<PathBuf>,
        /// Reverse the display name and item ID order within the selected bin.
        #[arg(long, requires = "bin")]
        descending: bool,
        /// Apply one saved view to the selected bin at this query's project revision.
        #[arg(long, requires = "bin", conflicts_with_all = ["filter", "descending"])]
        preset: Option<String>,
        #[arg(long, default_value_t = 128)]
        limit: usize,
        #[arg(long)]
        cursor: Option<String>,
    },
    /// List or save named asset query settings.
    ViewPresets {
        #[command(subcommand)]
        command: asset_presets::AssetViewPresets,
    },
    /// Read authored asset logging fields in a project revision.
    Metadata {
        #[arg(long)]
        project: String,
        #[arg(long)]
        revision: String,
        #[arg(long)]
        asset: String,
    },
    /// Apply one project color label to explicit bin items or timeline occurrences.
    UpdateLabels {
        #[command(flatten)]
        context: projects::WriteContext,
        /// Project entity ID. Repeat to label several targets together.
        #[arg(long = "target", required = true)]
        target_ids: Vec<String>,
        /// Palette name, or none to remove the label.
        #[arg(long = "label-id", value_parser = clap::builder::PossibleValuesParser::new(nw_domain::projects::asset_labels::LabelId::SCHEMA_NAMES.iter().copied()))]
        label_id: String,
    },
    /// Save one undoable asset log from a UTF-8 JSON document.
    UpdateMetadata {
        #[command(flatten)]
        context: projects::WriteContext,
        #[arg(long)]
        asset: String,
        #[arg(long)]
        file: PathBuf,
    },
    /// Verify a registered candidate against one retained timeline source.
    RelinkReview {
        #[arg(long)]
        project: String,
        #[arg(long)]
        revision: String,
        #[arg(long)]
        source: String,
        #[arg(long)]
        candidate_asset: String,
    },
    /// Apply an exact same-content relink from a reviewed JSON response.
    Relink {
        #[command(flatten)]
        context: projects::WriteContext,
        #[arg(long)]
        review: PathBuf,
    },
    /// Suggest a new output without creating it.
    Output {
        id: String,
    },
}
#[derive(Subcommand)]
pub enum Streams {
    /// Resolve exact original streams from bounded JSON documents.
    Resolve {
        #[arg(long)]
        streams_file: PathBuf,
        #[arg(long)]
        intent_file: PathBuf,
    },
    /// Prepare an immutable cleanup plan; submit it separately after review.
    Clean {
        #[arg(long)]
        asset: String,
        #[arg(long)]
        out: PathBuf,
        #[arg(long)]
        intent_file: PathBuf,
        #[arg(long, value_parser = ["new", "preserve_best_effort", "require_reviewed"])]
        file_times: Option<String>,
        /// Explicit shared probe/operation policy document.
        #[arg(long)]
        limits_file: Option<PathBuf>,
    },
    /// Review explicit external audio and subtitle additions in strict-copy mode.
    Add {
        #[arg(long)]
        file: PathBuf,
    },
    /// Review strict-copy removal, replacement or global metadata stripping.
    Replace {
        #[arg(long)]
        file: PathBuf,
    },
    /// Review a single original stream's packet-copy extraction into Matroska.
    Extract {
        #[arg(long)]
        asset: String,
        #[arg(long)]
        stream: u32,
        #[arg(long)]
        out: PathBuf,
    },
    /// Review a document of distinct Matroska outputs with per-source track selectors.
    ExtractBatch {
        #[arg(long)]
        file: PathBuf,
    },
    /// Review one track ordinal per asset in a retained folder snapshot.
    ExtractFolder {
        #[arg(long)]
        file: PathBuf,
    },
    /// Preview candidate and retained stream counts for 1-64 assets.
    Report {
        #[arg(long = "asset", required = true)]
        assets: Vec<String>,
        #[arg(long)]
        intent_file: PathBuf,
    },
}
#[derive(Subcommand)]
pub enum Plans {
    Inspect { id: String },
}
#[derive(Subcommand)]
pub enum Jobs {
    /// Review an admitted job from a versioned FFmWiz import report.
    Plan {
        #[arg(long)]
        asset: String,
        #[arg(long)]
        file: PathBuf,
    },
    /// Observe an accepted job; Ctrl+C stops waiting while the owner keeps the job.
    Wait {
        id: String,
        #[arg(long, default_value_t = 1800, value_parser = clap::value_parser!(u32).range(1..=86400))]
        timeout_seconds: u32,
    },
    Submit {
        #[arg(long)]
        plan: String,
        #[arg(long)]
        plan_hash: String,
        #[command(flatten)]
        identity: MutationIdentity,
    },
    /// Accept the exact reviewed MediaV1 JSON using the common durable job service.
    SubmitMedia {
        #[arg(long)]
        plan_file: PathBuf,
        #[command(flatten)]
        identity: MutationIdentity,
    },
    Inspect {
        id: String,
    },
    List {
        #[command(flatten)]
        page: Page,
    },
    Cancel {
        id: String,
        #[command(flatten)]
        identity: MutationIdentity,
    },
}
#[derive(Subcommand)]
pub enum Batches {
    List {
        #[command(flatten)]
        page: Page,
    },
    /// Preview an explicit bounded candidate document using the shared cleanup planner.
    Plan {
        #[arg(long)]
        file: PathBuf,
    },
    /// Review H.264, HEVC or AV1 CPU encoding from a retained folder snapshot.
    EncodeFolder {
        #[arg(long)]
        file: PathBuf,
    },
    /// Review cleanup from a retained folder snapshot and a separate existing directory.
    PlanFolder {
        #[arg(long)]
        file: PathBuf,
    },
    PlanInspect {
        id: String,
    },
    Submit {
        #[arg(long)]
        plan: String,
        #[arg(long)]
        plan_hash: String,
        #[command(flatten)]
        identity: MutationIdentity,
    },
    Inspect {
        id: String,
    },
    Cancel {
        id: String,
        #[command(flatten)]
        identity: MutationIdentity,
    },
    /// Observe an accepted batch; Ctrl+C stops waiting and leaves accepted jobs running.
    Wait {
        id: String,
    },
}
#[derive(Subcommand)]
pub enum Logs {
    Status,
}
#[derive(Subcommand)]
pub enum Discovery {
    List,
    Schema { id: String },
}
#[derive(Subcommand)]
pub enum Interchange {
    /// Export an Avid Log Exchange document for registered source media.
    ExportAle {
        #[arg(long, required = true)]
        asset: Vec<String>,
        #[arg(long, default_value = "24")]
        frame_rate: String,
        #[arg(long)]
        out: Option<PathBuf>,
    },
}

#[derive(Subcommand)]
pub enum Shortcuts {
    /// Inspect the retained keymap, effective bindings and browser alternatives.
    Inspect,
    /// Replace overrides from a JSON keymap with explicit revision and replay identity.
    Update {
        keymap: PathBuf,
        #[arg(long)]
        expected_revision: String,
        #[command(flatten)]
        identity: MutationIdentity,
    },
}

pub enum Command {
    Projects(Projects),
    Bins(Bins),
    Sequences(Sequences),
    Timeline(Timeline),
    Clips(Clips),
    Tracks(Tracks),
    Markers(Markers),
    History(History),
    Shortcuts(Shortcuts),
    Events(Events),
    Media(Media),
    Previews(Previews),
    Chapters(Chapters),
    Interchange(Interchange),
    Metadata(Metadata),
    VideoSignaling(VideoSignaling),
    Disposition(Disposition),
    Assets(Assets),
    Streams(Streams),
    Plans(Plans),
    Jobs(Jobs),
    Batches(Batches),
    Logs(Logs),
    Maintenance(Maintenance),
    Discovery(Option<Discovery>),
}
fn native_path(path: &Path) -> Result<String> {
    Ok(nw_platform::files::path_text(&std::path::absolute(path)?)?)
}
fn document(path: &Path) -> Result<Value> {
    let mut bytes = Vec::new();
    std::fs::File::open(path)?
        .take((commands::MAX_COMMAND_BYTES + 1) as u64)
        .read_to_end(&mut bytes)?;
    if bytes.len() > commands::MAX_COMMAND_BYTES {
        return Err(DomainError::new("RESOURCE_LIMIT", "CLI document exceeds 1 MiB").into());
    }
    Ok(commands::decode_json(&bytes)?)
}
fn intent(path: &Path) -> Result<Value> {
    let value: CleanIntent = commands::parse(document(path)?)?;
    Ok(serde_json::to_value(value)?)
}
fn query(id: &str, params: Value) -> Request {
    let mut request = Request::query(id, params);
    request.request_id = format!("cli-{}", uuid::Uuid::new_v4());
    request
}
pub fn prepare(command: Command) -> Result<Request> {
    let request = match command {
        Command::Projects(command) => command.prepare()?,
        Command::Bins(command) => command.prepare()?,
        Command::Sequences(command) => command.prepare()?,
        Command::Timeline(command) => command.prepare()?,
        Command::Clips(command) => command.prepare()?,
        Command::Tracks(command) => command.prepare()?,
        Command::Markers(command) => command.prepare()?,
        Command::History(command) => command.prepare()?,
        Command::Events(command) => command.prepare()?,
        Command::Shortcuts(Shortcuts::Inspect) => query(nw_domain::shortcuts::INSPECT, json!({})),
        Command::Shortcuts(Shortcuts::Update {
            keymap,
            expected_revision,
            identity,
        }) => {
            let keymap: nw_domain::shortcuts::Keymap = commands::parse(document(&keymap)?)?;
            keymap.validate()?;
            let input = nw_domain::shortcuts::Update {
                keymap,
                expected_revision: nw_domain::projects::Revision::parse(&expected_revision)?,
            };
            let mut request = query(nw_domain::shortcuts::UPDATE, serde_json::to_value(input)?);
            identity.apply(&mut request)?;
            request
        }
        Command::Interchange(Interchange::ExportAle {
            asset, frame_rate, ..
        }) => query(
            "interchange.ale.export",
            json!({"asset_ids":asset,"frame_rate":frame_rate}),
        ),
        Command::Chapters(Chapters::Inspect { asset }) => {
            query("chapters.inspect", json!({"id":asset}))
        }
        Command::Chapters(Chapters::WaveCues { asset }) => {
            query("chapters.wave_cues", json!({"id":asset}))
        }
        Command::Chapters(Chapters::Export {
            asset,
            include_global_metadata,
            keep_ranges,
            ..
        }) => {
            let mut params =
                json!({"asset_id":asset,"include_global_metadata":include_global_metadata});
            if let Some(path) = keep_ranges {
                let ranges: Vec<nw_domain::time::TimeRange> = commands::parse(document(&path)?)?;
                params["keep_ranges"] = json!(ranges);
            }
            query("chapters.export", params)
        }
        Command::Chapters(Chapters::Remove { asset, out }) => query(
            "chapters.remove",
            json!({"asset_id":asset,"output":native_path(&out)?}),
        ),
        Command::Chapters(Chapters::Import {
            asset,
            out,
            ffmetadata,
            include_global_metadata,
        }) => {
            let limit = nw_domain::chapters::MAX_TEXT_BYTES;
            let mut bytes = Vec::new();
            std::fs::File::open(ffmetadata)?
                .take((limit + 1) as u64)
                .read_to_end(&mut bytes)?;
            if bytes.len() > limit {
                return Err(DomainError::new(
                    "RESOURCE_LIMIT",
                    "FFmetadata document exceeds 64 KiB",
                )
                .into());
            }
            let ffmetadata = String::from_utf8(bytes).map_err(|_| {
                DomainError::new("INVALID_CHAPTERS", "FFmetadata document must be UTF-8")
            })?;
            query(
                "chapters.import",
                json!({"asset_id":asset,"output":native_path(&out)?,"ffmetadata":ffmetadata,"include_global_metadata":include_global_metadata}),
            )
        }
        Command::Metadata(Metadata::Patch { asset, out, patch }) => {
            let patch: nw_domain::metadata::Patch = commands::parse(document(&patch)?)?;
            query(
                "metadata.patch",
                json!({"asset_id":asset,"output":native_path(&out)?,"patch":patch}),
            )
        }
        Command::VideoSignaling(VideoSignaling::Patch {
            asset,
            out,
            stream,
            range,
        }) => {
            use nw_domain::video_signaling::{COMMAND, Input, Patch, Range};
            let input = Input {
                asset_id: asset,
                output: native_path(&out)?,
                patch: Patch::SignalOnly {
                    stream_index: stream,
                    range: match range {
                        CliSignalRange::Limited => Range::Limited,
                        CliSignalRange::Full => Range::Full,
                    },
                },
            };
            query(COMMAND, serde_json::to_value(input)?)
        }
        Command::Disposition(Disposition::Patch {
            asset,
            out,
            stream,
            add,
            remove,
            clear_all,
            exclusive_default,
        }) => {
            let patch = nw_domain::dispositions::Patch {
                stream,
                add,
                remove,
                clear_all,
                exclusive_default,
            };
            query(
                "disposition.patch",
                json!({"asset_id":asset,"output":native_path(&out)?,"patch":patch}),
            )
        }
        Command::Media(Media::Probe { path, probe }) => {
            let mut params = json!({"path":native_path(&path)?});
            probe.apply(&mut params)?;
            query("media.probe", params)
        }
        Command::Media(Media::BurnSubtitles { file }) => {
            let mut input: nw_domain::subtitle_burn::BurnInput = commands::parse(document(&file)?)?;
            input.audio.validate()?;
            input.color.validate()?;
            input.output = native_path(Path::new(&input.output))?;
            query("subtitles.burn", serde_json::to_value(input)?)
        }
        Command::Media(Media::EditAudio { file }) => {
            let mut input: nw_domain::audio_edit::EditInput = commands::parse(document(&file)?)?;
            input.output = native_path(Path::new(&input.output))?;
            query("audio.edit", serde_json::to_value(input)?)
        }
        Command::Media(Media::Encode { file }) => {
            let mut input: nw_domain::avc_export::EncodeInput = commands::parse(document(&file)?)?;
            input.settings.validate()?;
            input.output = native_path(Path::new(&input.output))?;
            query("media.encode", serde_json::to_value(input)?)
        }
        Command::Media(Media::Retime { file }) => {
            let mut input: nw_domain::video_retime::RetimeInput =
                commands::parse(document(&file)?)?;
            input.output = native_path(Path::new(&input.output))?;
            query("media.retime", serde_json::to_value(input)?)
        }
        Command::Media(Media::Join { file }) => {
            let mut input: nw_domain::media_join::JoinInput = commands::parse(document(&file)?)?;
            input.validate()?;
            input.output = native_path(Path::new(&input.output))?;
            query("media.join", serde_json::to_value(input)?)
        }
        Command::Media(Media::Split { file }) => {
            let input: nw_domain::packet_cut::SplitInput = commands::parse(document(&file)?)?;
            let mut input = input.resolve()?;
            for item in &mut input.outputs {
                item.output = native_path(Path::new(&item.output))?;
            }
            query("media.split_plan", serde_json::to_value(input)?)
        }
        Command::Media(Media::Normalize { file }) => {
            let mut input: nw_domain::audio_normalization::NormalizeInput =
                commands::parse(document(&file)?)?;
            nw_domain::audio_normalization::validate_requests(&input.tracks)?;
            input.output = native_path(Path::new(&input.output))?;
            query("audio.normalize", serde_json::to_value(input)?)
        }
        Command::Media(Media::Cut {
            asset,
            start,
            end,
            out,
            drop_chapters,
            strategy,
            video_stream,
            drop_audio,
        }) => {
            use nw_domain::packet_cut::{AccuratePicture, ChapterPolicy, CutInput, CutStrategy};
            use nw_domain::video_retime::AudioPolicy;
            if !drop_chapters {
                return Err(anyhow::anyhow!(
                    "Select --drop-chapters for this cut policy"
                ));
            }
            let range = nw_domain::time::TimeRange {
                start: projects::rational(&start)?,
                end: projects::rational(&end)?,
            };
            let (strategy, picture) = match (strategy.as_str(), video_stream, drop_audio) {
                ("copy", None, false) => (CutStrategy::Copy, None),
                ("accurate", Some(stream_index), true) => (
                    CutStrategy::Accurate,
                    Some(AccuratePicture {
                        stream_index,
                        audio: AudioPolicy::Drop,
                    }),
                ),
                _ => {
                    return Err(anyhow::anyhow!(
                        "Use --video-stream and --drop-audio with --strategy accurate"
                    ));
                }
            };
            let cut = CutInput {
                asset_id: asset,
                output: native_path(&out)?,
                range,
                chapters: ChapterPolicy::Drop,
                strategy,
                picture,
            };
            cut.picture_retime()?;
            query("media.cut", json!(cut))
        }
        Command::Media(Media::PreviewFrame {
            asset,
            stream,
            frame,
        }) => query(
            "media.preview_frame",
            json!({"asset_id":asset,"stream_index":stream,"frame":frame}),
        ),
        Command::Previews(Previews::Observe {
            asset,
            stream,
            frame,
            ..
        }) => query(
            nw_domain::preview::OBSERVE_COMMAND,
            serde_json::to_value(nw_domain::preview::ObserveInput::source(
                asset, stream, frame,
            ))?,
        ),
        Command::Previews(Previews::ObserveTimeline {
            project,
            sequence,
            revision,
            at,
            ..
        }) => {
            let input = nw_domain::preview::ObserveInput::timeline(
                nw_domain::projects::ProjectId::parse(project)?,
                nw_domain::projects::EntityId::parse(sequence)?,
                nw_domain::projects::Revision::parse(&revision)?,
                projects::rational(&at)?,
            );
            query(
                nw_domain::preview::OBSERVE_COMMAND,
                serde_json::to_value(input)?,
            )
        }
        Command::Previews(Previews::ObserveAudio {
            asset,
            stream,
            start_sample,
            end_sample,
            sample_rate,
            channel_layout,
            ..
        }) => {
            use nw_domain::{
                media::AudioLayout,
                preview::{
                    AudioEncoding, AudioObservationInput, AudioTarget, Delivery, OBSERVE_COMMAND,
                    ObserveInput, SampleRange, SourcePolicy,
                },
            };
            let channel_layout = match channel_layout.as_str() {
                "mono" => AudioLayout::Mono,
                "stereo" => AudioLayout::Stereo,
                _ => {
                    return Err(
                        DomainError::new("VALIDATION_ERROR", "Choose mono or stereo").into(),
                    );
                }
            };
            let input = AudioObservationInput {
                target: AudioTarget {
                    asset_id: asset,
                    stream_index: stream,
                },
                range: SampleRange {
                    start: start_sample,
                    end: end_sample,
                },
                sample_rate,
                channel_layout,
                source_policy: SourcePolicy::OriginalRequired,
                encoding: AudioEncoding::WavePcm16 {},
                delivery: Delivery::Inline,
            };
            input.frames()?;
            query(
                OBSERVE_COMMAND,
                serde_json::to_value(ObserveInput::Audio(input))?,
            )
        }
        Command::Previews(Previews::Scope {
            project,
            sequence,
            revision,
            at,
            kind,
            generation,
            ..
        }) => {
            use nw_domain::scopes::{COMMAND, ScopeKind, ScopeRequest};
            let kind = match kind {
                SignalScope::Histogram => ScopeKind::LumaHistogram,
                SignalScope::Waveform => ScopeKind::LumaWaveform,
                SignalScope::RgbParade => ScopeKind::RgbParade,
                SignalScope::Vectorscope => ScopeKind::ChromaVectorscope,
            };
            let input = ScopeRequest {
                sequence_id: nw_domain::projects::EntityId::parse(sequence)?,
                revision: nw_domain::projects::Revision::parse(&revision)?,
                at: projects::rational(&at)?,
                kind,
                generation,
            };
            let mut request = query(COMMAND, serde_json::to_value(input)?);
            request.project = Some(commands::ProjectRef {
                id: nw_domain::projects::ProjectId::parse(project)?.to_string(),
                expected_revision: None,
            });
            request
        }
        Command::Media(Media::PreviewSegment(input)) => input.prepare(),
        Command::Previews(Previews::SignalStatistics {
            project,
            sequence,
            revision,
            at,
            generation,
        }) => {
            use nw_domain::scopes::{STATISTICS_COMMAND, StatisticsRequest};
            let input = StatisticsRequest {
                sequence_id: nw_domain::projects::EntityId::parse(sequence)?,
                revision: nw_domain::projects::Revision::parse(&revision)?,
                at: projects::rational(&at)?,
                generation,
            };
            let mut request = query(STATISTICS_COMMAND, serde_json::to_value(input)?);
            request.project = Some(commands::ProjectRef {
                id: nw_domain::projects::ProjectId::parse(project)?.to_string(),
                expected_revision: None,
            });
            request
        }
        Command::Media(Media::AnalyzeVolume { asset, stream }) => query(
            "media.analyze.volume",
            json!({"asset_id":asset,"stream_index":stream}),
        ),
        Command::Media(Media::AnalyzeLoudness { asset, stream }) => query(
            "media.analyze.loudness",
            json!({"asset_id":asset,"stream_index":stream}),
        ),
        Command::Media(Media::AnalyzeScenes {
            asset,
            stream,
            start,
            end,
            threshold_milli_percent,
        }) => query(
            nw_domain::scene_analysis::COMMAND,
            json!({"asset_id": asset, "stream_index": stream, "threshold_milli_percent": threshold_milli_percent,
                "range": {"start": nw_domain::scene_analysis::parse_time(&start)?,
                    "end": nw_domain::scene_analysis::parse_time(&end)?}}),
        ),
        Command::Media(Media::AnalyzeStream {
            asset,
            stream,
            kind,
            first,
            limit,
        }) => {
            use nw_domain::stream_observations::{Input, Kind};
            let kind = match kind {
                ObservationKind::Packets => Kind::Packets,
                ObservationKind::Frames => Kind::Frames,
            };
            query(
                "media.analyze.stream",
                serde_json::to_value(Input {
                    asset_id: asset,
                    stream_index: stream,
                    kind,
                    first,
                    limit,
                })?,
            )
        }
        Command::Media(Media::CompareVideo {
            reference,
            reference_stream,
            reference_start,
            candidate,
            candidate_stream,
            candidate_start,
            frames,
        }) => {
            use nw_domain::reference_metrics::{CompareInput, Window};
            let input = CompareInput {
                reference: Window {
                    asset_id: reference,
                    stream_index: reference_stream,
                    start_frame: reference_start,
                },
                candidate: Window {
                    asset_id: candidate,
                    stream_index: candidate_stream,
                    start_frame: candidate_start,
                },
                frame_count: frames,
            };
            input.frame_ranges()?;
            query("media.analyze.reference", serde_json::to_value(input)?)
        }
        Command::Media(Media::CompareAudio { asset, streams }) => query(
            "media.analyze.audio_tracks",
            json!({"asset_id":asset,"stream_indices":streams}),
        ),
        Command::Media(Media::Capabilities(Capabilities::Inspect)) => {
            query("capabilities.inspect", json!({"scope":"components"}))
        }
        Command::Media(Media::Capabilities(Capabilities::Refresh { force, devices })) => query(
            "capabilities.refresh",
            json!({"force":force,"devices":devices,"components":true}),
        ),
        Command::Media(Media::Capabilities(Capabilities::Clear { fingerprint })) => query(
            "capabilities.clear",
            json!({"namespace":"components","fingerprint":fingerprint}),
        ),
        Command::Assets(Assets::Register {
            path,
            probe,
            identity,
        }) => {
            let mut params = json!({"path":native_path(&path)?});
            probe.apply(&mut params)?;
            let mut request = query("assets.register", params);
            identity.apply(&mut request)?;
            request
        }
        Command::Assets(Assets::ImportAndPlace {
            context,
            path,
            upload_id,
            sequence,
            track,
            stream_index,
            source_start,
            source_end,
            at,
            probe,
        }) => {
            use nw_domain::projects::import_place as model;
            let mut media = json!({
                "path":path.as_deref().map(native_path).transpose()?,
                "upload_id":upload_id,
            });
            probe.apply(&mut media)?;
            let input = model::Input {
                media: nw_domain::commands::parse(media)?,
                sequence_id: nw_domain::projects::EntityId::parse(sequence)?,
                track_id: nw_domain::projects::EntityId::parse(track)?,
                stream_index,
                source_range: nw_domain::projects::SourceSpan {
                    start: projects::rational(&source_start)?,
                    end: projects::rational(&source_end)?,
                },
                sequence_start: projects::rational(&at)?,
            };
            input.validate()?;
            context.request(model::COMMAND, serde_json::to_value(input)?)?
        }
        Command::Assets(Assets::RegisterFolder {
            path,
            recursive,
            exclude_relative,
            companion_policy,
            probe,
            identity,
        }) => {
            let mut params = json!({"path":native_path(&path)?,"recursive":recursive,"exclude_relative":exclude_relative,"companion_policy":companion_policy});
            probe.apply(&mut params)?;
            let input: nw_domain::ingest::RegisterFolderInput = commands::parse(params.clone())?;
            input.validate()?;
            let mut request = query("assets.register_folder", params);
            identity.apply(&mut request)?;
            request
        }
        Command::Assets(Assets::FolderInspect { id }) => {
            query("assets.folder_inspect", json!({"id":id}))
        }
        Command::Assets(Assets::List { page }) => query("assets.list", page.params()),
        Command::Assets(Assets::Inspect { id }) => query("assets.inspect", json!({"id":id})),
        Command::Assets(Assets::Query {
            context,
            bin,
            filter,
            descending,
            preset,
            limit,
            cursor,
        }) => {
            use nw_domain::projects::{EntityId, asset_query};
            let filter = filter
                .map(|file| -> Result<asset_query::Filter> {
                    let filter: asset_query::Filter = commands::parse(document(&file)?)?;
                    filter.validate()?;
                    Ok(filter)
                })
                .transpose()?;
            let mut params = json!({"bin_id":bin.map(EntityId::parse).transpose()?,
                "filter":filter,"limit":limit,"cursor":cursor});
            if descending {
                params["sort"] = json!(asset_query::Sort::NameDesc);
            }
            if let Some(preset) = preset {
                params["preset_id"] = json!(EntityId::parse(preset)?);
            }
            projects::read_request(context, asset_query::COMMAND, params)?
        }
        Command::Assets(Assets::ViewPresets { command }) => asset_presets::prepare(command)?,
        Command::Assets(Assets::Metadata {
            project,
            revision,
            asset,
        }) => {
            use nw_domain::projects::{self as model, asset_log};
            model::validate_id(&project)?;
            let selection = asset_log::InspectInput {
                asset_id: model::EntityId::parse(asset)?,
                revision: model::Revision::parse(&revision)?,
            };
            let mut request = query(asset_log::INSPECT, json!(selection));
            request.project = Some(commands::ProjectRef {
                id: project,
                expected_revision: None,
            });
            request
        }
        Command::Assets(Assets::UpdateLabels {
            context,
            target_ids,
            label_id,
        }) => {
            use nw_domain::projects::{EntityId, asset_labels};
            let input = asset_labels::UpdateInput {
                target_ids: target_ids
                    .into_iter()
                    .map(EntityId::parse)
                    .collect::<nw_domain::Result<_>>()?,
                label_id: asset_labels::LabelId::parse(&label_id)?,
            };
            input.validate()?;
            context.request(asset_labels::UPDATE, json!(input))?
        }
        Command::Assets(Assets::UpdateMetadata {
            context,
            asset,
            file,
        }) => {
            use nw_domain::projects::{EntityId, asset_log};
            let fields: asset_log::Fields = commands::parse(document(&file)?)?;
            fields.validate()?;
            context.request(
                asset_log::UPDATE,
                json!(asset_log::UpdateInput {
                    asset_id: EntityId::parse(asset)?,
                    fields
                }),
            )?
        }
        Command::Assets(Assets::RelinkReview {
            project,
            revision,
            source,
            candidate_asset,
        }) => {
            use nw_domain::projects::{self as model, relink};
            model::validate_id(&project)?;
            let input = relink::ReviewInput {
                source_id: model::EntityId::parse(source)?,
                candidate_asset_id: candidate_asset,
                revision: model::Revision::parse(&revision)?,
            };
            input.validate()?;
            let mut request = query(relink::REVIEW, serde_json::to_value(input)?);
            request.project = Some(commands::ProjectRef {
                id: project,
                expected_revision: None,
            });
            request
        }
        Command::Assets(Assets::Relink { context, review }) => {
            use nw_domain::projects::{self as model, relink};
            let raw = document(&review)?;
            let proof = if raw.get("ok").is_some() {
                let response: Response = commands::parse(raw)?;
                if !response.ok || response.error.is_some() || response.receipt_id.is_some() {
                    return Err(model::invalid("Relink requires a successful review query").into());
                }
                response
                    .result
                    .ok_or_else(|| model::invalid("Relink response contains no review"))?
            } else {
                raw
            };
            let review: relink::Review = commands::parse(proof)?;
            if review.schema_version != 1
                || review.project_id.as_str() != context.project
                || review.revision != model::Revision::parse(&context.expected_revision)?
            {
                return Err(model::invalid(
                    "Relink review belongs to another project, revision or schema",
                )
                .into());
            }
            let input = review.approval();
            input.validate()?;
            context.request(relink::APPLY, serde_json::to_value(input)?)?
        }
        Command::Assets(Assets::Output { id }) => query("assets.output_suggest", json!({"id":id})),
        Command::Streams(Streams::Resolve {
            streams_file,
            intent_file,
        }) => {
            let streams: Vec<Stream> = commands::parse(document(&streams_file)?)?;
            query(
                "streams.clean.resolve",
                json!({"streams":streams,"intent":intent(&intent_file)?}),
            )
        }
        Command::Streams(Streams::Clean {
            asset,
            out,
            intent_file,
            file_times,
            limits_file,
        }) => {
            let mut params = json!({"asset_id":asset,"output":native_path(&out)?,"intent":intent(&intent_file)?});
            if let Some(path) = limits_file {
                let limits: nw_domain::execution::CleanupLimits =
                    commands::parse(document(&path)?)?;
                limits.validate()?;
                params["execution_limits"] = serde_json::to_value(limits)?;
            }
            if let Some(policy) = file_times {
                let policy: nw_domain::file_times::FileTimeRequest =
                    commands::parse(json!(policy))?;
                params["file_times"] = serde_json::to_value(policy)?;
            }
            query("streams.clean", params)
        }
        Command::Streams(Streams::Add { file }) => {
            let mut input: nw_domain::track_append::AppendInput =
                commands::parse(document(&file)?)?;
            input.output = native_path(Path::new(&input.output))?;
            query("streams.add", serde_json::to_value(input)?)
        }
        Command::Streams(Streams::Replace { file }) => {
            let mut input: nw_domain::track_append::ReplaceInput =
                commands::parse(document(&file)?)?;
            input.validate()?;
            input.output = native_path(Path::new(&input.output))?;
            query("streams.replace", serde_json::to_value(input)?)
        }
        Command::Streams(Streams::Extract { asset, stream, out }) => query(
            "streams.extract",
            json!({"asset_id":asset,"stream_index":stream,"output":native_path(&out)?}),
        ),
        Command::Streams(Streams::ExtractBatch { file }) => {
            let mut input: nw_domain::batches::ExtractBatchInput =
                commands::parse(document(&file)?)?;
            input.validate()?;
            for item in &mut input.items {
                item.target.output = native_path(Path::new(&item.target.output))?;
            }
            query("streams.extract.batch_plan", serde_json::to_value(input)?)
        }
        Command::Streams(Streams::ExtractFolder { file }) => {
            let mut input: nw_domain::batches::ExtractFolderBatchInput =
                commands::parse(document(&file)?)?;
            input.validate()?;
            input.output_root = native_path(Path::new(&input.output_root))?;
            query(
                "streams.extract.folder_batch_plan",
                serde_json::to_value(input)?,
            )
        }
        Command::Streams(Streams::Report {
            assets,
            intent_file,
        }) => query(
            "streams.clean.report",
            json!({"asset_ids":assets,"intent":intent(&intent_file)?}),
        ),
        Command::Plans(Plans::Inspect { id }) => query("plans.inspect", json!({"id":id})),
        Command::Jobs(Jobs::Plan { asset, file }) => {
            let document = document(&file)?;
            let job = if let Some(job) = document.get("job") {
                if document["input_valid"] != true {
                    return Err(DomainError::new(
                        "INVALID_JOB_DOCUMENT",
                        "Resolve the import errors before review",
                    )
                    .into());
                }
                job.clone()
            } else {
                document
            };
            let job: nw_domain::config_import::ImportedJob = commands::parse(job)?;
            // The owner selects and validates the applicable media profile.
            query("jobs.plan", json!({"asset_id":asset,"job_document":job}))
        }
        Command::Jobs(Jobs::Submit {
            plan,
            plan_hash,
            identity,
        }) => {
            let mut request = query("jobs.submit", json!({"plan_id":plan,"plan_hash":plan_hash}));
            identity.apply(&mut request)?;
            request
        }
        Command::Jobs(Jobs::SubmitMedia {
            plan_file,
            identity,
        }) => {
            let mut bytes = Vec::new();
            std::fs::File::open(plan_file)?
                .take((nw_domain::media::MAX_PLAN_BYTES + 1) as u64)
                .read_to_end(&mut bytes)?;
            if bytes.len() > nw_domain::media::MAX_PLAN_BYTES {
                return Err(
                    DomainError::new("RESOURCE_LIMIT", "Media review exceeds 128 KiB").into(),
                );
            }
            let raw = String::from_utf8(bytes)
                .map_err(|_| DomainError::new("VALIDATION_ERROR", "Media review must be UTF-8"))?;
            nw_domain::media_execution::decode_reviewed_media_plan(&raw)?;
            let mut request = query("jobs.submit", json!({"media_plan_json":raw}));
            identity.apply(&mut request)?;
            request
        }
        Command::Jobs(Jobs::Inspect { id } | Jobs::Wait { id, .. }) => {
            query("jobs.inspect", json!({"id":id}))
        }
        Command::Jobs(Jobs::List { page }) => query("jobs.list", page.params()),
        Command::Jobs(Jobs::Cancel { id, identity }) => {
            let mut request = query("jobs.cancel", json!({"id":id}));
            identity.apply(&mut request)?;
            request
        }
        Command::Batches(Batches::List { page }) => query("batches.list", page.params()),
        Command::Batches(Batches::Plan { file }) => {
            let mut input: nw_domain::batches::CleanBatchInput = commands::parse(document(&file)?)?;
            input.validate()?;
            for item in &mut input.items {
                item.output = native_path(Path::new(&item.output))?;
            }
            query("streams.clean.batch_plan", serde_json::to_value(input)?)
        }
        Command::Batches(Batches::EncodeFolder { file }) => {
            let mut input: nw_domain::avc_export::FolderEncodeInput =
                commands::parse(document(&file)?)?;
            input.output_root = native_path(Path::new(&input.output_root))?;
            nw_domain::batches::validate_folder_reference(
                &input.snapshot_id,
                &input.snapshot_hash,
                &input.output_root,
            )?;
            query("media.encode_folder_plan", serde_json::to_value(input)?)
        }
        Command::Batches(Batches::PlanFolder { file }) => {
            let mut input: nw_domain::batches::CleanFolderBatchInput =
                commands::parse(document(&file)?)?;
            input.validate()?;
            input.output_root = native_path(Path::new(&input.output_root))?;
            query(
                "streams.clean.folder_batch_plan",
                serde_json::to_value(input)?,
            )
        }
        Command::Batches(Batches::PlanInspect { id }) => {
            query("batches.plan_inspect", json!({"id":id}))
        }
        Command::Batches(Batches::Inspect { id } | Batches::Wait { id }) => {
            query("batches.inspect", json!({"id":id}))
        }
        Command::Batches(Batches::Submit {
            plan,
            plan_hash,
            identity,
        }) => {
            let mut request = query(
                "batches.submit",
                json!({"plan_id":plan,"plan_hash":plan_hash}),
            );
            identity.apply(&mut request)?;
            request
        }
        Command::Batches(Batches::Cancel { id, identity }) => {
            let mut request = query("batches.cancel", json!({"id":id}));
            identity.apply(&mut request)?;
            request
        }
        Command::Maintenance(command) => command.prepare()?,
        Command::Logs(Logs::Status) => query("logs.status", json!({})),
        Command::Discovery(None | Some(Discovery::List)) => query("commands.list", json!({})),
        Command::Discovery(Some(Discovery::Schema { id })) => {
            query("commands.schema", json!({"id":id}))
        }
    };
    // Validate the same strict envelope and aggregate request budget before transport.
    Ok(commands::decode_request(&serde_json::to_vec(&request)?)?)
}

fn inline_destination(command: &Command) -> Option<&Path> {
    match command {
        Command::Timeline(Timeline::ExportFrame { out, .. }) => out.as_deref(),
        Command::Timeline(
            Timeline::ExportEdl(args)
            | Timeline::ExportOtio(args)
            | Timeline::ExportFcp7(args)
            | Timeline::ExportFcpxml(args)
            | Timeline::ExportAaf(args)
            | Timeline::ExportOmf(args),
        ) => args.out.as_deref(),
        Command::Timeline(Timeline::ExportCaptions { out, .. })
        | Command::Interchange(Interchange::ExportAle { out, .. })
        | Command::Chapters(Chapters::Export { out, .. })
        | Command::Previews(
            Previews::Observe { out, .. }
            | Previews::ObserveTimeline { out, .. }
            | Previews::Scope { out, .. }
            | Previews::ObserveAudio { out, .. },
        ) => out.as_deref(),
        _ => None,
    }
}

async fn save_inline_response(client: &NativeClient, request: Request, path: &Path) -> Result<()> {
    let response = client.request(&request).await?;
    if response.ok {
        let saved = (|| {
            let value = response.result.as_ref().ok_or_else(|| {
                DomainError::new("INVALID_RESPONSE", "Inline document result is missing")
            })?;
            let document = nw_domain::download::inline_document(&request.command.id, value)?
                .ok_or_else(|| {
                    if request.command.id == nw_domain::projects::captions::EXPORT {
                        DomainError::new(
                            "CAPTIONS_EMPTY",
                            "The selected sequence has no cues to save",
                        )
                    } else {
                        DomainError::new("INVALID_RESPONSE", "The response has no inline document")
                    }
                })?;
            nw_platform::download::save_verified_document(path, &document.bytes, &document.sha256)
        })();
        if let Err(error) = saved {
            return crate::print_response_value(Response::error(&request.request_id, error));
        }
    }
    crate::print_response_value(response)
}

pub async fn run(client: &NativeClient, command: Command) -> Result<()> {
    if let Command::Jobs(Jobs::Wait {
        id,
        timeout_seconds,
    }) = &command
    {
        return wait_job(client, id, *timeout_seconds).await;
    }
    if let Command::Batches(Batches::Wait { id }) = &command {
        return wait_batch(client, id).await;
    }
    let destination = inline_destination(&command).map(Path::to_path_buf);
    let preview = preview_export::destination(&command).map(Path::to_path_buf);
    match prepare(command) {
        Ok(request) => {
            if let Some(path) = preview {
                return preview_export::save_response(client, request, &path).await;
            }
            if let Some(path) = destination {
                return save_inline_response(client, request, &path).await;
            }
            print_response(client, request).await
        }
        Err(error) => {
            let public = error
                .downcast_ref::<DomainError>()
                .cloned()
                .unwrap_or_else(|| {
                    DomainError::new(
                        "CLI_INPUT_ERROR",
                        "CLI input document or native path is unavailable",
                    )
                });
            println!(
                "{}",
                serde_json::to_string_pretty(&Response::error("human-cli", public))?
            );
            Err(error)
        }
    }
}

async fn wait_job(client: &NativeClient, id: &str, timeout_seconds: u32) -> Result<()> {
    use nw_domain::records::JobState;
    let deadline =
        tokio::time::Instant::now() + std::time::Duration::from_secs(u64::from(timeout_seconds));
    let outcome = async {
        loop {
            let mut response = client
                .request(&query("jobs.inspect", json!({"id":id})))
                .await?;
            if !response.ok {
                let error = response.error.clone().unwrap_or_else(|| {
                    DomainError::new("OBJECT_NOT_FOUND", "Job observation is unavailable")
                });
                response.error = Some(error);
                return Ok::<_, anyhow::Error>(response);
            }
            let observation = response.result.as_ref().ok_or_else(|| {
                DomainError::new("INVALID_RECORD", "Job observation omitted its result")
            })?;
            if observation.get("envelope_version").is_some()
                || observation.get("payload_kind").is_some()
            {
                if !matches!(
                    (
                        observation["envelope_version"].as_u64(),
                        observation["payload_kind"].as_str()
                    ),
                    (Some(1), Some("media_job_v1")) | (Some(2), Some("media_job_v2"))
                ) || observation["id"] != id
                {
                    return Err(DomainError::new(
                        "INVALID_RECORD",
                        "Media job observation identity differs",
                    )
                    .into());
                }
                let state: nw_domain::media_execution::MediaJobState =
                    commands::parse(observation["state"].clone())?;
                if state.terminal() {
                    let error = match state {
                        nw_domain::media_execution::MediaJobState::Succeeded => None,
                        nw_domain::media_execution::MediaJobState::Cancelled => Some(
                            DomainError::new("CANCELLED", "Accepted media job was cancelled"),
                        ),
                        _ => Some(DomainError::new(
                            observation["error"]["code"]
                                .as_str()
                                .unwrap_or("JOB_FAILED"),
                            "Accepted media job did not succeed",
                        )),
                    };
                    response.ok = error.is_none();
                    response.error = error;
                    return Ok(response);
                }
                tracing::debug!(job_id = id, ?state, "job.wait.progress");
                tokio::time::sleep(std::time::Duration::from_millis(500)).await;
                continue;
            }
            let job: nw_domain::views::JobView = commands::parse(observation.clone())?;
            if job.state.terminal() {
                let error = match job.state {
                    JobState::Succeeded => None,
                    JobState::Cancelled => {
                        Some(DomainError::new("CANCELLED", "Accepted job was cancelled"))
                    }
                    JobState::Skipped => Some(DomainError::new(
                        "CAPABILITY_UNAVAILABLE",
                        "Job was skipped and produced no verified output",
                    )),
                    _ => Some(match job.error {
                        Some(error) => DomainError::new(
                            &error.code,
                            error
                                .message
                                .unwrap_or_else(|| "Accepted job did not succeed".into()),
                        ),
                        None => DomainError::new("JOB_FAILED", "Accepted job did not succeed"),
                    }),
                };
                response.ok = error.is_none();
                response.error = error.clone();
                return Ok(response);
            }
            tracing::debug!(job_id = id, state = ?job.state, "job.wait.progress");
            tokio::time::sleep(std::time::Duration::from_millis(500)).await;
        }
    };
    let error: anyhow::Error = tokio::select! {
        result = outcome => match result {
            Ok(response) => {
                let error = response.error.clone();
                println!("{}", serde_json::to_string_pretty(&response)?);
                return error.map_or(Ok(()), |error| Err(error.into()));
            }
            Err(error) => error,
        },
        _ = tokio::time::sleep_until(deadline) => DomainError::new("TIMEOUT", "Stopped waiting at the selected deadline; the accepted job remains owned by the worker").into(),
        signal = tokio::signal::ctrl_c() => {
            signal?;
            DomainError::new("CANCELLED", "Stopped waiting; the accepted job remains owned by the worker").into()
        }
    };
    let public = error
        .downcast_ref::<DomainError>()
        .cloned()
        .unwrap_or_else(|| {
            DomainError::new(
                "TRANSPORT_ERROR",
                "Job observation failed; accepted work remains owned by the worker",
            )
        });
    println!(
        "{}",
        serde_json::to_string_pretty(&Response::error("job-wait", public))?
    );
    Err(error)
}

async fn wait_batch(client: &NativeClient, id: &str) -> Result<()> {
    loop {
        let request = query("batches.inspect", json!({"id":id}));
        let mut response = tokio::select! {
            response = client.request(&request) => match response {
                Ok(response) => response,
                Err(error) => {
                    let public = error.downcast_ref::<DomainError>().cloned().unwrap_or_else(|| DomainError::new("TRANSPORT_ERROR", "Batch observation connection failed; accepted jobs remain owned by the worker"));
                    println!("{}", serde_json::to_string_pretty(&Response::error("batch-wait", public.clone()))?);
                    return Err(public.into());
                }
            },
            signal = tokio::signal::ctrl_c() => {
                signal?;
                let error = DomainError::new("CANCELLED", "Stopped waiting; accepted batch jobs continue");
                println!("{}", serde_json::to_string_pretty(&Response::error("batch-wait", error.clone()))?);
                return Err(error.into());
            }
        };
        if !response.ok {
            println!("{}", serde_json::to_string_pretty(&response)?);
            return Err(response
                .error
                .unwrap_or_else(|| DomainError::new("BATCH_UNAVAILABLE", "Batch inspection failed"))
                .into());
        }
        let result: nw_domain::batches::BatchResult =
            commands::parse(response.result.clone().ok_or_else(|| {
                DomainError::new("INVALID_BATCH", "Batch inspection omitted its result")
            })?)?;
        if result.complete {
            let error = if result.failed == 0 && result.interrupted == 0 && result.cancelled == 0 {
                None
            } else if result.failed == 0
                && result.interrupted == 0
                && result.succeeded == 0
                && result.cancelled > 0
            {
                Some(DomainError::new(
                    "CANCELLED",
                    "Batch cancellation completed without a published success",
                ))
            } else {
                Some(DomainError::new(
                    "PARTIAL_BATCH_FAILURE",
                    "Batch completed with failed, interrupted or cancelled candidates",
                ))
            };
            response.ok = error.is_none();
            response.error = error.clone();
            println!("{}", serde_json::to_string_pretty(&response)?);
            return error.map_or(Ok(()), |error| Err(error.into()));
        }
        tracing::debug!(
            batch_id = id,
            finished = result.finished,
            total = result.total,
            "batch.wait.progress"
        );
        tokio::select! {
            _ = tokio::time::sleep(std::time::Duration::from_millis(500)) => {}
            signal = tokio::signal::ctrl_c() => {
                signal?;
                let error = DomainError::new("CANCELLED", "Stopped waiting; accepted batch jobs continue");
                println!("{}", serde_json::to_string_pretty(&Response::error("batch-wait", error.clone()))?);
                return Err(error.into());
            }
        }
    }
}
#[cfg(test)]
#[path = "human/scene_notes_checks.rs"]
mod scene_notes_checks;
#[cfg(test)]
mod tests {
    use super::*;

    fn verify_asset_query_cli() {
        use clap::{Parser, error::ErrorKind};
        let project_id = "11111111-1111-4111-8111-111111111111";
        let bin = "11111111-1111-4111-8111-111111111112";
        let root = tempfile::tempdir().unwrap();
        let file = root.path().join("filter.json");
        let filter = json!({
            "conditions":[{"field":"name","operator":"contains","text":"Assembly"}],
            "match_all":true,"case_sensitive":false
        });
        std::fs::write(&file, serde_json::to_vec(&filter).unwrap()).unwrap();
        let base = [
            "numera-wiz",
            "assets",
            "query",
            "--project",
            project_id,
            "--revision",
            "4",
            "--bin",
            bin,
            "--filter",
            file.to_str().unwrap(),
            "--limit",
            "1",
        ];
        let parse = |tail: &[&str]| {
            crate::Args::try_parse_from(base.into_iter().chain(tail.iter().copied()))
        };
        let request = |args: crate::Args| {
            let Some(crate::Mode::Assets { command }) = args.command else {
                panic!("Expected typed asset query");
            };
            prepare(Command::Assets(command)).unwrap()
        };
        let fresh = request(parse(&["--replace-snapshot", "old-ticket"]).unwrap());
        assert_eq!(fresh.command.id, nw_domain::projects::asset_query::COMMAND);
        assert_eq!(
            fresh.params,
            json!({"revision":"4","bin_id":bin,"filter":filter,
                "limit":1,"cursor":null,"replace_snapshot":"old-ticket"})
        );
        assert_eq!(fresh.project.as_ref().unwrap().id, project_id);
        assert!(fresh.project.unwrap().expected_revision.is_none());
        assert!(fresh.replay_scope.is_none() && fresh.idempotency_key.is_none());
        let descending = request(parse(&["--descending", "--cursor", "opaque-cursor"]).unwrap());
        assert_eq!(descending.params["sort"], "name_desc");
        assert_eq!(descending.params["cursor"], "opaque-cursor");
        let sort_only = request(
            crate::Args::try_parse_from([
                "numera-wiz",
                "assets",
                "query",
                "--project",
                project_id,
                "--bin",
                bin,
                "--descending",
            ])
            .unwrap(),
        );
        assert_eq!(sort_only.params["sort"], "name_desc");
        assert!(sort_only.params["filter"].is_null());
        assert_eq!(
            crate::Args::try_parse_from([
                "numera-wiz",
                "assets",
                "query",
                "--project",
                project_id,
                "--descending"
            ])
            .err()
            .map(|error| error.kind()),
            Some(ErrorKind::MissingRequiredArgument)
        );
        let preset_id = "11111111-1111-4111-8111-111111111113";
        let restored = request(
            crate::Args::try_parse_from([
                "numera-wiz",
                "assets",
                "query",
                "--project",
                project_id,
                "--bin",
                bin,
                "--preset",
                preset_id,
                "--revision",
                "4",
            ])
            .unwrap(),
        );
        assert_eq!(restored.params["preset_id"], preset_id);
        assert_eq!(restored.params["revision"], "4");
        assert_eq!(
            parse(&["--preset", preset_id])
                .err()
                .map(|error| error.kind()),
            Some(ErrorKind::ArgumentConflict)
        );
        let options_file = root.path().join("options.json");
        std::fs::write(
            &options_file,
            serde_json::to_vec(&json!({"filter":filter,"sort":"name_desc"})).unwrap(),
        )
        .unwrap();
        let save = request(
            crate::Args::try_parse_from([
                "numera-wiz",
                "assets",
                "view-presets",
                "save",
                "--name",
                "Assemblies",
                "--expected-revision",
                "0",
                "--options",
                options_file.to_str().unwrap(),
                "--replay-scope",
                "scope",
                "--idempotency-key",
                "assemblies",
            ])
            .unwrap(),
        );
        assert_eq!(save.command.id, nw_domain::projects::asset_presets::SAVE);
        assert_eq!(save.params["options"]["sort"], "name_desc");
        assert_eq!(save.idempotency_key.as_deref(), Some("assemblies"));
        assert!(save.project.is_none());
        for (verb, name, revision, expected) in [
            (
                "rename",
                &["--name", "Cut review"][..],
                "1",
                nw_domain::projects::asset_presets::RENAME,
            ),
            (
                "remove",
                &[][..],
                "2",
                nw_domain::projects::asset_presets::REMOVE,
            ),
        ] {
            let edited = request(
                crate::Args::try_parse_from(
                    [
                        "numera-wiz",
                        "assets",
                        "view-presets",
                        verb,
                        "--preset",
                        preset_id,
                        "--expected-revision",
                        revision,
                        "--replay-scope",
                        "scope",
                        "--idempotency-key",
                        verb,
                    ]
                    .into_iter()
                    .chain(name.iter().copied()),
                )
                .unwrap(),
            );
            assert_eq!(edited.command.id, expected);
            assert_eq!(edited.params["preset_id"], preset_id);
            assert_eq!(edited.params["expected_revision"], revision);
            assert_eq!(edited.idempotency_key.as_deref(), Some(verb));
            assert!(edited.project.is_none());
        }
        let next = request(parse(&["--cursor", "opaque-cursor"]).unwrap());
        assert_eq!(
            next.params,
            json!({"revision":"4","bin_id":bin,"filter":filter,
                "limit":1,"cursor":"opaque-cursor"})
        );
        assert_eq!(
            parse(&[
                "--cursor",
                "opaque-cursor",
                "--replace-snapshot",
                "old-ticket"
            ])
            .err()
            .map(|error| error.kind()),
            Some(ErrorKind::ArgumentConflict)
        );
    }

    fn verify_relink_cli() {
        use clap::Parser;
        #[derive(Parser)]
        struct AssetCli {
            #[command(subcommand)]
            command: Assets,
        }
        use nw_domain::projects::relink as model;
        let project = "11111111-1111-4111-8111-111111111111";
        let source = "11111111-1111-4111-8111-111111111112";
        let original = "11111111-1111-4111-8111-111111111113";
        let candidate = "11111111-1111-4111-8111-111111111114";
        let review_request = AssetCli::try_parse_from([
            "numera-wiz",
            "relink-review",
            "--project",
            project,
            "--revision",
            "4",
            "--source",
            source,
            "--candidate-asset",
            candidate,
        ])
        .unwrap();
        let review_request = prepare(Command::Assets(review_request.command)).unwrap();
        assert_eq!(review_request.command.id, model::REVIEW);
        assert_eq!(
            review_request.params,
            json!({"source_id":source,"candidate_asset_id":candidate,"revision":"4"})
        );
        assert!(
            review_request
                .project
                .as_ref()
                .unwrap()
                .expected_revision
                .is_none()
        );
        let root = tempfile::tempdir().unwrap();
        let file = root.path().join("relink-review.json");
        let proof = "cd".repeat(32);
        let report = json!({"schema_version":1,"project_id":project,"revision":"4","source_id":source,
            "original_asset_id":original,"candidate_asset_id":candidate,"stream_index":7,"media_kind":"video",
            "content_sha256":"ab".repeat(32),"probe_sha256":"ef".repeat(32),"affected_clip_ids":[],"review_sha256":proof});
        std::fs::write(
            &file,
            serde_json::to_vec(&Response::success(&review_request.request_id, report)).unwrap(),
        )
        .unwrap();
        let request = |revision| {
            AssetCli::try_parse_from([
                "numera-wiz",
                "relink",
                "--project",
                project,
                "--expected-revision",
                revision,
                "--review",
                file.to_str().unwrap(),
                "--replay-scope",
                "retained-scope",
                "--idempotency-key",
                "relink-once",
            ])
            .unwrap()
        };
        assert!(prepare(Command::Assets(request("5").command)).is_err());
        let accepted = prepare(Command::Assets(request("4").command)).unwrap();
        assert_eq!(accepted.command.id, model::APPLY);
        assert_eq!(
            accepted.params,
            json!({"source_id":source,"candidate_asset_id":candidate,"review_sha256":proof})
        );
        assert_eq!(
            accepted.project.unwrap().expected_revision.as_deref(),
            Some("4")
        );
    }
    #[test]
    fn durable_cli_retry_keeps_identity_and_never_allocates_a_fresh_scope() {
        viewport::exercise_command_line();
        projects::exercise_markers();
        scene_notes_checks::verify();
        verify_asset_query_cli();
        verify_relink_cli();
        let make = || {
            Command::Jobs(Jobs::Submit {
                plan: "reviewed-plan".into(),
                plan_hash: "ab".repeat(32),
                identity: MutationIdentity {
                    replay_scope: "retained-scope".into(),
                    idempotency_key: "same-operation".into(),
                    request_id: None,
                },
            })
        };
        let first = prepare(make()).unwrap();
        let second = prepare(make()).unwrap();
        assert_eq!(first.request_id, second.request_id);
        assert_eq!(first.replay_scope.as_deref(), Some("retained-scope"));
        assert_eq!(first.idempotency_key.as_deref(), Some("same-operation"));
        assert_eq!(first.params, second.params);
        let wait = prepare(Command::Jobs(Jobs::Wait {
            id: "accepted-job".into(),
            timeout_seconds: 30,
        }))
        .unwrap();
        assert_eq!(wait.command.id, "jobs.inspect");
        assert_eq!(wait.params, json!({"id":"accepted-job"}));
        assert!(wait.idempotency_key.is_none() && wait.replay_scope.is_none());
        use clap::Parser;
        #[derive(Parser)]
        struct ProjectCli {
            #[command(subcommand)]
            command: Projects,
        }
        let id = "11111111-1111-4111-8111-111111111111";
        let scope = prepare(Command::Previews(Previews::Scope {
            project: id.into(),
            sequence: id.into(),
            revision: "7".into(),
            at: "1/25".into(),
            kind: SignalScope::Vectorscope,
            generation: 3,
            out: None,
        }))
        .unwrap();
        assert_eq!(scope.command.id, nw_domain::scopes::COMMAND);
        let levels = prepare(Command::Previews(Previews::SignalStatistics {
            project: id.into(),
            sequence: id.into(),
            revision: "7".into(),
            at: "1/25".into(),
            generation: 4,
        }))
        .unwrap();
        assert_eq!(levels.command.id, nw_domain::scopes::STATISTICS_COMMAND);
        assert_eq!(levels.project.unwrap().id, id);
        assert_eq!(
            levels.params,
            json!({
                "sequence_id":id,"revision":"7","at":{"num":"1","den":"25"},"generation":4,
            })
        );
        assert_eq!(scope.project.unwrap().id, id);
        assert_eq!(
            scope.params,
            json!({
                "sequence_id":id,"revision":"7","at":{"num":"1","den":"25"},
                "kind":"chroma_vectorscope","generation":3,
            })
        );
        bin_rename_tests::exercise(id);
        let inspected = ProjectCli::try_parse_from(["test", "inspect", "--project", id]).unwrap();
        let inspected = prepare(Command::Projects(inspected.command)).unwrap();
        assert_eq!(inspected.command.id, "projects.inspect");
        assert_eq!(inspected.project.as_ref().unwrap().id, id);
        assert!(
            serde_json::to_value(&inspected).unwrap()["project"]
                .get("expected_revision")
                .is_none()
        );
        let filtered = ProjectCli::try_parse_from([
            "test",
            "inspect",
            "--project",
            id,
            "--projection",
            "bin_page",
            "--bin",
            id,
            "--query",
            "ÉDiT",
        ])
        .unwrap();
        let filtered = prepare(Command::Projects(filtered.command)).unwrap();
        assert_eq!(filtered.command.id, "projects.inspect");
        assert_eq!(filtered.params["query"], "ÉDiT");
        assert_eq!(filtered.params["bin_id"], id);
        #[derive(Parser)]
        struct AssetsCli {
            #[command(subcommand)]
            command: Assets,
        }
        let directory = tempfile::tempdir().unwrap();
        let filter_path = directory.path().join("filter.json");
        let criteria = json!({
            "conditions":[{"field":"name","operator":"equals","text":"نمای اصلی"}],
            "match_all":true,"case_sensitive":true,
        });
        std::fs::write(&filter_path, serde_json::to_vec(&criteria).unwrap()).unwrap();
        let advanced = AssetsCli::try_parse_from([
            "test",
            "query",
            "--project",
            id,
            "--revision",
            "3",
            "--bin",
            id,
            "--filter",
            filter_path.to_str().unwrap(),
        ])
        .unwrap();
        let advanced = prepare(Command::Assets(advanced.command)).unwrap();
        assert_eq!(
            advanced.command.id,
            nw_domain::projects::asset_query::COMMAND
        );
        assert_eq!(advanced.project.as_ref().unwrap().id, id);
        assert_eq!(advanced.params["bin_id"], id);
        assert_eq!(advanced.params["revision"], "3");
        assert_eq!(advanced.params["filter"], criteria);
        assert!(advanced.params.get("project_id").is_none());
        #[derive(Parser)]
        struct ClipCli {
            #[command(subcommand)]
            command: Clips,
        }
        let crop = ClipCli::try_parse_from([
            "test",
            "add-crop",
            "--project",
            id,
            "--expected-revision",
            "4",
            "--clip",
            id,
            "--left-basis-points",
            "2500",
            "--top-basis-points",
            "1250",
            "--replay-scope",
            "retained-scope",
            "--idempotency-key",
            "crop-1",
        ])
        .unwrap();
        let crop = prepare(Command::Clips(crop.command)).unwrap();
        assert_eq!(crop.command.id, "effects.add");
        assert_eq!(
            crop.params,
            json!({
                "clip_id":id, "effect":{"capability_id":"nw.video.mask.crop","bypass":false,
                    "margins":{"left_basis_points":2500,"top_basis_points":1250,"right_basis_points":0,"bottom_basis_points":0}},
            })
        );
        let transform = ClipCli::try_parse_from([
            "test",
            "add-transform",
            "--project",
            id,
            "--expected-revision",
            "4",
            "--clip",
            id,
            "--rotation",
            "clockwise-90",
            "--vertical-basis-points",
            "-1250",
            "--replay-scope",
            "retained-scope",
            "--idempotency-key",
            "transform-1",
        ])
        .unwrap();
        let transform = prepare(Command::Clips(transform.command)).unwrap();
        assert_eq!(transform.command.id, "effects.add");
        assert_eq!(
            transform.params,
            json!({
                "clip_id":id, "effect":{"capability_id":"nw.video.geometry.transform","bypass":false,
                    "placement":{"rotation":"clockwise_90","horizontal_basis_points":0,"vertical_basis_points":-1250}},
            })
        );
        let monochrome = ClipCli::try_parse_from([
            "test",
            "add-monochrome",
            "--project",
            id,
            "--expected-revision",
            "4",
            "--clip",
            id,
            "--replay-scope",
            "retained-scope",
            "--idempotency-key",
            "monochrome-1",
        ])
        .unwrap();
        let monochrome = prepare(Command::Clips(monochrome.command)).unwrap();
        assert_eq!(monochrome.command.id, "effects.add");
        assert_eq!(
            monochrome.params,
            json!({"clip_id":id,"effect":{"capability_id":"nw.video.color.monochrome",
                "method":"luminance_matrix","signal_domain":"srgb8","bypass":false}})
        );
        let posterize = |levels| {
            ClipCli::try_parse_from([
                "test",
                "add-posterize",
                "--project",
                id,
                "--expected-revision",
                "4",
                "--clip",
                id,
                "--levels",
                levels,
                "--replay-scope",
                "retained-scope",
                "--idempotency-key",
                "posterize-1",
            ])
        };
        assert!(posterize("1").is_err());
        assert!(posterize("256").is_err());
        let posterize = prepare(Command::Clips(posterize("7").unwrap().command)).unwrap();
        assert_eq!(posterize.command.id, "effects.add");
        assert_eq!(
            posterize.params,
            json!({"clip_id":id,"effect":{"capability_id":"nw.video.color.posterize",
                "signal_domain":"rgb8","levels":7,"bypass":false}})
        );
        let gamma = |exponent| {
            ClipCli::try_parse_from([
                "test",
                "add-gamma",
                "--project",
                id,
                "--expected-revision",
                "4",
                "--clip",
                id,
                "--exponent-tenths",
                exponent,
                "--replay-scope",
                "retained-scope",
                "--idempotency-key",
                "gamma-1",
            ])
        };
        assert!(gamma("0").is_err());
        assert!(gamma("29").is_err());
        let gamma = prepare(Command::Clips(gamma("20").unwrap().command)).unwrap();
        assert_eq!(gamma.command.id, "effects.add");
        assert_eq!(
            gamma.params,
            json!({"clip_id":id,"effect":{"capability_id":"nw.video.color.gamma",
                "signal_domain":"rgb8","exponent_tenths":20,"bypass":false}})
        );
        let levels = |midpoint| {
            ClipCli::try_parse_from([
                "test",
                "add-levels",
                "--project",
                id,
                "--expected-revision",
                "4",
                "--clip",
                id,
                "--input-black",
                "20",
                "--input-white",
                "200",
                "--output-black",
                "12",
                "--output-white",
                "230",
                "--gamma-hundredths",
                midpoint,
                "--replay-scope",
                "retained-scope",
                "--idempotency-key",
                "levels-1",
            ])
        };
        assert!(levels("9").is_err());
        assert!(levels("1001").is_err());
        let levels = prepare(Command::Clips(levels("200").unwrap().command)).unwrap();
        assert_eq!(levels.command.id, "effects.add");
        assert_eq!(
            levels.params,
            json!({"clip_id":id,"effect":{"capability_id":"nw.video.color.levels",
                "signal_domain":"rgb8","bypass":false,
                "settings":{"input_black":20,"input_white":200,"output_black":12,
                    "output_white":230,"gamma_hundredths":200}}})
        );
        let tint = |black_rgb| {
            ClipCli::try_parse_from([
                "test",
                "add-tint",
                "--project",
                id,
                "--expected-revision",
                "4",
                "--clip",
                id,
                "--black-rgb",
                black_rgb,
                "--white-rgb",
                "E0C0A0",
                "--amount-basis-points",
                "2500",
                "--replay-scope",
                "retained-scope",
                "--idempotency-key",
                "tint-1",
            ])
        };
        assert!(tint("1020").is_err());
        assert!(tint("GG2040").is_err());
        let tint = prepare(Command::Clips(tint("102040").unwrap().command)).unwrap();
        assert_eq!(tint.command.id, "effects.add");
        assert_eq!(
            tint.params,
            json!({"clip_id":id,"effect":{"capability_id":"nw.video.color.two_color_tint",
                "bypass":false,"settings":{"black_rgb":[16,32,64],"white_rgb":[224,192,160],
                    "amount_basis_points":2500}}})
        );
        let matrix = |red| {
            ClipCli::try_parse_from([
                "test",
                "add-channel-mix",
                "--project",
                id,
                "--expected-revision",
                "4",
                "--clip",
                id,
                "--red",
                red,
                "--green=-10000,10000,0,-500",
                "--blue",
                "0,0,20000,-2500",
                "--monochrome",
                "--replay-scope",
                "retained-scope",
                "--idempotency-key",
                "channel-mix-1",
            ])
        };
        assert!(matrix("5000,3500,1500").is_err());
        assert!(prepare(Command::Clips(matrix("20001,0,0,0").unwrap().command)).is_err());
        let matrix = prepare(Command::Clips(
            matrix("5000,3500,1500,1250").unwrap().command,
        ))
        .unwrap();
        assert_eq!(matrix.command.id, "effects.add");
        assert_eq!(
            matrix.params,
            json!({"clip_id":id,"effect":{"capability_id":"nw.video.color.channel_matrix",
                "signal_domain":"rgb8","bypass":false,
                "settings":{"red":[5000,3500,1500,1250],"green":[-10000,10000,0,-500],
                    "blue":[0,0,20000,-2500],"monochrome":true}}})
        );
        let make_move = || {
            ClipCli::try_parse_from([
                "test",
                "move",
                "--project",
                id,
                "--expected-revision",
                "4",
                "--clip",
                id,
                "--delta",
                "-1/4",
                "--replay-scope",
                "retained-scope",
                "--idempotency-key",
                "same-move",
            ])
            .unwrap()
            .command
        };
        let moved = prepare(Command::Clips(make_move())).unwrap();
        let retry = prepare(Command::Clips(make_move())).unwrap();
        assert_eq!(moved.structural_digest(), retry.structural_digest());
        assert_eq!(moved.request_id, retry.request_id);
        assert_eq!(
            moved.project.as_ref().unwrap().expected_revision.as_deref(),
            Some("4")
        );
        assert_eq!(moved.params["delta"], json!({"num":"-1","den":"4"}));
        projects::verify_move_destination();
        let listed = ProjectCli::try_parse_from([
            "test",
            "list",
            "--limit",
            "64",
            "--replace-snapshot",
            "old-ticket",
        ])
        .unwrap();
        let listed = prepare(Command::Projects(listed.command)).unwrap();
        assert_eq!(listed.command.id, "projects.list");
        assert_eq!(
            listed.params,
            json!({"limit":64,"cursor":null,"replace_snapshot":"old-ticket"})
        );
        assert!(listed.project.is_none());
        assert!(listed.replay_scope.is_none() && listed.idempotency_key.is_none());
        let continued = ProjectCli::try_parse_from([
            "test",
            "list",
            "--limit",
            "1",
            "--cursor",
            "retained-cursor",
        ])
        .unwrap();
        assert_eq!(
            prepare(Command::Projects(continued.command))
                .unwrap()
                .params,
            json!({"limit":1,"cursor":"retained-cursor","replace_snapshot":null})
        );
        assert!(
            ProjectCli::try_parse_from([
                "test",
                "list",
                "--cursor",
                "retained-cursor",
                "--replace-snapshot",
                "old-ticket",
            ])
            .is_err()
        );
        assert!(ProjectCli::try_parse_from(["test", "list", "--project", id]).is_err());
        let partner = "22222222-2222-4222-8222-222222222222";
        let make_link = || {
            ClipCli::try_parse_from([
                "test",
                "link",
                "--project",
                id,
                "--expected-revision",
                "5",
                "--clip",
                id,
                "--clip",
                partner,
                "--replay-scope",
                "retained-scope",
                "--idempotency-key",
                "same-link",
                "--request-id",
                "supplied-link-request",
            ])
            .unwrap()
            .command
        };
        let linked = prepare(Command::Clips(make_link())).unwrap();
        let retry = prepare(Command::Clips(make_link())).unwrap();
        assert_eq!(linked.command.id, "clips.link");
        assert_eq!(linked.command.version, 1);
        assert_eq!(linked.project.as_ref().unwrap().id, id);
        assert_eq!(
            linked
                .project
                .as_ref()
                .unwrap()
                .expected_revision
                .as_deref(),
            Some("5")
        );
        assert_eq!(
            linked.params,
            json!({"clip_ids":[id,partner],"link_policy":"expand"})
        );
        assert_eq!(linked.request_id, "supplied-link-request");
        assert_eq!(linked.replay_scope.as_deref(), Some("retained-scope"));
        assert_eq!(linked.idempotency_key.as_deref(), Some("same-link"));
        assert_eq!(linked.request_id, retry.request_id);
        assert_eq!(linked.structural_digest(), retry.structural_digest());
        assert!(
            ClipCli::try_parse_from([
                "test",
                "link",
                "--project",
                id,
                "--expected-revision",
                "5",
                "--replay-scope",
                "retained-scope",
                "--idempotency-key",
                "no-clip",
            ])
            .is_err()
        );

        let make_unlink = || {
            ClipCli::try_parse_from([
                "test",
                "unlink",
                "--project",
                id,
                "--expected-revision",
                "6",
                "--clip",
                id,
                "--clip",
                partner,
                "--replay-scope",
                "retained-scope",
                "--idempotency-key",
                "same-unlink",
                "--request-id",
                "supplied-unlink-request",
            ])
            .unwrap()
            .command
        };
        let unlinked = prepare(Command::Clips(make_unlink())).unwrap();
        let retry = prepare(Command::Clips(make_unlink())).unwrap();
        assert_eq!(unlinked.command.id, "clips.unlink");
        assert_eq!(unlinked.command.version, 1);
        assert_eq!(unlinked.project.as_ref().unwrap().id, id);
        assert_eq!(
            unlinked
                .project
                .as_ref()
                .unwrap()
                .expected_revision
                .as_deref(),
            Some("6")
        );
        assert_eq!(
            unlinked.params,
            json!({"clip_ids":[id,partner],"link_policy":"expand"})
        );
        assert_eq!(unlinked.request_id, "supplied-unlink-request");
        assert_eq!(unlinked.replay_scope.as_deref(), Some("retained-scope"));
        assert_eq!(unlinked.idempotency_key.as_deref(), Some("same-unlink"));
        assert_eq!(unlinked.request_id, retry.request_id);
        assert_eq!(unlinked.structural_digest(), retry.structural_digest());
        assert_ne!(unlinked.structural_digest(), linked.structural_digest());
        assert!(
            ClipCli::try_parse_from([
                "test",
                "unlink",
                "--project",
                id,
                "--expected-revision",
                "6",
                "--replay-scope",
                "retained-scope",
                "--idempotency-key",
                "no-unlink-clip",
            ])
            .is_err()
        );
        verify_inline_destinations(id);
        super::preview_export::tests::verify_preview_destinations();
    }

    fn verify_inline_destinations(id: &str) {
        use clap::Parser;
        let parse =
            |arguments: Vec<&str>| match crate::Args::try_parse_from(arguments).unwrap().command {
                Some(crate::Mode::Previews { command }) => Command::Previews(command),
                Some(crate::Mode::Chapters { command }) => Command::Chapters(command),
                Some(crate::Mode::Interchange { command }) => Command::Interchange(command),
                _ => panic!("Expected an inline document command"),
            };
        let cases: &[(&[&str], &str, &str)] = &[
            (
                &[
                    "test", "previews", "observe", "--asset", id, "--stream", "0",
                ],
                nw_domain::preview::OBSERVE_COMMAND,
                "source.png",
            ),
            (
                &[
                    "test",
                    "previews",
                    "observe-timeline",
                    "--project",
                    id,
                    "--sequence",
                    id,
                    "--revision",
                    "4",
                    "--at",
                    "1/4",
                ],
                nw_domain::preview::OBSERVE_COMMAND,
                "timeline.png",
            ),
            (
                &[
                    "test",
                    "previews",
                    "observe-audio",
                    "--asset",
                    id,
                    "--stream",
                    "1",
                    "--start-sample",
                    "0",
                    "--end-sample",
                    "20",
                    "--sample-rate",
                    "48000",
                    "--channel-layout",
                    "mono",
                ],
                nw_domain::preview::OBSERVE_COMMAND,
                "audio.wav",
            ),
            (
                &["test", "chapters", "export", "--asset", id],
                "chapters.export",
                "chapters.ffmetadata",
            ),
            (
                &["test", "interchange", "export-ale", "--asset", id],
                "interchange.ale.export",
                "interchange.ale",
            ),
        ];
        for &(arguments, id, filename) in cases {
            let ordinary = parse(arguments.to_vec());
            let destination = parse([arguments, &["--out", filename]].concat());
            assert!(inline_destination(&ordinary).is_none());
            assert_eq!(inline_destination(&destination), Some(Path::new(filename)));
            let ordinary = prepare(ordinary).unwrap();
            let destination = prepare(destination).unwrap();
            assert_eq!(destination.command.id, id);
            assert_eq!(
                destination.structural_digest(),
                ordinary.structural_digest()
            );
        }
    }
}
