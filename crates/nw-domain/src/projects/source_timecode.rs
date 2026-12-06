//! Interpret the registered original's declared timecode without estimating clip timing.
use super::{EntityId, ProjectId, Revision};
use crate::{mux::StreamKind, records::Asset, time::Rational};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
mod interpretation;
pub(crate) use interpretation::KEY as INTERPRETATION_EXTENSION;
pub(super) use interpretation::write_interpretation;
pub use interpretation::{
    Change, Interpretation, Origin, UPDATE, UpdateInput, read_interpretation,
};

pub const COMMAND: &str = "assets.timecode.inspect";

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Input {
    pub clip_id: EntityId,
    pub revision: Revision,
}

#[derive(Debug, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Report {
    pub project_id: ProjectId,
    pub selection: Input,
    pub source_binding_id: EntityId,
    pub asset_id: EntityId,
    pub source_sha256: String,
    pub probe_sha256: String,
    pub stream_index: u32,
    pub original: Original,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub declared_stream_rate: Option<Rational>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub interpretation: Option<Interpretation>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Basis {
    VideoStreamTag,
    SinglePictureContainerTag,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Issue {
    ConflictingTags,
    AmbiguousContainerTag,
    UnsupportedRate,
    InvalidTimecode,
}

#[derive(Debug, Deserialize, Serialize, JsonSchema)]
#[serde(tag = "state", rename_all = "snake_case", deny_unknown_fields)]
pub enum Original {
    Declared {
        timecode: String,
        basis: Basis,
        rate: Rational,
        drop_frame: bool,
        frames_since_midnight: u32,
    },
    Missing,
    Unavailable {
        reason: Issue,
    },
}

pub fn original(asset: &Asset, stream_index: u32) -> Original {
    match declaration(asset, stream_index) {
        Ok(None) => Original::Missing,
        Ok(Some(original)) => original,
        Err(reason) => Original::Unavailable { reason },
    }
}

fn declaration(asset: &Asset, stream_index: u32) -> Result<Option<Original>, Issue> {
    let mut pictures = asset
        .probe
        .streams
        .iter()
        .filter(|stream| stream.kind == StreamKind::Video && !stream.attached_picture());
    let picture = pictures
        .clone()
        .find(|stream| stream.index == stream_index)
        .ok_or(Issue::UnsupportedRate)?;
    let multiple_pictures = pictures.nth(1).is_some();
    let stream_tag = timecode_tag(&picture.tags)?;
    let (timecode, basis) = if multiple_pictures {
        match stream_tag {
            Some(code) => (code, Basis::VideoStreamTag),
            None if timecode_tag(&asset.probe.global_tags)?.is_some() => {
                return Err(Issue::AmbiguousContainerTag);
            }
            None => return Ok(None),
        }
    } else {
        match (stream_tag, timecode_tag(&asset.probe.global_tags)?) {
            (Some(stream), Some(container)) if stream != container => {
                return Err(Issue::ConflictingTags);
            }
            (Some(code), _) => (code, Basis::VideoStreamTag),
            (None, Some(code)) => (code, Basis::SinglePictureContainerTag),
            (None, None) => return Ok(None),
        }
    };
    let rate = declared_stream_rate(asset, stream_index)?;
    let (drop_frame, frames_since_midnight) = frames(timecode, rate)?;
    Ok(Some(Original::Declared {
        timecode: timecode.into(),
        basis,
        rate,
        drop_frame,
        frames_since_midnight,
    }))
}

pub fn declared_stream_rate(asset: &Asset, stream_index: u32) -> Result<Rational, Issue> {
    let details = asset
        .probe
        .stream_details
        .get(&stream_index)
        .ok_or(Issue::UnsupportedRate)?;
    let read_rate = |key: &str| -> Option<Rational> {
        let (num, den) = details.get(key)?.as_str()?.split_once('/')?;
        Rational::new(num.parse().ok()?, den.parse().ok()?).ok()
    };
    let rate = read_rate("avg_frame_rate").ok_or(Issue::UnsupportedRate)?;
    if Some(rate) != read_rate("r_frame_rate") {
        return Err(Issue::UnsupportedRate);
    }
    nominal_clock(rate)?;
    Ok(rate)
}

fn timecode_tag(tags: &BTreeMap<String, String>) -> Result<Option<&str>, Issue> {
    let mut candidates = tags
        .iter()
        .filter(|(name, _)| name.eq_ignore_ascii_case("timecode"))
        .map(|(_, code)| code.as_str());
    let first = candidates.next();
    if candidates.any(|code| Some(code) != first) {
        return Err(Issue::ConflictingTags);
    }
    Ok(first)
}

fn nominal_clock(rate: Rational) -> Result<(u32, u32), Issue> {
    Ok(match (rate.numerator(), rate.denominator()) {
        (24, 1) | (24_000, 1001) => (24, 0),
        (25, 1) => (25, 0),
        (30, 1) => (30, 0),
        (30_000, 1001) => (30, 2),
        (50, 1) => (50, 0),
        (60, 1) => (60, 0),
        (60_000, 1001) => (60, 4),
        _ => return Err(Issue::UnsupportedRate),
    })
}

fn frames(code: &str, rate: Rational) -> Result<(bool, u32), Issue> {
    let (nominal, omitted) = nominal_clock(rate)?;
    let [h1, h2, b':', m1, m2, b':', s1, s2, sep, f1, f2] = code.as_bytes() else {
        return Err(Issue::InvalidTimecode);
    };
    let pair = |high: &u8, low: &u8| {
        if high.is_ascii_digit() && low.is_ascii_digit() {
            Ok(u32::from(*high - b'0') * 10 + u32::from(*low - b'0'))
        } else {
            Err(Issue::InvalidTimecode)
        }
    };
    let (hours, minutes, seconds, frame) =
        (pair(h1, h2)?, pair(m1, m2)?, pair(s1, s2)?, pair(f1, f2)?);
    if hours >= 24 || minutes >= 60 || seconds >= 60 || frame >= nominal {
        return Err(Issue::InvalidTimecode);
    }
    let drop_frame = *sep == b';';
    if !matches!(*sep, b':' | b';')
        || drop_frame
            && (omitted == 0 || !minutes.is_multiple_of(10) && seconds == 0 && frame < omitted)
    {
        return Err(Issue::InvalidTimecode);
    }
    let elapsed_minutes = hours * 60 + minutes;
    let total = ((elapsed_minutes * 60 + seconds) * nominal) + frame;
    Ok((
        drop_frame,
        if drop_frame {
            total - omitted * (elapsed_minutes - elapsed_minutes / 10)
        } else {
            total
        },
    ))
}
