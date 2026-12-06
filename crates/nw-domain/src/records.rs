//! Versioned execution facts shared by the store, engine and clients.
use crate::mux::{CleanResolution, Stream};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema, PartialEq, Eq)]
pub struct FileIdentity {
    pub path: String,
    pub bytes: String,
    pub sha256: String,
}
/// Supplemental native object identity. Content digest remains mandatory.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct NativeObjectIdentity {
    pub schema_version: u32,
    pub kind: NativeObjectKind,
    pub volume: String,
    pub object: String,
    pub created_ns: Option<String>,
}
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum NativeObjectKind {
    UnixDeviceInode,
    WindowsFileId128,
}
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema, PartialEq, Eq)]
pub struct MediaProbe {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub probe_timeout: Option<crate::execution::DeadlinePolicy>,
    pub streams: Vec<Stream>,
    #[serde(default)]
    pub stream_details: BTreeMap<u32, serde_json::Value>,
    pub format: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub container_duration: Option<crate::time::Rational>,
    pub global_tags: BTreeMap<String, String>,
    pub chapters: serde_json::Value,
    pub verification_scope: String,
}
impl MediaProbe {
    pub fn is_still_image(&self) -> bool {
        matches!(self.format.as_str(), "png_pipe" | "jpeg_pipe")
    }
}
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct Asset {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source_object: Option<NativeObjectIdentity>,
    #[serde(default)]
    pub display_name: String,
    pub id: String,
    pub creator: String,
    pub identity: FileIdentity,
    pub probe: MediaProbe,
}
pub(crate) fn deserialize_tagged_asset_payload<'de, D, T>(
    deserializer: D,
) -> std::result::Result<Box<T>, D::Error>
where
    D: serde::Deserializer<'de>,
    T: serde::de::DeserializeOwned,
{
    // Recover numeric stream keys from JSON after Serde buffers a tagged payload.
    let value = serde_json::Value::deserialize(deserializer)?;
    serde_json::from_value(value).map_err(serde::de::Error::custom)
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct Plan {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cover_add: Option<crate::cover_add::Cover>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cover_edit: Option<crate::cover_edit::Edit>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub video_signaling: Option<crate::video_signaling::Patch>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub video_sample_aspect_ratio: Option<crate::video_signaling::sar::Patch>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub avc_export: Option<crate::avc_export::Encode>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub nvidia_binding: Option<crate::avc_export::NvidiaBinding>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub video_retime: Option<crate::video_retime::Retime>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub media_join: Option<crate::media_join::Join>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub audio_edit: Option<crate::audio_edit::Edit>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub subtitle_burn: Option<crate::subtitle_burn::Burn>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub audio_normalization: Vec<crate::audio_normalization::Track>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub packet_cut: Option<crate::time::TimeRange>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub added_tracks: Vec<crate::track_append::AddedInput>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub execution_limits: Option<crate::execution::CleanupLimits>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub file_times: Option<crate::file_times::FileTimePlan>,
    #[serde(
        default = "legacy_plan_version",
        skip_serializing_if = "is_legacy_plan"
    )]
    pub schema_version: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub required_rights: Option<crate::plans::RequiredRights>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub creation_audit: Option<crate::plans::CreationAudit>,
    pub id: String,
    pub creator: String,
    pub hash: String,
    pub source: Asset,
    pub output: String,
    pub ffmpeg: FileIdentity,
    pub ffprobe: FileIdentity,
    pub resolution: CleanResolution,
    pub argv_template: Vec<String>,
    pub created_at: String,
    pub expires_at: String,
    pub verification_scope: String,
}
impl Plan {
    pub fn required_nvidia_encode(
        &self,
    ) -> Option<(
        &crate::avc_export::NvidiaDeviceId,
        crate::avc_export::NvencProfile,
    )> {
        self.avc_export
            .as_ref()
            .and_then(|encode| encode.required_gpu().zip(encode.nvenc_profile()))
            .or_else(|| self.subtitle_burn.as_ref()?.required_nvidia())
    }

    pub fn external_sources(&self) -> impl Iterator<Item = &Asset> {
        self.added_tracks
            .iter()
            .map(|input| &input.source)
            .chain(
                self.subtitle_burn
                    .as_ref()
                    .and_then(|burn| burn.subtitle.external()),
            )
            .chain(
                self.media_join
                    .iter()
                    .flat_map(|join| join.following.iter().map(|segment| &segment.input)),
            )
            .chain(self.cover_to_attach().map(|cover| &cover.source))
    }

    pub fn cover_to_attach(&self) -> Option<&crate::cover_add::Cover> {
        self.cover_add.as_ref().or_else(|| {
            self.cover_edit
                .as_ref()
                .and_then(crate::cover_edit::Edit::replacement)
        })
    }
}

fn legacy_plan_version() -> u32 {
    1
}
fn is_legacy_plan(version: &u32) -> bool {
    *version == 1
}
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum JobState {
    Queued,
    Running,
    Verifying,
    Publishing,
    Succeeded,
    Failed,
    Cancelled,
    Interrupted,
    Skipped,
}
impl JobState {
    pub fn terminal(&self) -> bool {
        matches!(
            self,
            Self::Succeeded | Self::Failed | Self::Cancelled | Self::Interrupted | Self::Skipped
        )
    }
}
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct Job {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub native_nvidia_closure: Option<crate::execution::NativeNvidiaClosure>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub remux_progress: Option<crate::execution::RemuxProgress>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub progress: Option<crate::execution::StageProgress>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub file_times: Option<crate::file_times::FileTimeOutcome>,
    pub id: String,
    pub creator: String,
    pub plan: Plan,
    pub state: JobState,
    pub prepared_argv: Option<Vec<String>>,
    #[serde(default)]
    pub prepared_stages: Vec<Vec<String>>,
    #[serde(default)]
    pub owned_staging: Option<StagingIntent>,
    pub artifact: Option<FileIdentity>,
    pub verification: Option<String>,
    pub error: Option<crate::DomainError>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct StagingIntent {
    pub job_id: String,
    pub directory: String,
    pub payload: String,
}
