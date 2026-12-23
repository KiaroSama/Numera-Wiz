//! Multi-vendor GPU acceleration policy, capability reports, and benchmark contracts.
use crate::{DomainError, Result};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

pub const STATUS_COMMAND: &str = "gpu.status";
pub const CONFIGURE_COMMAND: &str = "gpu.configure";
pub const BENCHMARK_COMMAND: &str = "gpu.benchmark";

pub const MIN_EXTRA_HW_FRAMES: u8 = 4;
pub const MAX_EXTRA_HW_FRAMES: u8 = 64;
pub const DEFAULT_EXTRA_HW_FRAMES: u8 = 16;

const fn default_true() -> bool {
    true
}

const fn default_extra_hw_frames() -> u8 {
    DEFAULT_EXTRA_HW_FRAMES
}

const fn default_benchmark_frames() -> u16 {
    60
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum GpuBackend {
    #[default]
    Auto,
    Cuda,
    Vulkan,
    Amf,
    Qsv,
    Vaapi,
    D3d11va,
    CpuFallback,
}

impl GpuBackend {
    /// Hardware acceleration preference order for automatic selection.
    pub const fn preference_order() -> [Self; 6] {
        [
            Self::Cuda,
            Self::Vulkan,
            Self::Amf,
            Self::Qsv,
            Self::Vaapi,
            Self::D3d11va,
        ]
    }

    pub const fn label(self) -> &'static str {
        match self {
            Self::Auto => "Auto",
            Self::Cuda => "CUDA / NVENC",
            Self::Vulkan => "Vulkan Video",
            Self::Amf => "AMD AMF",
            Self::Qsv => "Intel QSV",
            Self::Vaapi => "VAAPI",
            Self::D3d11va => "D3D11VA",
            Self::CpuFallback => "CPU Fallback",
        }
    }

    pub const fn short_label(self) -> &'static str {
        match self {
            Self::Auto => "Auto",
            Self::Cuda => "CUDA",
            Self::Vulkan => "Vulkan",
            Self::Amf => "AMF",
            Self::Qsv => "QSV",
            Self::Vaapi => "VAAPI",
            Self::D3d11va => "D3D11VA",
            Self::CpuFallback => "CPU",
        }
    }

    pub const fn is_hardware(self) -> bool {
        !matches!(self, Self::Auto | Self::CpuFallback)
    }

    pub const fn hwaccel_name(self) -> Option<&'static str> {
        match self {
            Self::Cuda => Some("cuda"),
            Self::Vulkan => Some("vulkan"),
            Self::Amf | Self::D3d11va => Some("d3d11va"),
            Self::Qsv => Some("qsv"),
            Self::Vaapi => Some("vaapi"),
            Self::Auto | Self::CpuFallback => None,
        }
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum GpuTuningMode {
    MaxThroughput,
    #[default]
    Balanced,
    MaxQuality,
    CpuOnly,
}

impl GpuTuningMode {
    pub const ALL: [Self; 4] = [
        Self::MaxThroughput,
        Self::Balanced,
        Self::MaxQuality,
        Self::CpuOnly,
    ];

    pub const fn label(self) -> &'static str {
        match self {
            Self::MaxThroughput => "Max Throughput",
            Self::Balanced => "Balanced",
            Self::MaxQuality => "Max Quality",
            Self::CpuOnly => "CPU Only",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct GpuPolicy {
    #[serde(default)]
    pub mode: GpuTuningMode,
    #[serde(default)]
    pub preferred_backend: GpuBackend,
    #[serde(default = "default_true")]
    pub zero_copy: bool,
    #[serde(default = "default_true")]
    pub playback_hwaccel: bool,
    #[serde(default = "default_true")]
    pub decode_hwaccel: bool,
    #[serde(default = "default_true")]
    pub filter_offload: bool,
    #[serde(default = "default_true")]
    pub encode_hwaccel: bool,
    #[serde(default = "default_true")]
    pub render_hwaccel: bool,
    #[serde(default = "default_true")]
    pub allow_cpu_fallback: bool,
    #[serde(default = "default_extra_hw_frames")]
    #[schemars(range(min = 4, max = 64))]
    pub extra_hw_frames: u8,
}

impl Default for GpuPolicy {
    fn default() -> Self {
        Self {
            mode: GpuTuningMode::Balanced,
            preferred_backend: GpuBackend::Auto,
            zero_copy: true,
            playback_hwaccel: true,
            decode_hwaccel: true,
            filter_offload: true,
            encode_hwaccel: true,
            render_hwaccel: true,
            allow_cpu_fallback: true,
            extra_hw_frames: DEFAULT_EXTRA_HW_FRAMES,
        }
    }
}

impl GpuPolicy {
    pub fn validate(&self) -> Result<()> {
        if !(MIN_EXTRA_HW_FRAMES..=MAX_EXTRA_HW_FRAMES).contains(&self.extra_hw_frames) {
            return Err(DomainError::new(
                "VALIDATION_ERROR",
                format!(
                    "extra_hw_frames must be between {MIN_EXTRA_HW_FRAMES} and {MAX_EXTRA_HW_FRAMES}"
                ),
            )
            .field("extra_hw_frames"));
        }
        Ok(())
    }

    pub fn gpu_enabled(&self) -> bool {
        self.mode != GpuTuningMode::CpuOnly && self.preferred_backend != GpuBackend::CpuFallback
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct GpuBackendProbe {
    pub backend: GpuBackend,
    pub available: bool,
    pub verified_encode: bool,
    pub verified_decode: bool,
    pub encoders: Vec<String>,
    pub decoders: Vec<String>,
    pub filters: Vec<String>,
    pub zero_copy_supported: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct GpuStatusInput {
    #[serde(default)]
    pub probe: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct GpuStatusReport {
    pub policy: GpuPolicy,
    pub active_backend: GpuBackend,
    pub zero_copy_active: bool,
    pub ui_renderer: String,
    pub hardware_accelerators: Vec<String>,
    pub backends: Vec<GpuBackendProbe>,
    pub gpu_filters: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fallback_reason: Option<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct GpuConfigureInput {
    #[serde(default)]
    pub mode: Option<GpuTuningMode>,
    #[serde(default)]
    pub preferred_backend: Option<GpuBackend>,
    #[serde(default)]
    pub zero_copy: Option<bool>,
    #[serde(default)]
    pub playback_hwaccel: Option<bool>,
    #[serde(default)]
    pub decode_hwaccel: Option<bool>,
    #[serde(default)]
    pub filter_offload: Option<bool>,
    #[serde(default)]
    pub encode_hwaccel: Option<bool>,
    #[serde(default)]
    pub render_hwaccel: Option<bool>,
    #[serde(default)]
    pub allow_cpu_fallback: Option<bool>,
    #[serde(default)]
    #[schemars(range(min = 4, max = 64))]
    pub extra_hw_frames: Option<u8>,
    #[serde(default)]
    pub reset: Option<bool>,
}

impl GpuConfigureInput {
    pub fn apply_to(&self, current: &GpuPolicy) -> Result<GpuPolicy> {
        let mut next = if self.reset == Some(true) {
            GpuPolicy::default()
        } else {
            current.clone()
        };
        if let Some(mode) = self.mode {
            next.mode = mode;
        }
        if let Some(backend) = self.preferred_backend {
            next.preferred_backend = backend;
        }
        if let Some(v) = self.zero_copy {
            next.zero_copy = v;
        }
        if let Some(v) = self.playback_hwaccel {
            next.playback_hwaccel = v;
        }
        if let Some(v) = self.decode_hwaccel {
            next.decode_hwaccel = v;
        }
        if let Some(v) = self.filter_offload {
            next.filter_offload = v;
        }
        if let Some(v) = self.encode_hwaccel {
            next.encode_hwaccel = v;
        }
        if let Some(v) = self.render_hwaccel {
            next.render_hwaccel = v;
        }
        if let Some(v) = self.allow_cpu_fallback {
            next.allow_cpu_fallback = v;
        }
        if let Some(frames) = self.extra_hw_frames {
            next.extra_hw_frames = frames;
        }
        next.validate()?;
        Ok(next)
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum GpuBenchmarkCodec {
    #[default]
    H264,
    Hevc,
    Av1,
}

impl GpuBenchmarkCodec {
    pub const fn cpu_encoder(self) -> &'static str {
        match self {
            Self::H264 => "libx264",
            Self::Hevc => "libx265",
            Self::Av1 => "libsvtav1",
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct GpuBenchmarkInput {
    #[serde(default)]
    pub codec: GpuBenchmarkCodec,
    #[serde(default = "default_benchmark_frames")]
    #[schemars(range(min = 12, max = 240))]
    pub frames: u16,
    #[serde(default)]
    #[schemars(range(min = 256, max = 3840))]
    pub width: Option<u16>,
    #[serde(default)]
    #[schemars(range(min = 144, max = 2160))]
    pub height: Option<u16>,
}

impl Default for GpuBenchmarkInput {
    fn default() -> Self {
        Self {
            codec: GpuBenchmarkCodec::H264,
            frames: default_benchmark_frames(),
            width: None,
            height: None,
        }
    }
}

impl GpuBenchmarkInput {
    pub fn resolved_dimensions(&self) -> Result<(u16, u16)> {
        if !(12..=240).contains(&self.frames) {
            return Err(DomainError::new(
                "VALIDATION_ERROR",
                "Benchmark frames must be between 12 and 240",
            )
            .field("frames"));
        }
        let width = self.width.unwrap_or(1280);
        let height = self.height.unwrap_or(720);
        if !(256..=3840).contains(&width) || !width.is_multiple_of(2) {
            return Err(DomainError::new(
                "VALIDATION_ERROR",
                "Benchmark width must be an even integer between 256 and 3840",
            )
            .field("width"));
        }
        if !(144..=2160).contains(&height) || !height.is_multiple_of(2) {
            return Err(DomainError::new(
                "VALIDATION_ERROR",
                "Benchmark height must be an even integer between 144 and 2160",
            )
            .field("height"));
        }
        Ok((width, height))
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct GpuBenchmarkRun {
    pub path: String,
    pub backend: GpuBackend,
    pub encoder: String,
    pub zero_copy: bool,
    pub frames: u16,
    pub elapsed_ms: u64,
    pub fps: f64,
    pub output_bytes: u64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct GpuBenchmarkReport {
    pub codec: GpuBenchmarkCodec,
    pub width: u16,
    pub height: u16,
    pub frames: u16,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub gpu: Option<GpuBenchmarkRun>,
    pub cpu: GpuBenchmarkRun,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub speedup_factor: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fallback_reason: Option<String>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn preference_order_lists_all_six_hardware_backends() {
        let order = GpuBackend::preference_order();
        assert_eq!(order.len(), 6);
        assert_eq!(order[0], GpuBackend::Cuda);
        assert_eq!(order[1], GpuBackend::Vulkan);
        assert!(order.iter().all(|backend| backend.is_hardware()));
        assert!(!GpuBackend::Auto.is_hardware());
        assert!(!GpuBackend::CpuFallback.is_hardware());
    }

    #[test]
    fn default_policy_enables_gpu_everywhere_with_safe_fallback() {
        let policy = GpuPolicy::default();
        policy.validate().unwrap();
        assert!(policy.gpu_enabled());
        assert!(policy.zero_copy);
        assert!(policy.playback_hwaccel);
        assert!(policy.decode_hwaccel);
        assert!(policy.filter_offload);
        assert!(policy.encode_hwaccel);
        assert!(policy.render_hwaccel);
        assert!(policy.allow_cpu_fallback);
        assert_eq!(policy.extra_hw_frames, DEFAULT_EXTRA_HW_FRAMES);
    }

    #[test]
    fn policy_validation_and_configure_input_enforce_bounds() {
        let base = GpuPolicy::default();
        let updated = GpuConfigureInput {
            mode: Some(GpuTuningMode::MaxThroughput),
            preferred_backend: Some(GpuBackend::Vulkan),
            extra_hw_frames: Some(32),
            ..Default::default()
        }
        .apply_to(&base)
        .unwrap();
        assert_eq!(updated.mode, GpuTuningMode::MaxThroughput);
        assert_eq!(updated.preferred_backend, GpuBackend::Vulkan);
        assert_eq!(updated.extra_hw_frames, 32);

        let reset = GpuConfigureInput {
            reset: Some(true),
            ..Default::default()
        }
        .apply_to(&updated)
        .unwrap();
        assert_eq!(reset, base);

        for invalid in [0, 3, 65, 255] {
            let err = GpuConfigureInput {
                extra_hw_frames: Some(invalid),
                ..Default::default()
            }
            .apply_to(&base)
            .unwrap_err();
            assert_eq!(err.code, "VALIDATION_ERROR");
        }
    }

    #[test]
    fn benchmark_input_validates_dimensions_and_frames() {
        assert_eq!(
            GpuBenchmarkInput::default().resolved_dimensions().unwrap(),
            (1280, 720)
        );
        for bad in [
            GpuBenchmarkInput {
                frames: 11,
                ..Default::default()
            },
            GpuBenchmarkInput {
                frames: 241,
                ..Default::default()
            },
            GpuBenchmarkInput {
                width: Some(1281),
                ..Default::default()
            },
            GpuBenchmarkInput {
                width: Some(100),
                ..Default::default()
            },
            GpuBenchmarkInput {
                height: Some(721),
                ..Default::default()
            },
            GpuBenchmarkInput {
                height: Some(4000),
                ..Default::default()
            },
        ] {
            assert_eq!(
                bad.resolved_dimensions().unwrap_err().code,
                "VALIDATION_ERROR"
            );
        }
    }

    #[test]
    fn policy_and_status_round_trip_through_json() {
        let policy = GpuPolicy::default();
        let encoded = serde_json::to_string(&policy).unwrap();
        let decoded: GpuPolicy = serde_json::from_str(&encoded).unwrap();
        assert_eq!(decoded, policy);
    }
}
