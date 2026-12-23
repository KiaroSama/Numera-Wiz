//! Exact sample aspect ratio signals for the separately reviewed AVC operation.
use super::avc_stream;
use crate::{DomainError, Result, records::MediaProbe, time::Rational};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "mode", rename_all = "snake_case", deny_unknown_fields)]
pub enum Patch {
    SignalSampleAspectRatio {
        stream_index: u32,
        sample_aspect_ratio: Rational,
    },
}

impl Patch {
    pub const fn target(self) -> (u32, Rational) {
        match self {
            Self::SignalSampleAspectRatio {
                stream_index,
                sample_aspect_ratio,
            } => (stream_index, sample_aspect_ratio),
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

#[derive(Debug, Clone, Copy, Serialize, Deserialize, JsonSchema)]
pub struct Review {
    pub source_sample_aspect_ratio: Rational,
    pub patch: Patch,
}

fn invalid_ratio() -> DomainError {
    DomainError::new(
        "VALIDATION_ERROR",
        "Enter a positive sample aspect ratio with each reduced term at most 65535",
    )
}

pub fn parse_ratio(text: &str) -> Result<Rational> {
    let (numerator, denominator) = text.split_once(['/', ':']).ok_or_else(invalid_ratio)?;
    let ratio = Rational::new(
        numerator.parse().map_err(|_| invalid_ratio())?,
        denominator.parse().map_err(|_| invalid_ratio())?,
    )
    .map_err(|_| invalid_ratio())?;
    validate_ratio(ratio)?;
    Ok(ratio)
}

fn validate_ratio(ratio: Rational) -> Result<()> {
    let bound = 1..=i64::from(u16::MAX);
    if !bound.contains(&ratio.numerator()) || !bound.contains(&ratio.denominator()) {
        return Err(invalid_ratio());
    }
    Ok(())
}

fn unsupported() -> DomainError {
    DomainError::new(
        "VIDEO_SIGNALING_UNSUPPORTED",
        "Sample aspect ratio signaling requires an ordinary 8-bit 4:2:0 AVC track with a known ratio in Matroska",
    )
}

pub fn declared_ratio(probe: &MediaProbe, index: u32) -> Result<Rational> {
    avc_stream(probe, index)
        .and_then(|details| details["sample_aspect_ratio"].as_str())
        .and_then(|ratio| parse_ratio(ratio).ok())
        .ok_or_else(unsupported)
}

pub fn display_ratio(probe: &MediaProbe, patch: Patch) -> Result<Rational> {
    let (index, ratio) = patch.target();
    validate_ratio(ratio)?;
    let stream = avc_stream(probe, index).ok_or_else(unsupported)?;
    let dimensions = |field: &str| {
        stream[field]
            .as_i64()
            .filter(|value| *value > 0)
            .ok_or_else(unsupported)
    };
    let pixel_width = dimensions("width")?;
    let pixel_height = dimensions("height")?;
    let display = ratio.checked_mul(Rational::new(pixel_width, pixel_height)?)?;
    // The pinned FFmpeg CLI parses -aspect with a limit of 255 per reduced term.
    if display.numerator() > 255 || display.denominator() > 255 {
        return Err(DomainError::new(
            "VIDEO_SIGNALING_UNSUPPORTED",
            "The requested display aspect ratio cannot be written exactly by this Matroska route",
        ));
    }
    Ok(display)
}
