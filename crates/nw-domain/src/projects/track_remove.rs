//! Explicit policies for a reversible removal of one empty timeline track.
use super::EntityId;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

pub const COMMAND: &str = "tracks.remove";

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum ContentPolicy {
    RequireEmpty,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum ReroutePolicy {
    RejectDependents,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Input {
    pub sequence_id: EntityId,
    pub track_ids: [EntityId; 1],
    pub content_policy: ContentPolicy,
    pub reroute_policy: ReroutePolicy,
}

impl Input {
    pub fn empty(sequence_id: EntityId, track_id: EntityId) -> Self {
        Self {
            sequence_id,
            track_ids: [track_id],
            content_policy: ContentPolicy::RequireEmpty,
            reroute_policy: ReroutePolicy::RejectDependents,
        }
    }
}
