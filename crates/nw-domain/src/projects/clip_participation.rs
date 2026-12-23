//! Explicit enable, disable and per-member toggle on committed timeline clips.
use super::{EntityId, LinkPolicy, MAX_CHANGES, limit};
use crate::Result;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

pub const COMMAND: &str = "clips.update";

#[derive(Debug, Clone, Copy, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Toggle {
    ToggleEach,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, JsonSchema)]
#[serde(untagged)]
pub enum Enabled {
    Set(bool),
    Toggle(Toggle),
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Input {
    #[schemars(length(min = 1, max = 128))]
    pub clip_ids: Vec<EntityId>,
    pub enabled: Enabled,
    pub link_policy: LinkPolicy,
}

impl Input {
    pub(super) fn checked_ids(mut self) -> Result<Vec<EntityId>> {
        if self.clip_ids.is_empty() || self.clip_ids.len() > MAX_CHANGES {
            return Err(limit("Choose one to 128 clip IDs"));
        }
        self.clip_ids.sort_unstable();
        self.clip_ids.dedup();
        Ok(self.clip_ids)
    }
}
