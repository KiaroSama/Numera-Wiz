//! Shared identity checks for client copies of an exact program playback capture.
use super::{
    MAX_PROGRAM_PLAYBACK_BYTES, PROGRAM_PLAYBACK_COMMAND, PROGRAM_PLAYBACK_MAX_SECONDS,
    ProgramPlaybackRequest, ProgramSegmentInput,
};
use crate::{
    DomainError, Result,
    artifacts::ARTIFACT_CHUNK_BYTES,
    commands::{self, Request},
    projects::grid_tick,
    time::{Rational, TimeRange},
};
use serde_json::Value;
use sha2::{Digest, Sha256};

pub const PROGRAM_PATH: &str = "/api/v1/previews/program";
pub const PROGRAM_MONITOR_HEADER: &str = "x-numera-program-monitor";
pub const PROGRAM_MONITOR_REQUEST: &str = "v1";
pub const PROGRAM_MONITOR_LEASE_SECONDS: u64 = 4;
pub const PROGRAM_AUDIO_RATE: i64 = 48_000;

pub struct ProgramAudioBoundary {
    pub sample_frames: u64,
    pub end: Rational,
}

/// Program sound starts at the exact selected origin and plays only complete
/// output samples. The trailing fraction of a sample stays in the video range.
pub fn program_audio_boundary(range: TimeRange) -> Result<ProgramAudioBoundary> {
    range.validate()?;
    let duration = range.end.checked_sub(range.start)?;
    let whole_samples = i128::from(duration.numerator()) * i128::from(PROGRAM_AUDIO_RATE)
        / i128::from(duration.denominator());
    let samples = i64::try_from(whole_samples)
        .map_err(|_| DomainError::new("INVALID_RANGE", "Program sound exceeds its sample count"))?;
    let end = range
        .start
        .checked_add(Rational::new(samples, PROGRAM_AUDIO_RATE)?)?;
    Ok(ProgramAudioBoundary {
        sample_frames: samples as u64,
        end,
    })
}

/// Availability of the current native presentation clock for an exact selected range.
pub fn validate_native_monitor_timing(range: TimeRange, rate: Rational) -> Result<()> {
    range.validate()?;
    let duration = range.end.checked_sub(range.start)?;
    if rate <= Rational::ZERO
        || rate > Rational::new(60, 1)?
        || duration > Rational::new(PROGRAM_PLAYBACK_MAX_SECONDS, 1)?
    {
        return Err(DomainError::new(
            "INVALID_NATIVE_PREVIEW",
            "Native playback requires up to ten minutes at up to 60 fps",
        ));
    }
    for point in [range.start, range.end] {
        grid_tick(point, rate)?;
    }
    Ok(())
}

pub fn from_manifest(request: &Request, result: &Value) -> Result<ProgramPlaybackRequest> {
    let selected: ProgramSegmentInput = commands::parse(request.params.clone())?;
    let accepted: ProgramPlaybackRequest = commands::parse(result["request"].clone())?;
    selected.range.validate()?;
    if request.command.id != PROGRAM_PLAYBACK_COMMAND
        || result.as_object().is_none_or(|object| object.len() != 3)
        || result["path"].as_str() != Some(PROGRAM_PATH)
        || result["method"].as_str() != Some("POST")
        || request.project.as_ref().map(|project| project.id.as_str())
            != Some(accepted.project_id.as_str())
        || accepted.selection != selected
        || selected.range.end.checked_sub(selected.range.start)?
            > Rational::new(PROGRAM_PLAYBACK_MAX_SECONDS, 1)?
    {
        return Err(DomainError::new(
            "INVALID_RESPONSE",
            "Program manifest changed the selected route, revision or range",
        ));
    }
    Ok(accepted)
}

pub fn mp4_mime(value: &str, audio: bool) -> bool {
    let tail = if audio { ", mp4a.40.2\"" } else { "\"" };
    value
        .strip_prefix("video/mp4; codecs=\"avc1.")
        .and_then(|codec| codec.strip_suffix(tail))
        .is_some_and(|codec| codec.len() == 6 && codec.bytes().all(|byte| byte.is_ascii_hexdigit()))
}

#[derive(Debug, Eq, PartialEq)]
pub struct ProgramStreamIdentity {
    pub bytes: u64,
    sha256: [u8; 32],
}

#[derive(Default)]
pub struct ProgramStreamVerifier {
    bytes: u64,
    sha256: Sha256,
}

impl ProgramStreamVerifier {
    pub fn received(&self) -> u64 {
        self.bytes
    }

    pub fn push(&mut self, bytes: &[u8]) -> Result<()> {
        if bytes.len() > ARTIFACT_CHUNK_BYTES
            || bytes.len() as u64 > MAX_PROGRAM_PLAYBACK_BYTES.saturating_sub(self.bytes)
        {
            return Err(DomainError::new(
                "RESOURCE_LIMIT",
                "Program preview exceeds its byte limit",
            ));
        }
        self.bytes += bytes.len() as u64;
        self.sha256.update(bytes);
        Ok(())
    }

    pub fn finish(self) -> Result<ProgramStreamIdentity> {
        if self.bytes == 0 {
            return Err(DomainError::new(
                "INVALID_RESPONSE",
                "Program playback returned no bytes",
            ));
        }
        Ok(ProgramStreamIdentity {
            bytes: self.bytes,
            sha256: self.sha256.finalize().into(),
        })
    }
}
