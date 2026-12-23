//! GPU acceleration CLI subcommands shared by `Numera-Wiz` and `Numera-Wiz-cli`.
use super::*;
use nw_domain::gpu_accel::{
    GpuBackend, GpuBenchmarkCodec, GpuBenchmarkInput, GpuConfigureInput, GpuStatusInput,
    GpuTuningMode,
};

#[derive(Clone, Copy, clap::ValueEnum)]
pub enum BackendArg {
    Auto,
    Cuda,
    Vulkan,
    Amf,
    Qsv,
    Vaapi,
    D3d11va,
    CpuFallback,
}

impl From<BackendArg> for GpuBackend {
    fn from(value: BackendArg) -> Self {
        match value {
            BackendArg::Auto => Self::Auto,
            BackendArg::Cuda => Self::Cuda,
            BackendArg::Vulkan => Self::Vulkan,
            BackendArg::Amf => Self::Amf,
            BackendArg::Qsv => Self::Qsv,
            BackendArg::Vaapi => Self::Vaapi,
            BackendArg::D3d11va => Self::D3d11va,
            BackendArg::CpuFallback => Self::CpuFallback,
        }
    }
}

#[derive(Clone, Copy, clap::ValueEnum)]
pub enum TuningArg {
    MaxThroughput,
    Balanced,
    MaxQuality,
    CpuOnly,
}

impl From<TuningArg> for GpuTuningMode {
    fn from(value: TuningArg) -> Self {
        match value {
            TuningArg::MaxThroughput => Self::MaxThroughput,
            TuningArg::Balanced => Self::Balanced,
            TuningArg::MaxQuality => Self::MaxQuality,
            TuningArg::CpuOnly => Self::CpuOnly,
        }
    }
}

#[derive(Clone, Copy, clap::ValueEnum)]
pub enum BenchCodecArg {
    H264,
    Hevc,
    Av1,
}

impl From<BenchCodecArg> for GpuBenchmarkCodec {
    fn from(value: BenchCodecArg) -> Self {
        match value {
            BenchCodecArg::H264 => Self::H264,
            BenchCodecArg::Hevc => Self::Hevc,
            BenchCodecArg::Av1 => Self::Av1,
        }
    }
}

#[derive(Subcommand)]
pub enum Gpu {
    /// Inspect active GPU backend, zero-copy readiness, and hardware filter/encoder inventory.
    Status {
        /// Run bounded live FFmpeg verification probes against each advertised GPU backend.
        #[arg(long)]
        probe: bool,
    },
    /// Configure GPU acceleration policy across playback, decode, filters, render, and encode.
    Configure {
        #[arg(long, value_enum)]
        mode: Option<TuningArg>,
        #[arg(long, value_enum)]
        backend: Option<BackendArg>,
        #[arg(long)]
        zero_copy: Option<bool>,
        #[arg(long)]
        playback: Option<bool>,
        #[arg(long)]
        decode: Option<bool>,
        #[arg(long)]
        filters: Option<bool>,
        #[arg(long)]
        encode: Option<bool>,
        #[arg(long)]
        render: Option<bool>,
        #[arg(long)]
        allow_cpu_fallback: Option<bool>,
        #[arg(long, value_parser = clap::value_parser!(u8).range(4..=64))]
        extra_hw_frames: Option<u8>,
        #[arg(long)]
        reset: bool,
    },
    /// Benchmark the active verified GPU encode path against the CPU baseline.
    Benchmark {
        #[arg(long, value_enum, default_value = "h264")]
        codec: BenchCodecArg,
        #[arg(long, default_value_t = 60, value_parser = clap::value_parser!(u16).range(12..=240))]
        frames: u16,
        #[arg(long)]
        width: Option<u16>,
        #[arg(long)]
        height: Option<u16>,
    },
}

impl Gpu {
    pub(super) fn prepare(self) -> Result<Request> {
        match self {
            Self::Status { probe } => Ok(query(
                nw_domain::gpu_accel::STATUS_COMMAND,
                serde_json::to_value(GpuStatusInput { probe })?,
            )),
            Self::Configure {
                mode,
                backend,
                zero_copy,
                playback,
                decode,
                filters,
                encode,
                render,
                allow_cpu_fallback,
                extra_hw_frames,
                reset,
            } => Ok(query(
                nw_domain::gpu_accel::CONFIGURE_COMMAND,
                serde_json::to_value(GpuConfigureInput {
                    mode: mode.map(Into::into),
                    preferred_backend: backend.map(Into::into),
                    zero_copy,
                    playback_hwaccel: playback,
                    decode_hwaccel: decode,
                    filter_offload: filters,
                    encode_hwaccel: encode,
                    render_hwaccel: render,
                    allow_cpu_fallback,
                    extra_hw_frames,
                    reset: reset.then_some(true),
                })?,
            )),
            Self::Benchmark {
                codec,
                frames,
                width,
                height,
            } => Ok(query(
                nw_domain::gpu_accel::BENCHMARK_COMMAND,
                serde_json::to_value(GpuBenchmarkInput {
                    codec: codec.into(),
                    frames,
                    width,
                    height,
                })?,
            )),
        }
    }
}
