//! Lower CLI matrix coefficients to the canonical clip effect.
use super::*;
use model::effects::{AddInput, ChannelMixSettings, PictureEffect, SignalDomain};

#[derive(Args)]
pub struct Input {
    #[command(flatten)]
    context: WriteContext,
    #[arg(long)]
    clip: String,
    /// Red output row in input red, green, blue and offset order, in basis points.
    #[arg(long, default_value = "10000,0,0,0", value_parser = row, allow_hyphen_values = true)]
    red: [i16; 4],
    /// Green output row in input red, green, blue and offset order, in basis points.
    #[arg(long, default_value = "0,10000,0,0", value_parser = row, allow_hyphen_values = true)]
    green: [i16; 4],
    /// Blue output row in input red, green, blue and offset order, in basis points.
    #[arg(long, default_value = "0,0,10000,0", value_parser = row, allow_hyphen_values = true)]
    blue: [i16; 4],
    /// Use the red row for all output channels.
    #[arg(long)]
    monochrome: bool,
    #[arg(long)]
    bypass: bool,
    /// Repeat with one canonical enable-key JSON object per option.
    #[arg(long = "enable-key")]
    enable_keys: Vec<String>,
}

fn row(value: &str) -> std::result::Result<[i16; 4], String> {
    let invalid = || "Use four comma-separated signed integer coefficients".to_owned();
    value
        .split(',')
        .take(5)
        .map(|part| part.trim().parse())
        .collect::<std::result::Result<Vec<i16>, _>>()
        .map_err(|_| invalid())?
        .try_into()
        .map_err(|_| invalid())
}

impl Input {
    pub(super) fn prepare(self) -> Result<Request> {
        let effect = PictureEffect::ChannelMix {
            signal_domain: SignalDomain::Rgb8,
            settings: ChannelMixSettings {
                red: self.red,
                green: self.green,
                blue: self.blue,
                monochrome: self.monochrome,
            },
            bypass: self.bypass,
            enable_keys: self
                .enable_keys
                .iter()
                .map(|key| serde_json::from_str(key))
                .collect::<std::result::Result<Vec<_>, _>>()?,
        };
        effect.validate()?;
        let input = AddInput {
            clip_id: model::EntityId::parse(self.clip)?,
            effect,
        };
        self.context
            .request("effects.add", serde_json::to_value(input)?)
    }
}
