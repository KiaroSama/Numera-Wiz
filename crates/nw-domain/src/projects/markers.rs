//! Clocked sequence marker metadata shared by all editing clients.
use super::{EntityId, grid_tick, invalid};
use crate::{Result, time::Rational};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum MarkerColor {
    Blue,
    Green,
    Orange,
    Red,
    Violet,
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum MarkerKind {
    #[default]
    Standard,
    Cue,
}

impl MarkerKind {
    pub(crate) fn is_standard(&self) -> bool {
        *self == Self::Standard
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Standard => "Standard",
            Self::Cue => "Cue",
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SequenceMarkerInput {
    pub sequence_id: EntityId,
    pub name: String,
    pub at: Rational,
    pub length: Rational,
    pub color: MarkerColor,
    #[serde(default, skip_serializing_if = "MarkerKind::is_standard")]
    pub kind: MarkerKind,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(length(max = 1024))]
    pub comment: Option<String>,
}
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SequenceMarkerTarget {
    pub sequence_id: EntityId,
    pub marker_id: EntityId,
}
pub const MARKER_UPDATE: &str = "markers.update";
pub const MAX_MARKER_COMMENT_BYTES: usize = 1024;

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct UpdateMarkerInput {
    pub sequence_id: EntityId,
    pub marker_id: EntityId,
    pub name: String,
    pub at: Rational,
    pub length: Rational,
    pub color: MarkerColor,
    #[serde(default)]
    pub kind: Option<MarkerKind>,
    #[serde(default)]
    #[schemars(length(max = 1024))]
    pub comment: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SequenceMarker {
    pub at: Rational,
    pub length: Rational,
    pub color: MarkerColor,
    #[serde(
        rename = "marker_kind",
        default,
        skip_serializing_if = "MarkerKind::is_standard"
    )]
    pub kind: MarkerKind,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub comment: Option<String>,
}
impl SequenceMarker {
    pub fn position_on(&self, frame_rate: Rational) -> Result<u64> {
        if self.comment.as_ref().is_some_and(|comment| {
            comment.len() > MAX_MARKER_COMMENT_BYTES
                || comment
                    .chars()
                    .any(|character| character.is_control() && !matches!(character, '\n' | '\t'))
        }) {
            return Err(invalid(
                "Marker comment must fit 1024 UTF-8 bytes with only newline and tab controls",
            ));
        }
        if self.length < Rational::ZERO {
            return Err(invalid("Marker length must be nonnegative"));
        }
        let position = grid_tick(self.at, frame_rate)?;
        grid_tick(self.at.checked_add(self.length)?, frame_rate)?;
        Ok(position)
    }
}
