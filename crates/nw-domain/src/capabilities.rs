//! Reported component capabilities and the outcomes of explicitly exercised routes.
use crate::{
    avc_export::{NvencProfile, NvidiaBinding, VerifiedQualityObjective},
    execution::NativeNvidiaClosure,
    media::ComponentIdentity,
};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

mod mirror_pair;
pub use mirror_pair::{
    H264MirrorPairInput, H264MirrorPairReview, H264MirrorPlanReference,
    require_equivalent_h264_mirror_plans, require_matching_h264_nvidia_witness,
};

#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum CapabilityScope {
    #[default]
    Components,
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct InspectInput {
    #[serde(default)]
    pub scope: CapabilityScope,
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct RefreshInput {
    #[serde(default)]
    pub devices: bool,
    #[serde(default = "include_components")]
    pub components: bool,
    #[serde(default)]
    pub force: bool,
    #[serde(default)]
    pub h264_mirror_job: Option<String>,
    #[serde(default)]
    pub h264_mirror_pair: Option<H264MirrorPairInput>,
}

fn include_components() -> bool {
    true
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ClearInput {
    pub namespace: CapabilityScope,
    #[schemars(extend("pattern" = "^[0-9a-f]{64}$"))]
    pub fingerprint: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Observation {
    Unknown,
    Unavailable,
    Failed,
    Exercised,
}

/// License declared by the exact FFmpeg executable in its `-L` output.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub enum BuildLicense {
    #[serde(rename = "GPL-2.0-or-later")]
    Gpl2,
    #[serde(rename = "GPL-3.0-or-later")]
    Gpl3,
    #[serde(rename = "LGPL-2.1-or-later")]
    Lgpl21,
    #[serde(rename = "LGPL-3.0-or-later")]
    Lgpl3,
    Nonfree,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct AdvertisedComponents {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub license: Option<BuildLicense>,
    pub encoders: Vec<String>,
    pub decoders: Vec<String>,
    pub filters: Vec<String>,
    pub demuxers: Vec<String>,
    pub muxers: Vec<String>,
    pub pixel_formats: Vec<String>,
    pub sample_formats: Vec<String>,
    pub hardware_accelerators: Vec<String>,
}

/// Fresh observations of the fixed NVENC encode and software decode routes.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct NvencObservations {
    pub h264_nvenc: Observation,
    pub hevc_nvenc: Observation,
}

pub const H264_MIRROR_MEDIA_BYTES: u64 = 1024 * 1024;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct H264MirrorMeasurement {
    pub worst_plane_mse_milli: u64,
    pub maximum_sample_error: u8,
}

/// A fresh observation of one verified output bound to its native owner and job.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct H264MirrorCapabilityReceipt {
    pub schema_version: u32,
    pub objective: VerifiedQualityObjective,
    pub profile: NvencProfile,
    pub owner_epoch: String,
    pub observed_at: String,
    pub source_id: String,
    pub source_sha256: String,
    pub output_sha256: String,
    pub ffmpeg_sha256: String,
    pub ffprobe_sha256: String,
    pub device: NvidiaBinding,
    pub closure: NativeNvidiaClosure,
    pub measurement: H264MirrorMeasurement,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pair_review: Option<H264MirrorPairReview>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct CapabilityReport {
    #[schemars(extend("pattern" = "^[0-9a-f]{64}$"))]
    pub fingerprint: String,
    pub ffmpeg: ComponentIdentity,
    pub ffprobe: ComponentIdentity,
    pub advertised: Option<AdvertisedComponents>,
    pub cpu_round_trip: Observation,
    pub hardware: Observation,
    pub nvenc: Option<NvencObservations>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub h264_mirror_receipt: Option<H264MirrorCapabilityReceipt>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub gpu_acceleration: Option<crate::gpu_accel::GpuStatusReport>,
}

#[derive(Debug, Serialize, Deserialize, JsonSchema)]
pub struct ClearResult {
    pub cleared: bool,
}
