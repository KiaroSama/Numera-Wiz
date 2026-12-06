//! Resolve a gap from committed clip occupancy on the exact sequence clock.
pub use super::marker_navigation::Direction;
use super::{EntityId, ProjectId, Revision, invalid, limit};
use crate::time::{Rational, TimeRange};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

pub const COMMAND: &str = "timeline.navigate_gap";

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Input {
    pub sequence_id: EntityId,
    pub revision: Revision,
    pub at: Rational,
    pub direction: Direction,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub track_id: Option<EntityId>,
}

impl Input {
    pub fn validate(&self) -> crate::Result<()> {
        validate_anchor(self.at)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Neighbor {
    pub project_id: ProjectId,
    pub selection: Input,
    pub gap: Option<TimeRange>,
}

fn validate_anchor(at: Rational) -> crate::Result<()> {
    if at < Rational::ZERO {
        return Err(invalid("Gap navigation requires a nonnegative playhead"));
    }
    Ok(())
}

pub fn nearest_gap(
    spans: &mut [TimeRange],
    at: Rational,
    direction: Direction,
) -> crate::Result<Option<TimeRange>> {
    validate_anchor(at)?;
    if spans.len() > crate::media::MAX_CLIPS {
        return Err(limit("Gap navigation exceeds the clip limit"));
    }
    for span in &*spans {
        span.validate()?;
    }
    spans.sort_unstable_by_key(|span| span.start);

    let mut covered = Rational::ZERO;
    let mut previous = None;
    for span in spans {
        if span.start > covered && direction.includes(covered, at) {
            let gap = TimeRange {
                start: covered,
                end: span.start,
            };
            if direction == Direction::Next {
                return Ok(Some(gap));
            }
            previous = Some(gap);
        }
        covered = covered.max(span.end);
    }
    Ok(previous)
}
