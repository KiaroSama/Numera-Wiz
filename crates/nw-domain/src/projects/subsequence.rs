//! Explicit copy-only subsequence creation.
use super::*;
use crate::time::TimeRange;
use std::collections::BTreeSet;

pub const COMMAND: &str = "sequences.extract_subsequence";
pub const MAX_TRACKS: usize = 16;
pub const MAX_CLIPS: usize = 64;

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Input {
    pub sequence_id: EntityId,
    #[schemars(length(min = 1, max = 16), extend("uniqueItems" = true))]
    pub track_ids: Vec<EntityId>,
    pub range: TimeRange,
    pub name: String,
    pub source_removal: bool,
}

impl Input {
    pub fn validate(&self) -> Result<()> {
        label(&self.name)?;
        self.range.validate()?;
        if self.source_removal {
            return Err(invalid(
                "Subsequence extraction keeps the original sequence",
            ));
        }
        if self.track_ids.is_empty() || self.track_ids.len() > MAX_TRACKS {
            return Err(limit("Choose one to sixteen subsequence tracks"));
        }
        if self.track_ids.iter().collect::<BTreeSet<_>>().len() != self.track_ids.len() {
            return Err(invalid("Subsequence tracks must be distinct"));
        }
        Ok(())
    }
}
