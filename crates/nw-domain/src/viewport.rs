//! Bounded, ordered control of a timeline view for a named live client session.
use crate::{
    DomainError, Result,
    projects::{EntityId, ProjectId, Revision, TrackKind, invalid},
    time::{Rational, TimeRange},
};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

pub const OPEN: &str = "ui.sessions.open";
pub const INSPECT: &str = "ui.sessions.inspect";
pub const ATTACH: &str = "ui.sessions.attach";
pub const DETACH: &str = "ui.sessions.detach";
pub const PAGE: &str = "ui.timeline.viewport.update";
pub const TRACK_HEIGHTS: &str = "ui.timeline.track_heights.update";
pub const MAX_WIDTH: u32 = 4096;
pub const DEFAULT_TRACK_HEIGHT: u16 = 32;
const MIN_TRACK_HEIGHT: u16 = 24;
const MAX_TRACK_HEIGHT: u16 = 240;
const HEIGHT_STEP: u16 = 12;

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
    #[serde(default, skip_serializing_if = "TrackHeights::is_default")]
    pub track_heights: TrackHeights,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct TrackHeights {
    #[schemars(range(min = 24, max = 240))]
    pub video: u16,
    #[schemars(range(min = 24, max = 240))]
    pub audio: u16,
}

impl Default for TrackHeights {
    fn default() -> Self {
        Self {
            video: DEFAULT_TRACK_HEIGHT,
            audio: DEFAULT_TRACK_HEIGHT,
        }
    }
}

impl TrackHeights {
    fn is_default(&self) -> bool {
        *self == Self::default()
    }

    pub fn validate(self) -> Result<()> {
        if [self.video, self.audio]
            .into_iter()
            .any(|height| !(MIN_TRACK_HEIGHT..=MAX_TRACK_HEIGHT).contains(&height))
        {
            return Err(invalid(
                "Live track heights must be between 24 and 240 logical points",
            ));
        }
        Ok(())
    }

    pub fn for_kind(self, kind: TrackKind) -> u16 {
        match kind {
            TrackKind::Video => self.video,
            TrackKind::Audio => self.audio,
        }
    }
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

#[derive(Debug, Clone, Copy, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum HeightDirection {
    Increase,
    Decrease,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ResizeTracks {
    pub session_id: EntityId,
    pub session_generation: Revision,
    pub expected_session_revision: Revision,
    pub control_stream_id: EntityId,
    pub control_sequence: Revision,
    pub sequence_id: EntityId,
    pub media_kind: TrackKind,
    pub direction: HeightDirection,
}

impl ResizeTracks {
    pub fn validate(&self) -> Result<()> {
        if self.control_sequence.0 == 0 {
            return Err(invalid("Track heights require an ordered viewport control"));
        }
        Ok(())
    }

    pub fn heights_after(&self, state: &State) -> Result<TrackHeights> {
        self.validate()?;
        let mut heights = state.track_heights;
        let height = match self.media_kind {
            TrackKind::Video => &mut heights.video,
            TrackKind::Audio => &mut heights.audio,
        };
        *height = match self.direction {
            HeightDirection::Increase => height.saturating_add(HEIGHT_STEP).min(MAX_TRACK_HEIGHT),
            HeightDirection::Decrease => height.saturating_sub(HEIGHT_STEP).max(MIN_TRACK_HEIGHT),
        };
        Ok(heights)
    }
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
