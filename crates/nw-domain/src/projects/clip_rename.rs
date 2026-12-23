//! Change the display name of one committed timeline occurrence.
use super::EntityId;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

pub const COMMAND: &str = "clips.rename";

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Input {
    pub clip_id: EntityId,
    pub name: String,
}
