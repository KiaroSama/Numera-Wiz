//! Exact original stream coordinates retained by a registered placement.
use super::{SourceSpan, invalid};
use crate::{
    DomainError, Result,
    time::{Rational, TimeRange},
};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Deserialize, Eq, JsonSchema, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Axis {
    OriginalPts,
    AssetRelative,
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, JsonSchema, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct RegisteredClock {
    #[schemars(extend("const" = 1))]
    pub version: u8,
    pub axis: Axis,
    pub time_base: Rational,
    pub asset_origin: Rational,
    pub stream_start: Rational,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stream_end: Option<Rational>,
}

impl RegisteredClock {
    pub fn validate(&self) -> Result<()> {
        if self.version != 1
            || self.time_base <= Rational::ZERO
            || self.asset_origin > self.stream_start
            || self.stream_end.is_some_and(|end| end <= self.stream_start)
        {
            return Err(invalid("Invalid registered source clock"));
        }
        Ok(())
    }

    pub fn relative_window(&self, span: SourceSpan) -> Result<TimeRange> {
        self.validate()?;
        let original = match self.axis {
            Axis::OriginalPts => span,
            Axis::AssetRelative => SourceSpan {
                start: self.asset_origin.checked_add(span.start)?,
                end: self.asset_origin.checked_add(span.end)?,
            },
        };
        if original.start < self.stream_start
            || self.stream_end.is_some_and(|end| original.end > end)
        {
            return Err(invalid(
                "Requested source span exceeds the declared original stream interval",
            ));
        }
        let range = TimeRange {
            start: original.start.checked_sub(self.asset_origin)?,
            end: original.end.checked_sub(self.asset_origin)?,
        };
        range.validate()?;
        Ok(range)
    }
}

pub fn review_required() -> DomainError {
    DomainError::new(
        "SOURCE_CLOCK_REVIEW_REQUIRED",
        "This retained clip has no recorded original source clock. Place the source again using the intended clock.",
    )
    .field("source_range")
}
