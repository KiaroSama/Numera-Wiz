pub mod estimate;
pub mod inspect;
pub mod sar;

use crate::{DomainError, Result, mux::StreamKind, records::MediaProbe};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

pub const COMMAND: &str = "video-signaling.patch";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Range {
    Limited,
    Full,
}

impl Range {
    pub fn from_probe(value: &str) -> Option<Self> {
        match value {
            "tv" => Some(Self::Limited),
            "pc" => Some(Self::Full),
            _ => None,
        }
    }

    pub const fn label(self) -> &'static str {
        match self {
            Self::Limited => "Limited",
            Self::Full => "Full",
        }
    }

    pub const fn probe_value(self) -> &'static str {
        match self {
            Self::Limited => "tv",
            Self::Full => "pc",
        }
    }

    pub const fn h264_flag(self) -> u8 {
        match self {
            Self::Limited => 0,
            Self::Full => 1,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "mode", rename_all = "snake_case", deny_unknown_fields)]
pub enum Patch {
    SignalOnly { stream_index: u32, range: Range },
}

impl Patch {
    pub const fn target(self) -> (u32, Range) {
        match self {
            Self::SignalOnly {
                stream_index,
                range,
            } => (stream_index, range),
        }
    }
}

#[derive(Debug, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Input {
    pub asset_id: String,
    pub output: String,
    pub patch: Patch,
}

#[derive(Debug, Serialize, Deserialize, JsonSchema)]
#[serde(untagged)]
pub enum CommandInput {
    Range(Input),
    SampleAspectRatio(sar::Input),
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, JsonSchema)]
pub struct Review {
    pub source_range: Range,
    pub patch: Patch,
}

/// This operation admits unambiguous 8-bit 4:2:0 AVC in AVC configuration form.
pub fn declared_range(probe: &MediaProbe, index: u32) -> Result<Range> {
    let unsupported = || {
        DomainError::new(
            "VIDEO_SIGNALING_UNSUPPORTED",
            "Range signaling requires an ordinary, explicitly tagged 8-bit 4:2:0 AVC stream in Matroska",
        )
    };
    avc_stream(probe, index)
        .and_then(|details| details["color_range"].as_str())
        .and_then(Range::from_probe)
        .ok_or_else(unsupported)
}

fn avc_stream(probe: &MediaProbe, index: u32) -> Option<&serde_json::Value> {
    let stream = probe
        .streams
        .iter()
        .find(|stream| stream.index == index)
        .filter(|stream| stream.kind == StreamKind::Video && !stream.attached_picture())?;
    let details = probe.stream_details.get(&stream.index)?;
    let avc =
        details["is_avc"].as_bool() == Some(true) || details["is_avc"].as_str() == Some("true");
    let nal_length = details["nal_length_size"].as_u64() == Some(4)
        || details["nal_length_size"].as_str() == Some("4");
    if details["codec_name"].as_str() != Some("h264")
        || !avc
        || !nal_length
        || !matches!(details["pix_fmt"].as_str(), Some("yuv420p" | "yuvj420p"))
        || !probe.format.split(',').any(|value| value == "matroska")
    {
        return None;
    }
    Some(details)
}
