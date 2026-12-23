//! Lower RGB byte arithmetic settings to the canonical effect requests.
use super::{WriteContext, model};
use anyhow::Result;
use clap::Args;
use model::effects::{
    AddInput, ArithmeticOperation, ArithmeticOverflow, PictureEffect, SignalDomain, UpdateInput,
};
use nw_domain::commands::Request;

#[derive(Args)]
struct Settings {
    /// and, or, xor, add, subtract, difference, min, max, block-above, block-below, slice, multiply, or screen.
    #[arg(long, value_parser = operation)]
    operation: ArithmeticOperation,
    /// Three comma-separated operands in red, green, blue order, each from 0 to 255.
    #[arg(long, value_parser = rgb_bytes, allow_hyphen_values = true)]
    operands_rgb: [u8; 3],
    #[arg(long)]
    bypass: bool,
    /// Repeat with one canonical enable-key JSON object per option.
    #[arg(long = "enable-key")]
    enable_keys: Vec<String>,
}

impl Settings {
    fn effect(self) -> Result<PictureEffect> {
        let effect = PictureEffect::Arithmetic {
            signal_domain: SignalDomain::Rgb8,
            operation: self.operation,
            operands_rgb: self.operands_rgb,
            overflow: ArithmeticOverflow::Clip,
            bypass: self.bypass,
            enable_keys: self
                .enable_keys
                .iter()
                .map(|key| serde_json::from_str(key))
                .collect::<std::result::Result<Vec<_>, _>>()?,
        };
        effect.validate()?;
        Ok(effect)
    }
}

#[derive(Args)]
pub struct Add {
    #[command(flatten)]
    context: WriteContext,
    #[arg(long)]
    clip: String,
    #[command(flatten)]
    settings: Settings,
}

impl Add {
    pub(super) fn prepare(self) -> Result<Request> {
        let input = AddInput {
            clip_id: model::EntityId::parse(self.clip)?,
            effect: self.settings.effect()?,
        };
        self.context
            .request("effects.add", serde_json::to_value(input)?)
    }
}

#[derive(Args)]
pub struct Update {
    #[command(flatten)]
    target: Add,
    /// Identifies the committed channel arithmetic effect.
    #[arg(long = "effect")]
    effect_id: String,
    /// Optional zero-based position in the regular effect stack.
    #[arg(long)]
    index: Option<usize>,
}

impl Update {
    pub(super) fn prepare(self) -> Result<Request> {
        let Add {
            context,
            clip,
            settings,
        } = self.target;
        let input = UpdateInput {
            clip_id: model::EntityId::parse(clip)?,
            effect_id: model::EntityId::parse(self.effect_id)?,
            effect: settings.effect()?,
            index: self.index,
        };
        context.request("effects.update", serde_json::to_value(input)?)
    }
}

fn operation(value: &str) -> std::result::Result<ArithmeticOperation, String> {
    use ArithmeticOperation as Op;
    match value {
        "and" => Ok(Op::And),
        "or" => Ok(Op::Or),
        "xor" => Ok(Op::Xor),
        "add" => Ok(Op::Add),
        "subtract" => Ok(Op::Subtract),
        "difference" => Ok(Op::Difference),
        "min" => Ok(Op::Min),
        "max" => Ok(Op::Max),
        "block-above" => Ok(Op::BlockAbove),
        "block-below" => Ok(Op::BlockBelow),
        "slice" => Ok(Op::Slice),
        "multiply" => Ok(Op::Multiply),
        "screen" => Ok(Op::Screen),
        _ => Err("Choose an operation shown in --help".into()),
    }
}

fn rgb_bytes(value: &str) -> std::result::Result<[u8; 3], String> {
    let invalid = || "Use exactly three comma-separated RGB integers from 0 to 255".to_owned();
    value
        .split(',')
        .take(4)
        .map(|part| part.trim().parse())
        .collect::<std::result::Result<Vec<u8>, _>>()
        .map_err(|_| invalid())?
        .try_into()
        .map_err(|_| invalid())
}
