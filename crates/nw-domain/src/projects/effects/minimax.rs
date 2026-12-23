//! Closed encoded RGB8 morphology settings.
use super::{InvertChannels, Result, invalid};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

pub const MINIMAX_CAPABILITY: &str = "nw.video.morphology.min_max";
pub const MAX_MINIMAX_RADIUS_PIXELS: u8 = 4;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum MinimaxOperation {
    Minimum,
    Maximum,
    Opening,
    Closing,
}

impl MinimaxOperation {
    pub const ALL: [Self; 4] = [Self::Minimum, Self::Maximum, Self::Opening, Self::Closing];

    pub const fn label(self) -> &'static str {
        match self {
            Self::Minimum => "Minimum",
            Self::Maximum => "Maximum",
            Self::Opening => "Opening",
            Self::Closing => "Closing",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum MinimaxDirection {
    Both,
    Horizontal,
    Vertical,
}

impl MinimaxDirection {
    pub const ALL: [Self; 3] = [Self::Both, Self::Horizontal, Self::Vertical];

    pub const fn label(self) -> &'static str {
        match self {
            Self::Both => "Both axes",
            Self::Horizontal => "Horizontal",
            Self::Vertical => "Vertical",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct MinimaxSettings {
    pub operation: MinimaxOperation,
    pub direction: MinimaxDirection,
    pub channels: InvertChannels,
    #[schemars(range(max = 4))]
    pub radius_pixels: u8,
}

impl Default for MinimaxSettings {
    fn default() -> Self {
        Self {
            operation: MinimaxOperation::Maximum,
            direction: MinimaxDirection::Both,
            channels: InvertChannels::Rgb,
            radius_pixels: 1,
        }
    }
}

impl MinimaxSettings {
    pub(super) fn validate(self) -> Result<()> {
        if self.radius_pixels > MAX_MINIMAX_RADIUS_PIXELS {
            return Err(invalid("Minimax radius must be between 0 and 4 pixels"));
        }
        Ok(())
    }
}
