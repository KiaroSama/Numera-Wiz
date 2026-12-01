//! Strict one-frame H.264 playback through the selected NVIDIA decode device.
use crate::{
    DomainError, Result,
    avc_export::NvidiaDeviceId,
    mux::StreamKind,
    projects::{hash, validate_id},
    records::Asset,
};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

/// Enabled only after the native held lifecycle passes on the exact candidate.
pub const OWNER_ROUTE_ENABLED: bool = false;

pub const PROFILE_ID: &str = "h264-nvdec-8bit-matroska-preview-v1";
const MAX_SOURCE_BYTES: u64 = 1024 * 1024;
pub const MAX_PIXELS: u64 = 1920 * 1080;

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize, JsonSchema)]
#[serde(tag = "mode", rename_all = "snake_case", deny_unknown_fields)]
pub enum ComputePolicy {
    GpuRequired {
        device: NvidiaDeviceId,
        stages: [DecodeStage; 1],
        profile: Profile,
    },
}

impl ComputePolicy {
    pub fn required(device: &str) -> Result<Self> {
        Ok(Self::GpuRequired {
            device: device_id(device)?,
            stages: [DecodeStage::Decode],
            profile: Profile::H264Matroska,
        })
    }

    pub fn device(&self) -> &NvidiaDeviceId {
        match self {
            Self::GpuRequired { device, .. } => device,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum DecodeStage {
    Decode,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize, JsonSchema)]
pub enum Profile {
    #[serde(rename = "h264_nvdec_8bit_matroska")]
    H264Matroska,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct NativeClosure {
    pub observation_id: String,
    pub graph_sha256: String,
    pub active_processes: u32,
    pub outputs_joined: bool,
    pub coordinator_joined: bool,
    pub reservation_released: bool,
}

impl NativeClosure {
    pub fn matches(&self, observation_id: &str, graph_sha256: &str) -> bool {
        self.observation_id == observation_id
            && self.graph_sha256 == graph_sha256
            && self.is_closed()
    }

    pub fn is_closed(&self) -> bool {
        validate_id(&self.observation_id).is_ok()
            && valid_sha256(&self.graph_sha256)
            && self.active_processes == 0
            && self.outputs_joined
            && self.coordinator_joined
            && self.reservation_released
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Receipt {
    pub profile: Profile,
    pub device: NvidiaDeviceId,
    pub device_snapshot_sha256: String,
    pub component_sha256: String,
    pub decoded_surface: Surface,
    pub rgba_sha256: String,
    pub closure: NativeClosure,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Surface {
    CudaNv12,
}

pub fn device_id(device: &str) -> Result<NvidiaDeviceId> {
    NvidiaDeviceId::parse(device).map_err(|error| error.field("compute.device"))
}

pub fn source_bytes(asset: &Asset, index: u32) -> Result<u64> {
    let unsupported = || {
        DomainError::new(
            "VIDEO_DECODE_UNSUPPORTED",
            "Required NVIDIA decode needs one ordinary progressive BT.709 H.264 8-bit Matroska stream",
        )
    };
    let [stream] = asset.probe.streams.as_slice() else {
        return Err(unsupported());
    };
    let detail = asset
        .probe
        .stream_details
        .get(&index)
        .ok_or_else(unsupported)?;
    let pixels = detail["width"]
        .as_u64()
        .zip(detail["height"].as_u64())
        .and_then(|(width, height)| width.checked_mul(height));
    if !matches!(asset.probe.format.as_str(), "matroska,webm" | "matroska")
        || stream.index != index
        || stream.kind != StreamKind::Video
        || stream.codec != "h264"
        || stream.attached_picture()
        || !matches!(
            detail["profile"].as_str(),
            Some("Constrained Baseline" | "Baseline" | "Main" | "High")
        )
        || detail["pix_fmt"] != "yuv420p"
        || detail["field_order"] != "progressive"
        || detail["color_range"] != "tv"
        || detail["color_space"] != "bt709"
        || detail["color_transfer"] != "bt709"
        || detail["color_primaries"] != "bt709"
        || detail["side_data_list"].as_array().is_some_and(|items| {
            items
                .iter()
                .any(|item| item["side_data_type"] == "Display Matrix")
        })
        || !pixels.is_some_and(|value| (1..=MAX_PIXELS).contains(&value))
    {
        return Err(unsupported());
    }
    let bytes = crate::media_execution::exact(&asset.identity.bytes)?;
    if !(1..=MAX_SOURCE_BYTES).contains(&bytes) {
        return Err(DomainError::new(
            "RESOURCE_LIMIT",
            "The required NVIDIA preview source exceeds its 1 MiB input budget",
        ));
    }
    Ok(bytes)
}

pub fn graph_sha256(args: &[String]) -> Result<String> {
    let descriptor = serde_json::to_vec(&(PROFILE_ID, args)).map_err(|_| {
        DomainError::new(
            "INVALID_PLAN",
            "Could not identify the reviewed NVIDIA preview graph",
        )
    })?;
    Ok(hash(&descriptor))
}

pub fn unavailable() -> DomainError {
    DomainError::new(
        "GPU_ROUTE_UNAVAILABLE",
        "Required NVIDIA decode needs verified Windows process-tree settlement",
    )
}

pub fn valid_sha256(value: &str) -> bool {
    value.len() == 64
        && value
            .bytes()
            .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
}
