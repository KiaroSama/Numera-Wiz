//! Gain on explicit audio occurrences, in hundredths of a decibel.
use super::{EntityId, MAX_CHANGES, invalid, limit};
use crate::Result;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;

pub const COMMAND: &str = "audio.gain.update";
pub const MIN_CLIP_GAIN_CENTIDB: i16 = -9600;
pub const MAX_CLIP_GAIN_CENTIDB: i16 = 2400;
pub const MAX_GAIN_ADJUSTMENT_CENTIDB: i16 = MAX_CLIP_GAIN_CENTIDB - MIN_CLIP_GAIN_CENTIDB;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Mode {
    Set,
    Adjust,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Input {
    #[schemars(length(min = 1, max = 128), extend("uniqueItems" = true))]
    pub clip_ids: Vec<EntityId>,
    pub mode: Mode,
    #[schemars(range(min = -12000, max = 12000))]
    pub value_centidb: i16,
}

impl Input {
    pub fn validate(&self) -> Result<()> {
        if self.clip_ids.is_empty() {
            return Err(invalid("Select at least one audio clip"));
        }
        if self.clip_ids.len() > MAX_CHANGES {
            return Err(limit("Audio clip gain exceeds the edit selection budget"));
        }
        if self.clip_ids.iter().collect::<BTreeSet<_>>().len() != self.clip_ids.len() {
            return Err(invalid("Audio clip gain requires unique clip IDs"));
        }
        validate_value(self.mode, self.value_centidb)
    }

    pub(super) fn next_gain(&self, previous: i16) -> Result<i16> {
        // Input validation bounds any adjustment to 12,000 centidB. The sum fits i16.
        let gain = match self.mode {
            Mode::Set => self.value_centidb,
            Mode::Adjust => previous + self.value_centidb,
        };
        validate_clip_gain(gain)?;
        Ok(gain)
    }
}

pub fn validate_value(mode: Mode, value_centidb: i16) -> Result<()> {
    match mode {
        Mode::Set => validate_clip_gain(value_centidb),
        Mode::Adjust => {
            if !(-MAX_GAIN_ADJUSTMENT_CENTIDB..=MAX_GAIN_ADJUSTMENT_CENTIDB)
                .contains(&value_centidb)
            {
                return Err(invalid(
                    "Clip gain adjustment must be between -120.00 and +120.00 dB",
                ));
            }
            Ok(())
        }
    }
}

pub fn validate_clip_gain(gain: i16) -> Result<()> {
    if !(MIN_CLIP_GAIN_CENTIDB..=MAX_CLIP_GAIN_CENTIDB).contains(&gain) {
        return Err(invalid(
            "Audio clip gain must be between -96.00 and +24.00 dB",
        ));
    }
    Ok(())
}
