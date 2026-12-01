//! Bounded direct observations for explicit committed project source bindings.
use super::{EntityId, ProjectId, Revision, invalid, limit};
use crate::Result;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;

pub const COMMAND: &str = "assets.availability.scan";
pub const MAX_SOURCES: usize = super::package_plan::MAX_DIRECT_ASSETS;
pub const MAX_BYTES: u64 = super::package_plan::MAX_CONTENT_REVIEW_BYTES;

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Input {
    pub revision: Revision,
    #[schemars(length(min = 1, max = MAX_SOURCES), extend("uniqueItems" = true))]
    pub source_ids: Vec<EntityId>,
}

impl Input {
    pub fn validate(&self) -> Result<()> {
        if self.source_ids.is_empty() || self.source_ids.len() > MAX_SOURCES {
            return Err(limit("Select between 1 and 32 project sources to check"));
        }
        if self.source_ids.iter().collect::<BTreeSet<_>>().len() != self.source_ids.len() {
            return Err(invalid(
                "Source availability selection contains duplicate bindings",
            ));
        }
        Ok(())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Status {
    Available,
    Missing,
    Changed,
    Unavailable,
    Unsupported,
    ByteBudget,
}

#[derive(Debug, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Row {
    pub source_binding_id: EntityId,
    pub status: Status,
}

#[derive(Debug, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Report {
    pub project_id: ProjectId,
    pub selection: Input,
    #[schemars(length(min = 1, max = MAX_SOURCES))]
    pub items: Vec<Row>,
}
