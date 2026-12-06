//! Media and observation CLI options.
use super::*;

#[derive(Clone, Copy, clap::ValueEnum)]
pub enum PreviewGpuProfile {
    H264,
    HevcMain,
    #[value(name = "hevc-main10")]
    HevcMain10,
    Av1Main,
    #[value(name = "av1-main10")]
    Av1Main10,
}

impl From<PreviewGpuProfile> for nw_domain::preview::nvdec::Profile {
    fn from(profile: PreviewGpuProfile) -> Self {
        match profile {
            PreviewGpuProfile::H264 => Self::H264Matroska,
            PreviewGpuProfile::HevcMain => Self::HevcMainMatroska,
            PreviewGpuProfile::HevcMain10 => Self::HevcMain10Matroska,
            PreviewGpuProfile::Av1Main => Self::Av1MainMatroska,
            PreviewGpuProfile::Av1Main10 => Self::Av1Main10Matroska,
        }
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
    /// Prepare an inventory of one registered probe.
    Report {
        #[arg(long)]
        asset: String,
        #[arg(long, value_parser = ["html", "text", "json"], default_value = "html")]
        format: String,
        #[arg(long)]
        out: Option<PathBuf>,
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
    /// Review SDR video export from a typed encode document.
    ///
    /// For verified CPU mirror select compute.mode=cpu_verified and
    /// compute.objective=h264_sdr_mirror_v1. See the CLI manual for input limits.
    ///
    /// The Windows x64 profile h264_nvenc_cqp18_cuda_transpose requires ordered
    /// filter and encode stages, clockwise rotation and a 192×128 progressive
    /// H.264 High Matroska source at 24 fps.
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
    /// Review an ordered sample edit for one original signed 16-bit PCM or FLAC stream.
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
        /// Require the reviewed NVIDIA decode profile on this exact GPU UUID.
        #[arg(long, value_name = "GPU-UUID")]
        gpu_device: Option<String>,
        /// Select the reviewed NVIDIA source profile. Defaults to h264.
        #[arg(long, requires = "gpu_device", value_enum)]
        gpu_profile: Option<PreviewGpuProfile>,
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
    /// Measure five source percentages and prepare a verified PNG contact sheet.
    ContactSheet {
        #[arg(long)]
        asset: String,
        #[arg(long)]
        stream_index: u32,
        #[arg(long)]
        out: Option<PathBuf>,
    },
    /// Extract one original PNG or JPEG cover from a registered Matroska or MP4-family file.
    ExtractCover {
        #[arg(long)]
        asset: String,
        #[arg(long)]
        stream_index: u32,
        #[arg(long)]
        out: Option<PathBuf>,
    },
    /// Review adding a registered PNG or JPEG cover to a new Matroska or MP4 output.
    AddCover {
        #[arg(long)]
        asset: String,
        #[arg(long)]
        image: String,
        #[arg(long)]
        out: PathBuf,
    },
    /// Review removing the original trailing cover in a supported Matroska or MP4 source.
    RemoveCover {
        #[arg(long)]
        asset: String,
        #[arg(long)]
        stream_index: u32,
        #[arg(long)]
        out: PathBuf,
    },
    /// Review replacing the original trailing cover in a supported Matroska or MP4 source.
    ReplaceCover {
        #[arg(long)]
        asset: String,
        #[arg(long)]
        stream_index: u32,
        #[arg(long)]
        image: String,
        #[arg(long)]
        out: PathBuf,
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
        #[arg(long, allow_hyphen_values = true)]
        start: String,
        #[arg(long, allow_hyphen_values = true)]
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
        /// Verify the published H.264 mirror from this completed strict NVIDIA job.
        #[arg(long, value_name = "JOB_ID", conflicts_with_all = ["force", "devices"])]
        h264_mirror_job: Option<String>,
        /// Compare these exact retained CPU and NVIDIA plan references against the mirror job.
        #[arg(long, value_name = "FILE", requires = "h264_mirror_job")]
        h264_mirror_pair: Option<PathBuf>,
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
    /// Read the registered declarations for one original timed video stream.
    Inspect {
        #[arg(long)]
        asset: String,
        #[arg(long)]
        stream: u32,
    },
    /// Estimate range evidence from original decoded YUV samples.
    Estimate {
        #[arg(long)]
        asset: String,
        #[arg(long)]
        stream: u32,
        #[arg(long, default_value_t = 30)]
        stride: u16,
    },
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
    /// Review a signal-only AVC sample aspect ratio change on one Matroska stream.
    PatchSar {
        #[arg(long)]
        asset: String,
        #[arg(long)]
        out: PathBuf,
        #[arg(long)]
        stream: u32,
        #[arg(long, value_name = "NUM/DEN")]
        sar: String,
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
