//! Strict original first-frame playback through the selected NVIDIA device.
use crate::{
    DomainError, Result,
    avc_export::{H264Profile, NvidiaDeviceId},
    mux::StreamKind,
    projects::{hash, validate_id},
    records::Asset,
};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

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
        Self::required_profile(device, Profile::H264Matroska)
    }

    pub fn required_profile(device: &str, profile: Profile) -> Result<Self> {
        Ok(Self::GpuRequired {
            device: device_id(device)?,
            stages: [DecodeStage::Decode],
            profile,
        })
    }

    pub fn device(&self) -> &NvidiaDeviceId {
        match self {
            Self::GpuRequired { device, .. } => device,
        }
    }

    pub fn profile(&self) -> Profile {
        match self {
            Self::GpuRequired { profile, .. } => *profile,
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
    #[serde(rename = "hevc_nvdec_main_8bit_matroska")]
    HevcMainMatroska,
    #[serde(rename = "hevc_nvdec_main10_10bit_matroska")]
    HevcMain10Matroska,
    #[serde(rename = "av1_nvdec_main_8bit_matroska")]
    Av1MainMatroska,
    #[serde(rename = "av1_nvdec_main_10bit_matroska")]
    Av1Main10Matroska,
}

impl Profile {
    pub const fn decoder(self) -> &'static str {
        match self {
            Self::H264Matroska => "h264",
            Self::HevcMainMatroska | Self::HevcMain10Matroska => "hevc",
            Self::Av1MainMatroska | Self::Av1Main10Matroska => "av1",
        }
    }

    pub const fn id(self) -> &'static str {
        match self {
            Self::H264Matroska => PROFILE_ID,
            Self::HevcMainMatroska => "hevc-main-nvdec-8bit-matroska-preview-v1",
            Self::HevcMain10Matroska => "hevc-main10-nvdec-10bit-matroska-preview-v1",
            Self::Av1MainMatroska => "av1-main-nvdec-8bit-matroska-preview-v1",
            Self::Av1Main10Matroska => "av1-main-nvdec-10bit-matroska-preview-v1",
        }
    }

    pub const fn decoded_surface(self) -> Surface {
        match self {
            Self::H264Matroska | Self::HevcMainMatroska | Self::Av1MainMatroska => {
                Surface::CudaNv12
            }
            Self::HevcMain10Matroska | Self::Av1Main10Matroska => Surface::CudaP010le,
        }
    }

    pub fn for_source(asset: &Asset, index: u32) -> Result<Self> {
        let ten_bit = asset
            .probe
            .stream_details
            .get(&index)
            .is_some_and(|detail| detail["pix_fmt"] == "yuv420p10le");
        let profile = match asset
            .probe
            .streams
            .first()
            .map(|stream| stream.codec.as_str())
        {
            Some("hevc") if ten_bit => Self::HevcMain10Matroska,
            Some("hevc") => Self::HevcMainMatroska,
            Some("av1") if ten_bit => Self::Av1Main10Matroska,
            Some("av1") => Self::Av1MainMatroska,
            _ => Self::H264Matroska,
        };
        profile.source_bytes(asset, index)?;
        Ok(profile)
    }

    pub fn source_bytes(self, asset: &Asset, index: u32) -> Result<u64> {
        reviewed_source(self, asset, index)
    }

    pub fn accepts_probe_profile(self, value: &serde_json::Value) -> bool {
        match self {
            Self::H264Matroska => H264Profile::from_probe(value).is_some(),
            // FFprobe can emit the codec profile number when profile names are omitted.
            Self::HevcMainMatroska => {
                matches!(value.as_str(), Some("Main" | "1")) || value.as_u64() == Some(1)
            }
            Self::HevcMain10Matroska => {
                matches!(value.as_str(), Some("Main 10" | "2")) || value.as_u64() == Some(2)
            }
            Self::Av1MainMatroska | Self::Av1Main10Matroska => {
                matches!(value.as_str(), Some("Main" | "0")) || value.as_u64() == Some(0)
            }
        }
    }

    pub fn accepts_probe_details(self, detail: &serde_json::Value) -> bool {
        self.accepts_probe_profile(&detail["profile"])
            && match self {
                Self::Av1MainMatroska => detail["mime_codec_string"]
                    .as_str()
                    .is_some_and(|codec| av1_main_bt709(codec, "08")),
                Self::Av1Main10Matroska => detail["mime_codec_string"]
                    .as_str()
                    .is_some_and(|codec| av1_main_bt709(codec, "10")),
                _ => true,
            }
    }

    pub fn graph_sha256(self, args: &[String]) -> Result<String> {
        let descriptor = serde_json::to_vec(&(self.id(), args)).map_err(|_| {
            DomainError::new(
                "INVALID_PLAN",
                "Could not identify the reviewed NVIDIA preview graph",
            )
        })?;
        Ok(hash(&descriptor))
    }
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
    #[serde(rename = "cuda_p010le")]
    CudaP010le,
}

impl Surface {
    pub const fn bit_depth(self) -> u8 {
        match self {
            Self::CudaNv12 => 8,
            Self::CudaP010le => 10,
        }
    }

    pub const fn download_pixel_format(self) -> &'static str {
        match self {
            Self::CudaNv12 => "nv12",
            Self::CudaP010le => "p010le",
        }
    }

    pub const fn planar_pixel_format(self) -> &'static str {
        match self {
            Self::CudaNv12 => "yuv420p",
            Self::CudaP010le => "yuv420p10le",
        }
    }
}

pub fn device_id(device: &str) -> Result<NvidiaDeviceId> {
    NvidiaDeviceId::parse(device).map_err(|error| error.field("compute.device"))
}

pub fn source_bytes(asset: &Asset, index: u32) -> Result<u64> {
    Profile::H264Matroska.source_bytes(asset, index)
}

fn av1_main_bt709(codec: &str, expected_depth: &str) -> bool {
    // Pinned FFprobe derives this codec string from the AV1 sequence header.
    let Some((level, description)) = codec
        .strip_prefix("av01.0.")
        .and_then(|suffix| suffix.split_once('.'))
    else {
        return false;
    };
    let Some((depth, description)) = description.split_once('.') else {
        return false;
    };
    matches!(
        level.as_bytes(),
        [b'0'..=b'2', b'0'..=b'9', b'M' | b'H'] | [b'3', b'0'..=b'1', b'M' | b'H']
    ) && depth == expected_depth
        && matches!(
            description,
            "0.110.01.01.01.0" | "0.111.01.01.01.0" | "0.112.01.01.01.0"
        )
}

fn reviewed_source(profile: Profile, asset: &Asset, index: u32) -> Result<u64> {
    let unsupported = || {
        DomainError::new(
            "VIDEO_DECODE_UNSUPPORTED",
            match profile {
                Profile::H264Matroska => {
                    "Required NVIDIA decode needs one ordinary progressive BT.709 H.264 8-bit Matroska stream"
                }
                Profile::HevcMainMatroska => {
                    "Required NVIDIA decode needs one progressive BT.709 HEVC Main 8-bit Matroska stream within 1920 by 1080"
                }
                Profile::HevcMain10Matroska => {
                    "Required NVIDIA decode needs one progressive BT.709 HEVC Main 10 Matroska stream within 1920 by 1080"
                }
                Profile::Av1MainMatroska => {
                    "Required NVIDIA decode needs one progressive BT.709 AV1 Main 8-bit Matroska stream within 1920 by 1080"
                }
                Profile::Av1Main10Matroska => {
                    "Required NVIDIA decode needs one progressive BT.709 AV1 Main 10-bit Matroska stream within 1920 by 1080"
                }
            },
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
    let bounded_dimensions = profile == Profile::H264Matroska
        || (detail["width"]
            .as_u64()
            .is_some_and(|value| (2..=1920).contains(&value) && value.is_multiple_of(2))
            && detail["height"]
                .as_u64()
                .is_some_and(|value| (2..=1080).contains(&value) && value.is_multiple_of(2)));
    if !matches!(asset.probe.format.as_str(), "matroska,webm" | "matroska")
        || stream.index != index
        || stream.kind != StreamKind::Video
        || stream.codec != profile.decoder()
        || stream.attached_picture()
        || !profile.accepts_probe_details(detail)
        || !bounded_dimensions
        || detail["pix_fmt"] != profile.decoded_surface().planar_pixel_format()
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
    Profile::H264Matroska.graph_sha256(args)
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
