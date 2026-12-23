//! Closed per-channel arithmetic in the existing RGB8 picture domain.
use schemars::{JsonSchema, Schema, SchemaGenerator};
use serde::{Deserialize, Serialize};
use serde_json::json;

pub const CHANNEL_ARITHMETIC_CAPABILITY: &str = "nw.video.channels.arithmetic";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum ArithmeticOperation {
    And,
    Or,
    Xor,
    Add,
    Subtract,
    Difference,
    Min,
    Max,
    BlockAbove,
    BlockBelow,
    Slice,
    Multiply,
    Screen,
}

impl ArithmeticOperation {
    pub const ALL: [Self; 13] = [
        Self::And,
        Self::Or,
        Self::Xor,
        Self::Add,
        Self::Subtract,
        Self::Difference,
        Self::Min,
        Self::Max,
        Self::BlockAbove,
        Self::BlockBelow,
        Self::Slice,
        Self::Multiply,
        Self::Screen,
    ];

    pub const fn label(self) -> &'static str {
        match self {
            Self::And => "AND",
            Self::Or => "OR",
            Self::Xor => "XOR",
            Self::Add => "Add",
            Self::Subtract => "Subtract",
            Self::Difference => "Difference",
            Self::Min => "Minimum",
            Self::Max => "Maximum",
            Self::BlockAbove => "Block above",
            Self::BlockBelow => "Block below",
            Self::Slice => "Slice",
            Self::Multiply => "Multiply",
            Self::Screen => "Screen",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum ArithmeticOverflow {
    Clip,
}

pub(super) fn operands_schema(_: &mut SchemaGenerator) -> Schema {
    Schema::try_from(json!({
        "type":"array","minItems":3,"maxItems":3,
        "items":{"type":"integer","minimum":0,"maximum":u8::MAX},
    }))
    .expect("Channel arithmetic operand schema")
}
