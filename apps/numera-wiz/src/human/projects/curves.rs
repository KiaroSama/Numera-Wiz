//! Lower typed Curves points to the existing durable effect commands.
use super::{WriteContext, model};
use anyhow::Result;
use clap::Args;
use model::effects::{
    AddInput, CurvePoint, CurvesSettings, MAX_CURVE_POINTS, MIN_CURVE_POINTS, PictureEffect,
    SignalDomain, UpdateInput,
};
use nw_domain::commands::Request;

#[derive(Clone)]
struct Curve(Vec<CurvePoint>);

#[derive(Args)]
struct Settings {
    /// Master curve applied after Red, Green and Blue. Omit for identity.
    #[arg(long, value_name = "INPUT:OUTPUT,...", value_parser = points)]
    master: Option<Curve>,
    /// Red curve as comma-separated input:output byte pairs. Omit for identity.
    #[arg(long, value_name = "INPUT:OUTPUT,...", value_parser = points)]
    red: Option<Curve>,
    /// Green curve as comma-separated input:output byte pairs. Omit for identity.
    #[arg(long, value_name = "INPUT:OUTPUT,...", value_parser = points)]
    green: Option<Curve>,
    /// Blue curve as comma-separated input:output byte pairs. Omit for identity.
    #[arg(long, value_name = "INPUT:OUTPUT,...", value_parser = points)]
    blue: Option<Curve>,
    /// Coverage curve for an opted-in generated color. Omit to leave coverage unchanged.
    #[arg(long, value_name = "INPUT:OUTPUT,...", value_parser = points)]
    alpha: Option<Curve>,
    #[arg(long)]
    bypass: bool,
    /// Repeat with one canonical enable-key JSON object per option.
    #[arg(long = "enable-key")]
    enable_keys: Vec<String>,
}

impl Settings {
    fn effect(self) -> Result<PictureEffect> {
        let CurvesSettings {
            interpolation,
            master,
            red,
            green,
            blue,
            ..
        } = CurvesSettings::default();
        let effect = PictureEffect::Curves {
            signal_domain: SignalDomain::Rgb8,
            settings: CurvesSettings {
                interpolation,
                master: self.master.map_or(master, |curve| curve.0),
                red: self.red.map_or(red, |curve| curve.0),
                green: self.green.map_or(green, |curve| curve.0),
                blue: self.blue.map_or(blue, |curve| curve.0),
                alpha: self.alpha.map(|curve| curve.0),
            },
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
    /// Committed effect ID. The supplied settings replace the full effect.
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

fn points(value: &str) -> std::result::Result<Curve, String> {
    let bytes_error = || "Use comma-separated input:output pairs with codes from 0 to 255";
    let mut points = Vec::new();
    for pair in value.split(',').take(MAX_CURVE_POINTS + 1) {
        let (input, output) = pair.split_once(':').ok_or_else(bytes_error)?;
        points.push(CurvePoint {
            input_code: input.trim().parse::<u8>().map_err(|_| bytes_error())?,
            output_code: output.trim().parse::<u8>().map_err(|_| bytes_error())?,
        });
    }
    if !(MIN_CURVE_POINTS..=MAX_CURVE_POINTS).contains(&points.len()) {
        return Err(format!(
            "Use {MIN_CURVE_POINTS} to {MAX_CURVE_POINTS} points per curve"
        ));
    }
    Ok(Curve(points))
}
