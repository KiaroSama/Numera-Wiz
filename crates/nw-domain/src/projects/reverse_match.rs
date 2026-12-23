//! Capture one exact source frame to seek its unique committed timeline occurrence.
use super::*;

pub const COMMAND: &str = "timeline.reverse_match_frame";

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Input {
    pub sequence_id: EntityId,
    pub track_id: EntityId,
    pub revision: Revision,
    pub asset_id: String,
    #[schemars(extend("pattern" = "^[0-9a-f]{64}$"))]
    pub source_sha256: String,
    pub stream_index: u32,
    #[schemars(range(min = 0, max = 1000000))]
    pub frame_index: u32,
}

impl Input {
    pub fn validate(&self) -> Result<()> {
        validate_id(&self.asset_id)?;
        if self.source_sha256.len() != 64
            || !self
                .source_sha256
                .bytes()
                .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
            || self.frame_index > crate::preview::MAX_FRAME
        {
            return Err(invalid(
                "Reverse match needs a registered source digest and bounded decoded frame ordinal",
            ));
        }
        Ok(())
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Match {
    pub project_id: ProjectId,
    pub selection: Input,
    pub clip_id: EntityId,
    pub source_pts: Rational,
    pub timeline_at: Rational,
}
