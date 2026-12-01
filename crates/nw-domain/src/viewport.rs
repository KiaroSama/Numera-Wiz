//! Bounded, ordered control of a timeline view for a named live client session.
use crate::{
    DomainError, Result,
    projects::{EntityId, ProjectId, Revision, invalid},
    time::{Rational, TimeRange},
};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

pub const OPEN: &str = "ui.sessions.open";
pub const INSPECT: &str = "ui.sessions.inspect";
pub const ATTACH: &str = "ui.sessions.attach";
pub const DETACH: &str = "ui.sessions.detach";
pub const PAGE: &str = "ui.timeline.viewport.update";
pub const MAX_WIDTH: u32 = 4096;

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Open {
    pub sequence_id: EntityId,
    pub project_revision: Revision,
    pub range: TimeRange,
    #[schemars(range(min = 1, max = 4096))]
    pub viewport_width: u32,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Target {
    pub session_id: EntityId,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct State {
    pub session_id: EntityId,
    pub session_generation: Revision,
    pub session_revision: Revision,
    pub project_id: ProjectId,
    pub project_revision: Revision,
    pub sequence_id: EntityId,
    pub range: TimeRange,
    #[schemars(range(min = 1, max = 4096))]
    pub viewport_width: u32,
    /// Exact seconds per viewport point.
    pub time_scale: Rational,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Attachment {
    pub state: State,
    pub control_stream_id: EntityId,
    pub next_control_sequence: Revision,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Detach {
    pub session_id: EntityId,
    pub session_generation: Revision,
    pub sequence_id: EntityId,
    pub control_stream_id: EntityId,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Detached {
    pub controller: Detach,
    pub released: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Action {
    Page,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Page {
    pub session_id: EntityId,
    pub session_generation: Revision,
    pub expected_session_revision: Revision,
    pub control_stream_id: EntityId,
    pub control_sequence: Revision,
    pub sequence_id: EntityId,
    pub action: Action,
    #[schemars(extend("enum" = [-1, 1]))]
    pub direction: i8,
    #[schemars(range(min = 1, max = 4096))]
    pub viewport_width: u32,
    pub time_scale: Rational,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Ack {
    pub state: State,
    pub control_stream_id: EntityId,
    pub applied_control_sequence: Revision,
}

pub fn scale(range: TimeRange, viewport_width: u32) -> Result<Rational> {
    range.validate()?;
    if !(1..=MAX_WIDTH).contains(&viewport_width) {
        return Err(invalid(
            "Viewport width must be between 1 and 4096 logical points",
        ));
    }
    range
        .end
        .checked_sub(range.start)?
        .checked_mul(Rational::new(1, i64::from(viewport_width))?)
}

impl Page {
    pub fn validate(&self) -> Result<()> {
        if !matches!(self.direction, -1 | 1)
            || self.control_sequence.0 == 0
            || !(1..=MAX_WIDTH).contains(&self.viewport_width)
            || self.time_scale <= Rational::ZERO
        {
            return Err(invalid(
                "Paging requires an ordered control, a direction of -1 or 1 and a positive viewport scale",
            ));
        }
        Ok(())
    }

    pub fn range_after(&self, state: &State) -> Result<TimeRange> {
        self.validate()?;
        if self.viewport_width != state.viewport_width || self.time_scale != state.time_scale {
            return Err(DomainError::new(
                "SESSION_REVISION_CONFLICT",
                "Viewport scale changed; inspect the current session",
            ));
        }
        let span = state.range.end.checked_sub(state.range.start)?;
        let start = if self.direction == 1 {
            state.range.end
        } else if state.range.start < span {
            Rational::ZERO
        } else {
            state.range.start.checked_sub(span)?
        };
        Ok(TimeRange {
            start,
            end: start.checked_add(span)?,
        })
    }
}
