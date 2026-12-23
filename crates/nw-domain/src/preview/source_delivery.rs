//! Validate the retained source segment shared by preview-file clients.
use super::{
    MAX_SOURCE_SEGMENT_BYTES, MAX_SOURCE_SEGMENT_FRAGMENTS, SOURCE_SEGMENT_SECONDS,
    SegmentPlayback, SourceSegment, SourceSegmentInput, program_delivery::mp4_mime,
};
use crate::{
    DomainError, Result,
    commands::{self, Request},
    projects::validate_id,
    time::{Rational, TimeRange},
};
use serde_json::Value;

fn invalid(message: &str) -> DomainError {
    DomainError::new("INVALID_RESPONSE", message)
}

pub fn manifest(
    request: &Request,
    result: &Value,
    selected_source_sha256: Option<&str>,
) -> Result<SegmentPlayback> {
    let input: SourceSegmentInput = commands::parse(request.params.clone())?;
    let manifest: SourceSegment = commands::parse(result.clone())?;
    let range = TimeRange {
        start: Rational::ZERO,
        end: Rational::new(SOURCE_SEGMENT_SECONDS, 1)?,
    };
    if request.command.id != "previews.source_segment"
        || manifest.selection != input
        || manifest.requested_range != range
        || !valid_digest(&manifest.source_sha256)
        || selected_source_sha256.is_some_and(|sha256| manifest.source_sha256 != sha256)
    {
        return Err(invalid(
            "Source preview changed the selected asset, streams or range",
        ));
    }
    let playback = manifest.into();
    validate_playback(&playback, input.audio_stream.is_some())?;
    Ok(playback)
}

pub fn valid_digest(value: &str) -> bool {
    value.len() == 64
        && value
            .bytes()
            .all(|byte| matches!(byte, b'0'..=b'9' | b'a'..=b'f'))
}

pub fn validate_playback(playback: &SegmentPlayback, audio: bool) -> Result<()> {
    if validate_id(&playback.segment_id).is_err()
        || !(1..=MAX_SOURCE_SEGMENT_BYTES).contains(&(playback.bytes as usize))
        || !valid_digest(&playback.sha256)
        || !mp4_mime(&playback.mime_type, audio)
        || !(1..=MAX_SOURCE_SEGMENT_FRAGMENTS).contains(&playback.fragments.len())
        || playback.expires_in_seconds == 0
    {
        return Err(invalid("Preview manifest is outside the admitted profile"));
    }
    let mut offset = 0u32;
    for part in std::iter::once(&playback.initialization).chain(&playback.fragments) {
        if part.offset != offset || part.length == 0 || part.length > playback.bytes - offset {
            return Err(invalid("Preview manifest has invalid fragment extents"));
        }
        offset += part.length;
    }
    if offset != playback.bytes {
        return Err(invalid(
            "Preview fragments do not cover the complete byte count",
        ));
    }
    Ok(())
}
