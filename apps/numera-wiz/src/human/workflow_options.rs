//! Asset, job and batch CLI options.
use super::*;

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
    /// Read the original timecode tag committed to one picture occurrence.
    Timecode {
        #[arg(long)]
        project: String,
        #[arg(long)]
        revision: String,
        #[arg(long)]
        clip: String,
    },
    /// Set or reset the start timecode for one registered project source.
    UpdateTimecode {
        #[command(flatten)]
        context: projects::WriteContext,
        #[arg(long)]
        source: String,
        #[arg(long)]
        asset: String,
        /// HH:MM:SS:FF, HH:MM:SS;FF, or a zero-based frame count since midnight.
        #[arg(long, required_unless_present = "reset", conflicts_with = "reset")]
        start: Option<String>,
        /// Exact declared rational rate of the original stream, such as 30000/1001.
        #[arg(long, required_unless_present = "reset", conflicts_with = "reset")]
        rate: Option<String>,
        /// Interpret a numeric --start as a drop-frame frame count.
        #[arg(long, requires = "start", conflicts_with = "reset")]
        drop_frame: bool,
        #[arg(long, conflicts_with = "reset")]
        tape: Option<String>,
        /// Remove the project interpretation and show the original metadata again.
        #[arg(long)]
        reset: bool,
    },
    /// Check registered originals for explicitly selected project source bindings.
    ScanAvailability {
        #[arg(long)]
        project: String,
        #[arg(long)]
        revision: String,
        #[arg(long = "source", required = true)]
        source_ids: Vec<String>,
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
        /// Allow replacement of this exact output after reviewing the plan.
        #[arg(long)]
        replace_reviewed: bool,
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
    /// Review one original stream for Matroska or standalone SubRip packet copy.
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
    /// Submit an exact reviewed MediaV1 or MediaV2 JSON plan as a durable job.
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
