//! Resolve one exact sequence marker start relative to a captured playhead.
use super::{EntityId, ProjectId, Revision};
use crate::time::Rational;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

pub const COMMAND: &str = "markers.navigate";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Direction {
    Previous,
    Next,
}
impl Direction {
    pub fn includes(self, marker: Rational, anchor: Rational) -> bool {
        match self {
            Self::Previous => marker < anchor,
            Self::Next => marker > anchor,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Input {
    pub sequence_id: EntityId,
    pub revision: Revision,
    pub at: Rational,
    pub direction: Direction,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Target {
    pub id: EntityId,
    pub at: Rational,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Neighbor {
    pub project_id: ProjectId,
    pub selection: Input,
    pub frame_rate: Rational,
    pub marker: Option<Target>,
}
