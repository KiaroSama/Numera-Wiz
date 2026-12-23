//! Review a linear gain against an exact captured stereo mix.
use super::{EntityId, ProjectId, Revision, invalid, limit, validate_track_gain};
use crate::{
    DomainError, Result,
    audio_analysis::Decibels,
    time::{Rational, TimeRange},
};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

pub const COMMAND: &str = "audio.mix_peak_normalize.plan";
pub const SAMPLE_RATE: u32 = 48_000;
pub const MAX_ORIGINALS: usize = 2;
pub const MAX_WINDOW_SECONDS: i64 = 2;

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Input {
    pub sequence_id: EntityId,
    pub revision: Revision,
    pub range: TimeRange,
    #[schemars(range(min = -4800, max = -100))]
    pub target_centidbfs: i16,
}

impl Input {
    pub fn validate(&self) -> Result<()> {
        self.range.validate()?;
        if !(-4800..=-100).contains(&self.target_centidbfs) {
            return Err(invalid("Mix peak target must be -48.00 to -1.00 dBFS"));
        }
        if self.range.end.checked_sub(self.range.start)? > Rational::new(MAX_WINDOW_SECONDS, 1)? {
            return Err(limit("Mix peak review admits at most two seconds"));
        }
        Ok(())
    }
}

#[derive(Debug, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Prediction {
    pub gain_centidb: i16,
    pub measured_peak: Decibels,
}

#[derive(Debug, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Review {
    pub project_id: ProjectId,
    pub sequence_id: EntityId,
    pub revision: Revision,
    pub range: TimeRange,
    pub target_centidbfs: i16,
    #[schemars(extend("const" = 48000))]
    pub sample_rate: u32,
    pub samples_per_channel: u64,
    pub original_peak: Decibels,
    pub prediction: Option<Prediction>,
}

pub fn gain_for(target_centidbfs: i16, measured: &Decibels) -> Result<Option<i16>> {
    let Decibels::Finite { micro_db } = measured else {
        return Ok(None);
    };
    let delta = (i64::from(target_centidbfs) * 10_000)
        .checked_sub(*micro_db)
        .ok_or_else(|| invalid("Mix peak difference is outside the integer range"))?;
    let rounded = (delta.unsigned_abs() + 5_000) / 10_000;
    let gain = i16::try_from(rounded)
        .ok()
        .map(|gain| if delta < 0 { -gain } else { gain })
        .filter(|gain| validate_track_gain(*gain).is_ok())
        .ok_or_else(|| {
            DomainError::new(
                "MIX_GAIN_OUT_OF_RANGE",
                "Measured mix needs gain outside the admitted range",
            )
        })?;
    Ok(Some(gain))
}
