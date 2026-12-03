//! Locate the observed original frame at one explicitly captured timeline point.
use super::*;

pub const COMMAND: &str = "timeline.match_frame";

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Input {
    pub sequence_id: EntityId,
    pub clip_id: EntityId,
    pub revision: Revision,
    pub at: Rational,
}

impl Input {
    pub fn source_point(&self, clip: &Clip) -> Result<Rational> {
        if clip.sequence_id != self.sequence_id {
            return Err(invalid("Select a clip in the captured sequence"));
        }
        if self.at < clip.sequence_start || self.at >= clip.end()? {
            return Err(DomainError::new(
                "FRAME_MATCH_NOT_FOUND",
                "The selected point is outside that clip",
            ));
        }
        if clip.rate != Rational::new(1, 1)?
            || clip.source_range.start < Rational::ZERO
            || clip.source_range.duration()? != clip.duration
        {
            return Err(DomainError::new(
                "FRAME_MATCH_CLOCK_UNSUPPORTED",
                "Frame matching requires exact unit-rate source mapping",
            ));
        }
        clip.source_range
            .start
            .checked_add(self.at.checked_sub(clip.sequence_start)?)
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SourceFrame {
    #[schemars(range(max = 1000000))]
    pub frame_index: u32,
    pub time_base: Rational,
    pub source_pts: Rational,
    pub duration: Option<Rational>,
}

impl SourceFrame {
    pub fn validate(&self) -> Result<()> {
        if self.source_pts < Rational::ZERO
            || self.time_base <= Rational::ZERO
            || self.frame_index > crate::preview::MAX_FRAME
            || self
                .duration
                .is_some_and(|duration| duration <= Rational::ZERO)
        {
            return Err(invalid(
                "The source frame timing does not match the admitted original clock",
            ));
        }
        grid_tick(
            self.source_pts,
            Rational::new(self.time_base.denominator(), self.time_base.numerator())?,
        )?;
        Ok(())
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Match {
    pub project_id: ProjectId,
    pub selection: Input,
    #[schemars(extend("pattern" = "^[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}$"))]
    pub asset_id: String,
    #[schemars(extend("pattern" = "^[0-9a-f]{64}$"))]
    pub source_sha256: String,
    pub stream_index: u32,
    pub frame: SourceFrame,
}
