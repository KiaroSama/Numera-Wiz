//! Add Edit inputs shared by timeline controls, CLI, and MCP.
use super::{EntityId, MAX_CHANGES, Result, invalid, limit};
use crate::time::Rational;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;

pub const COMMAND: &str = "timeline.add_edit";

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Input {
    pub sequence_id: EntityId,
    pub at_sequence: Rational,
    #[schemars(length(max = 128), extend("uniqueItems" = true))]
    pub selected_clip_ids: Vec<EntityId>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub target_track_id: Option<EntityId>,
}

impl Input {
    pub fn validate(&self) -> Result<()> {
        if self.selected_clip_ids.len() > MAX_CHANGES {
            return Err(limit("Add Edit accepts at most 128 selected clips"));
        }
        if self.at_sequence < Rational::ZERO
            || (self.selected_clip_ids.is_empty() && self.target_track_id.is_none())
        {
            return Err(invalid(
                "Add Edit requires a nonnegative time and a clip selection or focused track",
            ));
        }
        let unique: BTreeSet<_> = self.selected_clip_ids.iter().collect();
        if unique.len() != self.selected_clip_ids.len() {
            return Err(invalid("Use each selected clip ID once"));
        }
        Ok(())
    }
}
