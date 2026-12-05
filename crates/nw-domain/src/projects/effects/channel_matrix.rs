//! A bounded affine channel matrix in display RGB8.
use super::{Result, invalid};
use schemars::{JsonSchema, Schema};
use serde::{Deserialize, Serialize};
use serde_json::json;

pub const MAX_CHANNEL_MIX_BASIS_POINTS: i16 = 20_000;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ChannelMixSettings {
    /// Red output row in input red, green, blue and offset order.
    #[schemars(schema_with = "row_schema")]
    pub red: [i16; 4],
    /// Green output row in input red, green, blue and offset order.
    #[schemars(schema_with = "row_schema")]
    pub green: [i16; 4],
    /// Blue output row in input red, green, blue and offset order.
    #[schemars(schema_with = "row_schema")]
    pub blue: [i16; 4],
    pub monochrome: bool,
}

impl Default for ChannelMixSettings {
    fn default() -> Self {
        Self {
            red: [10_000, 0, 0, 0],
            green: [0, 10_000, 0, 0],
            blue: [0, 0, 10_000, 0],
            monochrome: false,
        }
    }
}

impl ChannelMixSettings {
    pub(super) fn validate(&self) -> Result<()> {
        let accepted = -MAX_CHANNEL_MIX_BASIS_POINTS..=MAX_CHANNEL_MIX_BASIS_POINTS;
        if self
            .red
            .iter()
            .chain(&self.green)
            .chain(&self.blue)
            .any(|value| !accepted.contains(value))
        {
            return Err(invalid(
                "Channel Mix coefficients and offsets must be within ±20000 basis points",
            ));
        }
        Ok(())
    }
}

fn row_schema(_: &mut schemars::SchemaGenerator) -> Schema {
    Schema::try_from(json!({
        "type":"array","minItems":4,"maxItems":4,
        "items":{"type":"integer",
            "minimum":-MAX_CHANNEL_MIX_BASIS_POINTS,"maximum":MAX_CHANNEL_MIX_BASIS_POINTS},
    }))
    .expect("Channel Mix row schema")
}
