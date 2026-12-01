//! Original-stream scene analysis uses exact source presentation timestamps.
use crate::{
    DomainError, Result,
    projects::{EntityId, SourceSpan},
    time::Rational,
};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

pub const COMMAND: &str = "analysis.scenes.plan";
pub const APPLY_COMMAND: &str = "scenes.apply";
pub const PLACE_COMMAND: &str = "scenes.place_subclip";
pub const MAX_SCAN_FRAMES: usize = 8192;
pub const MAX_CANDIDATES: usize = 64;

pub fn parse_time(text: &str) -> Result<Rational> {
    let invalid = || {
        DomainError::new(
            "INVALID_TIME",
            "Enter exact seconds as an integer or fraction",
        )
    };
    if text.len() > 42 {
        return Err(invalid());
    }
    let (num, den) = text.split_once('/').unwrap_or((text, "1"));
    Rational::new(
        num.parse().map_err(|_| invalid())?,
        den.parse().map_err(|_| invalid())?,
    )
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Input {
    pub asset_id: String,
    pub stream_index: u32,
    pub range: SourceSpan,
    #[schemars(range(min = 1, max = 100_000))]
    pub threshold_milli_percent: u32,
}

impl Input {
    pub fn ticks(&self, clock: Rational) -> Result<(i64, i64)> {
        let duration = self.range.duration()?;
        if !(1..=100_000).contains(&self.threshold_milli_percent) {
            return Err(DomainError::new(
                "INVALID_RANGE",
                "Scene threshold must be 1–100000 milli-percent",
            ));
        }
        if duration > Rational::new(120, 1)? {
            return Err(DomainError::new(
                "RESOURCE_LIMIT",
                "Choose a scene scan range of at most 120 seconds",
            ));
        }
        if clock <= Rational::ZERO {
            return Err(DomainError::new(
                "INVALID_PROBE",
                "Registered scene stream has no positive source clock",
            ));
        }
        let inverse = Rational::new(clock.denominator(), clock.numerator())?;
        let on_clock = |time: Rational| {
            let ticks = time.checked_mul(inverse)?;
            if ticks.denominator() != 1 || ticks.numerator() == i64::MIN {
                return Err(DomainError::new(
                    "INVALID_RANGE",
                    "Scene range must land on the registered stream clock",
                ));
            }
            Ok(ticks.numerator())
        };
        Ok((on_clock(self.range.start)?, on_clock(self.range.end)?))
    }
}

#[derive(Debug, PartialEq, Eq, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Candidate {
    pub timestamp: Rational,
    pub source_tick: String,
    pub score_milli_percent: u32,
}

#[derive(Debug, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Report {
    pub selection: Input,
    pub source_sha256: String,
    pub ffmpeg_sha256: String,
    pub time_base: Rational,
    pub scanned_frames: usize,
    pub candidates: Vec<Candidate>,
    pub ffmpeg_arguments: Vec<String>,
}

#[derive(Clone, Copy, Debug, Deserialize, Serialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Mode {
    Cuts,
    Markers,
    Subclips,
}

#[derive(Debug, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct PlaceSubclip {
    pub subclip_id: EntityId,
    pub sequence_id: EntityId,
    pub track_id: EntityId,
    pub sequence_start: Rational,
}

#[derive(Debug, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ApplyInput {
    pub clip_id: EntityId,
    pub mode: Mode,
    pub selection: Input,
    pub source_sha256: String,
    pub ffmpeg_sha256: String,
    #[schemars(length(min = 1, max = 64))]
    pub ticks: Vec<String>,
}

impl ApplyInput {
    pub fn validate_ticks(&self) -> Result<()> {
        if !(1..=MAX_CANDIDATES).contains(&self.ticks.len()) {
            return Err(crate::invalid("Select one to 64 scene boundaries"));
        }
        if self
            .ticks
            .iter()
            .any(|tick| tick.len() > 20 || tick.parse::<i64>().is_err())
        {
            return Err(crate::invalid("Use the exact original integer scene ticks"));
        }
        Ok(())
    }

    /// Use only candidate ticks reproduced by the held original and the pinned component.
    pub fn verified_points(&self, report: &Report) -> Result<Vec<Rational>> {
        if self.selection != report.selection
            || self.source_sha256 != report.source_sha256
            || self.ffmpeg_sha256 != report.ffmpeg_sha256
        {
            return Err(DomainError::new(
                "SCENE_PLAN_CHANGED",
                "Scene scan source, range or FFmpeg identity changed",
            ));
        }
        self.validate_ticks()?;
        let requested: std::collections::BTreeSet<_> = self.ticks.iter().collect();
        let points: Vec<_> = report
            .candidates
            .iter()
            .filter(|candidate| requested.contains(&candidate.source_tick))
            .map(|candidate| candidate.timestamp)
            .collect();
        if points.len() != self.ticks.len()
            || points.windows(2).any(|window| window[0] >= window[1])
        {
            return Err(DomainError::new(
                "INVALID_SCENE_SELECTION",
                "Choose distinct, observed scene ticks from the preview",
            ));
        }
        Ok(points)
    }
}
