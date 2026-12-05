//! An absolute packet-clock interval for verified stream copy.
use crate::{
    DomainError, Result,
    time::{Rational, TimeRange},
};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct CutInput {
    pub asset_id: String,
    pub output: String,
    pub range: TimeRange,
    pub chapters: ChapterPolicy,
    #[serde(default, skip_serializing_if = "CutStrategy::is_copy")]
    pub strategy: CutStrategy,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub picture: Option<AccuratePicture>,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum CutStrategy {
    #[default]
    Copy,
    Accurate,
}

impl CutStrategy {
    fn is_copy(&self) -> bool {
        matches!(self, Self::Copy)
    }
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct AccuratePicture {
    pub stream_index: u32,
    pub audio: crate::video_retime::AudioPolicy,
}

impl CutInput {
    pub fn picture_retime(&self) -> Result<Option<crate::video_retime::RetimeInput>> {
        match (self.strategy, self.picture) {
            (CutStrategy::Copy, None) => {
                validate(self.range)?;
                Ok(None)
            }
            (CutStrategy::Accurate, Some(picture)) => {
                self.range.validate()?;
                crate::video_retime::milliseconds(self.range.start)?;
                crate::video_retime::milliseconds(self.range.end)?;
                Ok(Some(crate::video_retime::RetimeInput {
                    asset_id: self.asset_id.clone(),
                    output: self.output.clone(),
                    video_stream: picture.stream_index,
                    range: self.range,
                    tempo_hundredths: 100,
                    reverse: false,
                    audio: picture.audio,
                }))
            }
            _ => Err(DomainError::new(
                "VALIDATION_ERROR",
                "An accurate picture cut requires a stream and an explicit audio policy",
            )),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SplitInput {
    pub asset_id: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    #[schemars(length(min = 2, max = 16))]
    pub outputs: Vec<SplitOutput>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub removed_ranges: Option<SplitRemoval>,
    pub chapters: ChapterPolicy,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SplitRemoval {
    pub window: TimeRange,
    #[schemars(length(min = 1, max = 64))]
    pub ranges: Vec<TimeRange>,
    #[schemars(length(min = 2, max = 16))]
    pub destinations: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SplitOutput {
    pub output: String,
    pub range: TimeRange,
}

impl SplitInput {
    pub fn resolve(mut self) -> Result<Self> {
        if let Some(removal) = self.removed_ranges.take() {
            if !self.outputs.is_empty() {
                return Err(DomainError::new(
                    "VALIDATION_ERROR",
                    "Choose explicit outputs or removed ranges for a packet split",
                ));
            }
            self.outputs = removal.resolve()?;
        }
        validate_ranges(self.outputs.iter().map(|item| item.range))?;
        let mut outputs = BTreeSet::new();
        for item in &self.outputs {
            if item.output.is_empty() || item.output.len() > 16384 || !outputs.insert(&item.output)
            {
                return Err(DomainError::new(
                    "VALIDATION_ERROR",
                    "Split outputs require distinct bounded destination paths",
                ));
            }
        }
        Ok(self)
    }
}

impl SplitRemoval {
    fn resolve(self) -> Result<Vec<SplitOutput>> {
        validate(self.window)?;
        if !(1..=64).contains(&self.ranges.len()) {
            return Err(DomainError::new(
                "VALIDATION_ERROR",
                "Specify one to sixty-four removal intervals",
            ));
        }
        let mut removed: Vec<_> = self
            .ranges
            .into_iter()
            .filter_map(|range| {
                let start = range.start.max(self.window.start);
                let end = range.end.min(self.window.end);
                (start < end).then_some(TimeRange { start, end })
            })
            .collect();
        removed.sort_unstable_by_key(|range| (range.start, range.end));
        let mut keeps = Vec::new();
        let mut cursor = self.window.start;
        for range in removed {
            if cursor < range.start {
                keeps.push(TimeRange {
                    start: cursor,
                    end: range.start,
                });
            }
            cursor = cursor.max(range.end);
        }
        if cursor < self.window.end {
            keeps.push(TimeRange {
                start: cursor,
                end: self.window.end,
            });
        }
        if keeps.is_empty() {
            return Err(DomainError::new(
                "NO_KEEP_INTERVALS",
                "The removed ranges cover the entire packet split window",
            ));
        }
        if keeps.len() != self.destinations.len() {
            return Err(DomainError::new(
                "VALIDATION_ERROR",
                "Provide one destination per retained interval in source order",
            ));
        }
        Ok(keeps
            .into_iter()
            .zip(self.destinations)
            .map(|(range, output)| SplitOutput { output, range })
            .collect())
    }
}

pub fn validate_ranges(ranges: impl ExactSizeIterator<Item = TimeRange>) -> Result<()> {
    if !(2..=16).contains(&ranges.len()) {
        return Err(DomainError::new(
            "VALIDATION_ERROR",
            "A packet split requires two to sixteen output intervals",
        ));
    }
    let mut previous_end = Rational::ZERO;
    for range in ranges {
        validate(range)?;
        if range.start < previous_end {
            return Err(DomainError::new(
                "INVALID_TIME",
                "Split intervals must be in source order and cannot overlap",
            ));
        }
        previous_end = range.end;
    }
    Ok(())
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum ChapterPolicy {
    Drop,
}

pub fn ffmpeg_time(value: Rational) -> Result<String> {
    let scaled = i128::from(value.numerator()) * 1_000_000;
    let denominator = i128::from(value.denominator());
    if scaled < 0 || scaled % denominator != 0 || scaled / denominator > i128::from(i64::MAX) {
        return Err(DomainError::new(
            "INVALID_TIME",
            "Packet-cut endpoints must be exact nonnegative FFmpeg microseconds",
        ));
    }
    let us = scaled / denominator;
    Ok(format!("{}.{:06}", us / 1_000_000, us % 1_000_000))
}

pub fn validate(range: TimeRange) -> Result<()> {
    range.validate()?;
    ffmpeg_time(range.start)?;
    ffmpeg_time(range.end)?;
    Ok(())
}
