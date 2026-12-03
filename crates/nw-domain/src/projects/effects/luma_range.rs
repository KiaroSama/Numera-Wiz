//! Define the encoded sRGB8 luma cutoffs used by the Extract visualizer.
use super::{Result, invalid};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

pub const LUMA_RANGE_CAPABILITY: &str = "nw.video.color.luma_range_visualizer";
pub const MAX_LUMA_SOFTNESS_BASIS_POINTS: u16 = 10_000;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct LumaRangeSettings {
    pub low_luma: u8,
    pub high_luma: u8,
    #[schemars(range(max = 10000))]
    pub softness_basis_points: u16,
    pub invert: bool,
}

impl Default for LumaRangeSettings {
    fn default() -> Self {
        Self {
            low_luma: 0,
            high_luma: u8::MAX,
            softness_basis_points: 0,
            invert: false,
        }
    }
}

impl LumaRangeSettings {
    pub(super) fn validate(self) -> Result<()> {
        if self.low_luma >= self.high_luma {
            return Err(invalid("The low luma cutoff must be below the high cutoff"));
        }
        if self.softness_basis_points > MAX_LUMA_SOFTNESS_BASIS_POINTS {
            return Err(invalid(
                "Luma range softness must be between 0 and 10000 basis points",
            ));
        }
        Ok(())
    }
}
