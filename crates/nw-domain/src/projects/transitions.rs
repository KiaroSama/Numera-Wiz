//! An opaque dip at an adjacent cut, with one authored handle on each source clock.
use super::{EntityId, Rational, Result, invalid};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

pub const ADD: &str = "transitions.add_dip_to_black";
pub const REMOVE: &str = "transitions.remove_dip_to_black";
pub const CAPABILITY: &str = "nw.transition.dip.black";
pub const MAX_SIDE_FRAMES: u16 = 120;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum DipSide {
    Outgoing,
    Incoming,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct DipArm {
    pub side: DipSide,
    pub peer_clip: EntityId,
    pub source_anchor: Rational,
    pub source_frame_step: Rational,
    #[schemars(range(min = 1, max = 120))]
    pub frames_per_side: u16,
}

impl DipArm {
    pub fn validate(&self) -> Result<()> {
        if self.source_anchor < Rational::ZERO
            || self.source_frame_step <= Rational::ZERO
            || !(1..=MAX_SIDE_FRAMES).contains(&self.frames_per_side)
        {
            return Err(invalid(
                "Dip needs a nonnegative source anchor, forward clock, and 1 to 120 frames per side",
            ));
        }
        Ok(())
    }
}

#[derive(Debug, Clone, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct AddDip {
    pub outgoing_clip: EntityId,
    pub incoming_clip: EntityId,
    #[schemars(range(min = 1, max = 120))]
    pub frames_per_side: u16,
}

#[derive(Debug, Clone, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct RemoveDip {
    pub clip_id: EntityId,
    pub transition_id: EntityId,
}
