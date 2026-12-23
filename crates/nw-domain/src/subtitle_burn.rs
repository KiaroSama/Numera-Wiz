//! Reviewable assumptions for rendering text captions into an original picture.
use crate::{
    DomainError, Result,
    avc_export::{ComputePolicy, GpuStage, GpuStages, NvencProfile, NvidiaDeviceId},
    records::{Asset, FileIdentity, NativeObjectIdentity},
};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct BurnInput {
    pub asset_id: String,
    pub output: String,
    pub video_stream: u32,
    pub subtitle: SubtitleInput,
    pub audio: Audio,
    pub color: Color,
    pub quality: Quality,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub compute: Option<ComputePolicy>,
}

impl BurnInput {
    pub fn required_gpu(&self) -> Option<&NvidiaDeviceId> {
        self.quality.required_gpu(self.compute.as_ref())
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum SubtitleInput {
    Embedded { stream_index: u32 },
    External { asset_id: String },
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum Audio {
    None {},
    CopyAll {},
    CopySelected {
        #[schemars(length(min = 1, max = 32))]
        indices: Vec<u32>,
    },
}
impl Audio {
    pub fn validate(&self) -> Result<()> {
        if let Self::CopySelected { indices } = self
            && (!(1..=32).contains(&indices.len())
                || indices.iter().collect::<BTreeSet<_>>().len() != indices.len())
        {
            return Err(DomainError::new(
                "VALIDATION_ERROR",
                "Select one to thirty-two distinct original audio streams",
            ));
        }
        Ok(())
    }
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum Color {
    PreserveSdr {},
    ToneMapBt709 {
        #[schemars(range(min = 100, max = 10000))]
        peak_nits: u16,
    },
}

impl Color {
    pub fn validate(self) -> Result<()> {
        if let Self::ToneMapBt709 { peak_nits } = self
            && !(100..=10000).contains(&peak_nits)
        {
            return Err(DomainError::new(
                "VALIDATION_ERROR",
                "Choose a reviewed HDR source peak from 100 to 10000 nits",
            ));
        }
        Ok(())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Quality {
    LosslessFfv1,
    H264CpuCrf18,
    H264NvencCqp18,
}

impl Quality {
    pub fn caption_codec(self) -> &'static str {
        match self {
            Self::LosslessFfv1 => "ffv1",
            Self::H264CpuCrf18 | Self::H264NvencCqp18 => "h264",
        }
    }

    fn required_gpu(self, compute: Option<&ComputePolicy>) -> Option<&NvidiaDeviceId> {
        match (self, compute) {
            (
                Self::H264NvencCqp18,
                Some(ComputePolicy::GpuRequired {
                    device,
                    profile: NvencProfile::H264NvencCqp18,
                    stages: GpuStages::Encode([GpuStage::Encode]),
                }),
            ) => Some(device),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum SubtitleSource {
    Embedded {
        stream_index: u32,
    },
    External {
        #[serde(deserialize_with = "crate::records::deserialize_tagged_asset_payload")]
        source: Box<Asset>,
    },
}

impl SubtitleSource {
    pub fn external(&self) -> Option<&Asset> {
        match self {
            Self::External { source } => Some(source.as_ref()),
            Self::Embedded { .. } => None,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Burn {
    pub video_stream: u32,
    pub subtitle: SubtitleSource,
    pub audio: Audio,
    pub color: Color,
    pub quality: Quality,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub compute: Option<ComputePolicy>,
    pub font: FileIdentity,
    pub font_object: NativeObjectIdentity,
}

impl Burn {
    pub fn validate_profile(&self) -> Result<()> {
        self.color.validate()?;
        self.audio.validate()?;
        if self.quality != Quality::LosslessFfv1
            && (!matches!(self.color, Color::PreserveSdr {})
                || !matches!(self.audio, Audio::None {})
                || self.subtitle.external().is_none())
        {
            return Err(DomainError::new(
                "SUBTITLE_BURN_UNQUALIFIED",
                "The H.264 subtitle profiles require registered external SubRip, limited BT.709 SDR and no retained audio",
            )
            .field("quality"));
        }
        if let Some((device, _)) = self.required_nvidia() {
            return NvidiaDeviceId::parse(device.as_str()).map(drop);
        }
        if self.quality == Quality::H264NvencCqp18
            || self
                .compute
                .as_ref()
                .is_some_and(|selection| !matches!(selection, ComputePolicy::CpuOnly {}))
        {
            return Err(DomainError::new(
                "GPU_PROFILE_UNSUPPORTED",
                "Choose explicit CPU encoding or the required H.264 NVENC CQP18 profile with a verified device",
            )
            .field("compute"));
        }
        Ok(())
    }

    pub fn required_nvidia(&self) -> Option<(&NvidiaDeviceId, NvencProfile)> {
        self.quality
            .required_gpu(self.compute.as_ref())
            .map(|device| (device, NvencProfile::H264NvencCqp18))
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct BurnReview {
    pub video_stream: u32,
    pub embedded_subtitle_stream: Option<u32>,
    pub external_subtitle_asset: Option<String>,
    pub audio: Audio,
    pub color: Color,
    pub quality: Quality,
    pub font_sha256: String,
}
