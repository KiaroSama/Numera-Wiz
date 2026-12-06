//! Report the declarations captured for a selected original timed video stream.
use super::Range;
use crate::{DomainError, Result, mux::StreamKind, records::Asset, time::Rational};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::Value;

pub const COMMAND: &str = "video-signaling.inspect";

#[derive(Debug, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Input {
    pub asset_id: String,
    pub stream_index: u32,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Origin {
    RegisteredProbe,
}

#[derive(Debug, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Report {
    pub origin: Origin,
    pub asset_id: String,
    pub source_sha256: String,
    pub stream_index: u32,
    pub codec: String,
    pub pixel_format: Option<String>,
    pub color_range: Option<Range>,
    pub color_primaries: Option<String>,
    pub color_transfer: Option<String>,
    pub color_matrix: Option<String>,
    pub sample_aspect_ratio: Option<Rational>,
}

fn name(details: &Value, field: &str) -> Option<String> {
    details[field]
        .as_str()
        .filter(|text| {
            !text.is_empty()
                && *text != "unknown"
                && text.len() <= 32
                && text
                    .bytes()
                    .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'_' | b'-'))
        })
        .map(str::to_owned)
}

fn aspect(value: &Value) -> Option<Rational> {
    let (n, d) = value.as_str()?.split_once(':')?;
    let n = n.parse::<u32>().ok()?;
    let d = d.parse::<u32>().ok()?;
    if n == 0 || d == 0 {
        return None;
    }
    Rational::new(i64::from(n), i64::from(d)).ok()
}

pub fn read(asset: &Asset, index: u32) -> Result<Report> {
    let video = asset
        .probe
        .streams
        .iter()
        .find(|stream| {
            stream.index == index && stream.kind == StreamKind::Video && !stream.attached_picture()
        })
        .filter(|_| !asset.probe.is_still_image())
        .ok_or_else(|| {
            DomainError::new(
                "VIDEO_SIGNALING_UNSUPPORTED",
                "Select an original timed video stream",
            )
        })?;
    let details = asset
        .probe
        .stream_details
        .get(&video.index)
        .unwrap_or(&Value::Null);
    Ok(Report {
        origin: Origin::RegisteredProbe,
        asset_id: asset.id.clone(),
        source_sha256: asset.identity.sha256.clone(),
        stream_index: video.index,
        codec: video.codec.clone(),
        pixel_format: name(details, "pix_fmt"),
        color_range: details["color_range"].as_str().and_then(Range::from_probe),
        color_primaries: name(details, "color_primaries"),
        color_transfer: name(details, "color_transfer"),
        color_matrix: name(details, "color_space"),
        sample_aspect_ratio: aspect(&details["sample_aspect_ratio"]),
    })
}
