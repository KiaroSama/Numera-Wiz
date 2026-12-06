//! Versioned clip effect values and source-clock hold lanes.
use super::transitions::DipArm;
use super::{EntityId, Rational, Result, invalid, limit};
use crate::DomainError;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;

mod arithmetic;
mod channel_matrix;
mod curves;
mod luma_range;
mod minimax;
pub use arithmetic::{ArithmeticOperation, ArithmeticOverflow, CHANNEL_ARITHMETIC_CAPABILITY};
pub use channel_matrix::{ChannelMixSettings, MAX_CHANNEL_MIX_BASIS_POINTS};
pub use curves::{
    CURVES_CAPABILITY, CurveInterpolation, CurvePoint, CurvesSettings, MAX_CURVE_POINTS,
    MIN_CURVE_POINTS,
};
pub use luma_range::{LUMA_RANGE_CAPABILITY, LumaRangeSettings, MAX_LUMA_SOFTNESS_BASIS_POINTS};
pub use minimax::{
    MAX_MINIMAX_RADIUS_PIXELS, MINIMAX_CAPABILITY, MinimaxDirection, MinimaxOperation,
    MinimaxSettings,
};

/// A documented processor boundary, separate from the runnable effect types.
#[derive(Debug, Serialize)]
pub struct DocumentedUnavailableEffect {
    capability_id: &'static str,
    label: &'static str,
    category: &'static str,
    boundary: &'static str,
    reason: &'static str,
    runnable: bool,
}

pub const DOCUMENTED_UNAVAILABLE_EFFECTS: &[DocumentedUnavailableEffect] = &[
    DocumentedUnavailableEffect {
        capability_id: "nw.audio.cleanup.dereverb",
        label: "DeReverb",
        category: "unsupported_semantics",
        boundary: "Late-reverberation suppression using a delayed spectral reverberation model.",
        reason: "No admitted route for the specifically identified semantic function in the pinned FFmpeg profile.",
        runnable: false,
    },
];

pub const CLIP_EFFECTS_EXTENSION: &str = "numera_clip_effects_v1";
pub const MAX_EFFECTS: usize = 4;
pub const MAX_ENABLE_KEYS: usize = 16;
pub const MAX_BRIGHTNESS_STEPS: i16 = 255;
pub const MAX_CONTRAST_BASIS_POINTS: u16 = 40_000;
pub const MAX_CROP_BASIS_POINTS: u16 = 9_999;
pub const MAX_POSITION_BASIS_POINTS: i16 = 10_000;
pub const MIN_POSTERIZE_LEVELS: u8 = 2;
pub const DEFAULT_POSTERIZE_LEVELS: u8 = 7;
pub const MIN_GAMMA_EXPONENT_TENTHS: u8 = 1;
pub const MAX_GAMMA_EXPONENT_TENTHS: u8 = 28;
pub const IDENTITY_GAMMA_EXPONENT_TENTHS: u8 = 10;
pub const MIN_LEVELS_GAMMA_HUNDREDTHS: u16 = 10;
pub const MAX_LEVELS_GAMMA_HUNDREDTHS: u16 = 1000;
pub const DEFAULT_LEVELS_GAMMA_HUNDREDTHS: u16 = 100;
pub const MAX_TINT_AMOUNT_BASIS_POINTS: u16 = 10_000;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum InvertChannels {
    Rgb,
    Red,
    Green,
    Blue,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema, Default)]
#[serde(rename_all = "snake_case")]
pub enum BoxBlurStrength {
    #[default]
    Light,
    Medium,
    Heavy,
}

impl BoxBlurStrength {
    pub const ALL: [Self; 3] = [Self::Light, Self::Medium, Self::Heavy];

    pub const fn radius(self) -> u32 {
        match self {
            Self::Light => 2,
            Self::Medium => 5,
            Self::Heavy => 10,
        }
    }

    pub const fn label(self) -> &'static str {
        match self {
            Self::Light => "Light",
            Self::Medium => "Medium",
            Self::Heavy => "Heavy",
        }
    }

    pub fn validate_raster(self, (width, height): (u32, u32)) -> Result<()> {
        if width.min(height) < self.radius() * 2 {
            return Err(invalid(
                "Box blur requires both raster axes to be at least twice its radius",
            ));
        }
        Ok(())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum SignalDomain {
    Rgb8,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct LevelsSettings {
    pub input_black: u8,
    pub input_white: u8,
    pub output_black: u8,
    pub output_white: u8,
    #[schemars(range(min = 10, max = 1000))]
    pub gamma_hundredths: u16,
}

impl Default for LevelsSettings {
    fn default() -> Self {
        Self {
            input_black: 0,
            input_white: 255,
            output_black: 0,
            output_white: 255,
            gamma_hundredths: DEFAULT_LEVELS_GAMMA_HUNDREDTHS,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SrgbTintSettings {
    pub black_rgb: [u8; 3],
    pub white_rgb: [u8; 3],
    #[schemars(range(max = 10000))]
    pub amount_basis_points: u16,
}

impl Default for SrgbTintSettings {
    fn default() -> Self {
        Self {
            black_rgb: [0; 3],
            white_rgb: [255; 3],
            amount_basis_points: MAX_TINT_AMOUNT_BASIS_POINTS,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum MonochromeMethod {
    LuminanceMatrix,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum MonochromeSignal {
    Srgb8,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema, Default)]
#[serde(deny_unknown_fields)]
pub struct CropMargins {
    #[schemars(range(max = 9999))]
    pub left_basis_points: u16,
    #[schemars(range(max = 9999))]
    pub top_basis_points: u16,
    #[schemars(range(max = 9999))]
    pub right_basis_points: u16,
    #[schemars(range(max = 9999))]
    pub bottom_basis_points: u16,
}

impl CropMargins {
    pub fn validate(self) -> Result<()> {
        let horizontal = u32::from(self.left_basis_points) + u32::from(self.right_basis_points);
        let vertical = u32::from(self.top_basis_points) + u32::from(self.bottom_basis_points);
        if horizontal > u32::from(MAX_CROP_BASIS_POINTS)
            || vertical > u32::from(MAX_CROP_BASIS_POINTS)
        {
            return Err(invalid(
                "Opposite crop margins must total less than 10000 basis points",
            ));
        }
        Ok(())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema, Default)]
#[serde(rename_all = "snake_case")]
pub enum QuarterTurn {
    #[default]
    None,
    #[serde(rename = "clockwise_90")]
    Clockwise90,
    #[serde(rename = "counterclockwise_90")]
    Counterclockwise90,
    HalfTurn,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema, Default)]
#[serde(deny_unknown_fields)]
pub struct AffinePlacement {
    pub rotation: QuarterTurn,
    #[schemars(range(min = -10000, max = 10000))]
    pub horizontal_basis_points: i16,
    #[schemars(range(min = -10000, max = 10000))]
    pub vertical_basis_points: i16,
}

impl AffinePlacement {
    pub fn validate(self) -> Result<()> {
        let accepted = -MAX_POSITION_BASIS_POINTS..=MAX_POSITION_BASIS_POINTS;
        if !accepted.contains(&self.horizontal_basis_points)
            || !accepted.contains(&self.vertical_basis_points)
        {
            return Err(invalid(
                "Picture position must be within one canvas dimension per axis",
            ));
        }
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct EnableKeyframe {
    pub id: EntityId,
    pub source_time: Rational,
    pub enabled: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "capability_id", deny_unknown_fields)]
pub enum PictureEffect {
    #[serde(rename = "nw.video.color.invert_channels")]
    Invert {
        channels: InvertChannels,
        #[schemars(range(max = 10000))]
        mix_basis_points: u16,
        bypass: bool,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        #[schemars(length(max = 16))]
        enable_keys: Vec<EnableKeyframe>,
    },
    #[serde(rename = "nw.video.color.brightness_contrast")]
    BrightnessContrast {
        signal_domain: SignalDomain,
        #[schemars(range(min = -255, max = 255))]
        brightness_steps: i16,
        #[schemars(range(max = 40000))]
        contrast_basis_points: u16,
        bypass: bool,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        #[schemars(length(max = 16))]
        enable_keys: Vec<EnableKeyframe>,
    },
    #[serde(rename = "nw.video.color.monochrome")]
    Monochrome {
        method: MonochromeMethod,
        signal_domain: MonochromeSignal,
        bypass: bool,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        #[schemars(length(max = 16))]
        enable_keys: Vec<EnableKeyframe>,
    },
    #[serde(rename = "nw.video.color.luma_range_visualizer")]
    LumaRange {
        signal_domain: MonochromeSignal,
        settings: LumaRangeSettings,
        bypass: bool,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        #[schemars(length(max = 16))]
        enable_keys: Vec<EnableKeyframe>,
    },
    #[serde(rename = "nw.video.color.posterize")]
    Posterize {
        signal_domain: SignalDomain,
        #[schemars(range(min = 2, max = 255))]
        levels: u8,
        bypass: bool,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        #[schemars(length(max = 16))]
        enable_keys: Vec<EnableKeyframe>,
    },
    #[serde(rename = "nw.video.color.gamma")]
    Gamma {
        signal_domain: SignalDomain,
        #[schemars(range(min = 1, max = 28))]
        exponent_tenths: u8,
        bypass: bool,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        #[schemars(length(max = 16))]
        enable_keys: Vec<EnableKeyframe>,
    },
    #[serde(rename = "nw.video.color.levels")]
    Levels {
        signal_domain: SignalDomain,
        settings: LevelsSettings,
        bypass: bool,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        #[schemars(length(max = 16))]
        enable_keys: Vec<EnableKeyframe>,
    },
    #[serde(rename = "nw.video.color.curves")]
    Curves {
        signal_domain: SignalDomain,
        settings: CurvesSettings,
        bypass: bool,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        #[schemars(length(max = 16))]
        enable_keys: Vec<EnableKeyframe>,
    },
    #[serde(rename = "nw.video.color.two_color_tint")]
    TwoColorTint {
        settings: SrgbTintSettings,
        bypass: bool,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        #[schemars(length(max = 16))]
        enable_keys: Vec<EnableKeyframe>,
    },
    #[serde(rename = "nw.video.color.channel_matrix")]
    ChannelMix {
        signal_domain: SignalDomain,
        settings: ChannelMixSettings,
        bypass: bool,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        #[schemars(length(max = 16))]
        enable_keys: Vec<EnableKeyframe>,
    },
    #[serde(rename = "nw.video.channels.arithmetic")]
    Arithmetic {
        signal_domain: SignalDomain,
        operation: ArithmeticOperation,
        #[schemars(schema_with = "arithmetic::operands_schema")]
        operands_rgb: [u8; 3],
        overflow: ArithmeticOverflow,
        bypass: bool,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        #[schemars(length(max = 16))]
        enable_keys: Vec<EnableKeyframe>,
    },
    #[serde(rename = "nw.video.morphology.min_max")]
    Minimax {
        signal_domain: SignalDomain,
        settings: MinimaxSettings,
        bypass: bool,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        #[schemars(length(max = 16))]
        enable_keys: Vec<EnableKeyframe>,
    },
    #[serde(rename = "nw.video.blur.box")]
    BoxBlur {
        signal_domain: SignalDomain,
        strength: BoxBlurStrength,
        bypass: bool,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        #[schemars(length(max = 16))]
        enable_keys: Vec<EnableKeyframe>,
    },
    #[serde(rename = "nw.video.geometry.flip_horizontal")]
    FlipHorizontal {
        bypass: bool,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        #[schemars(length(max = 16))]
        enable_keys: Vec<EnableKeyframe>,
    },
    #[serde(rename = "nw.video.geometry.flip_vertical")]
    FlipVertical {
        bypass: bool,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        #[schemars(length(max = 16))]
        enable_keys: Vec<EnableKeyframe>,
    },
    #[serde(rename = "nw.video.mask.crop")]
    CropMask {
        margins: CropMargins,
        bypass: bool,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        #[schemars(length(max = 16))]
        enable_keys: Vec<EnableKeyframe>,
    },
    #[serde(rename = "nw.video.geometry.transform")]
    Transform {
        placement: AffinePlacement,
        bypass: bool,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        #[schemars(length(max = 16))]
        enable_keys: Vec<EnableKeyframe>,
    },
    #[serde(rename = "nw.transition.dip.black")]
    DipToBlack { arm: DipArm },
}

impl PictureEffect {
    pub fn capability_id(&self) -> &'static str {
        match self {
            Self::Invert { .. } => "nw.video.color.invert_channels",
            Self::BrightnessContrast { .. } => "nw.video.color.brightness_contrast",
            Self::Monochrome { .. } => "nw.video.color.monochrome",
            Self::LumaRange { .. } => LUMA_RANGE_CAPABILITY,
            Self::Posterize { .. } => "nw.video.color.posterize",
            Self::Gamma { .. } => "nw.video.color.gamma",
            Self::Levels { .. } => "nw.video.color.levels",
            Self::Curves { .. } => CURVES_CAPABILITY,
            Self::TwoColorTint { .. } => "nw.video.color.two_color_tint",
            Self::ChannelMix { .. } => "nw.video.color.channel_matrix",
            Self::Arithmetic { .. } => CHANNEL_ARITHMETIC_CAPABILITY,
            Self::Minimax { .. } => MINIMAX_CAPABILITY,
            Self::BoxBlur { .. } => "nw.video.blur.box",
            Self::FlipHorizontal { .. } => "nw.video.geometry.flip_horizontal",
            Self::FlipVertical { .. } => "nw.video.geometry.flip_vertical",
            Self::Transform { .. } => "nw.video.geometry.transform",
            Self::CropMask { .. } => "nw.video.mask.crop",
            Self::DipToBlack { .. } => super::transitions::CAPABILITY,
        }
    }

    pub fn bypassed(&self) -> bool {
        match self {
            Self::Invert { bypass, .. }
            | Self::BrightnessContrast { bypass, .. }
            | Self::Monochrome { bypass, .. }
            | Self::LumaRange { bypass, .. }
            | Self::Posterize { bypass, .. }
            | Self::Gamma { bypass, .. }
            | Self::Levels { bypass, .. }
            | Self::Curves { bypass, .. }
            | Self::TwoColorTint { bypass, .. }
            | Self::ChannelMix { bypass, .. }
            | Self::Arithmetic { bypass, .. }
            | Self::Minimax { bypass, .. }
            | Self::BoxBlur { bypass, .. }
            | Self::FlipHorizontal { bypass, .. }
            | Self::FlipVertical { bypass, .. }
            | Self::Transform { bypass, .. }
            | Self::CropMask { bypass, .. } => *bypass,
            Self::DipToBlack { .. } => false,
        }
    }

    pub fn enable_keys(&self) -> &[EnableKeyframe] {
        match self {
            Self::Invert { enable_keys, .. }
            | Self::BrightnessContrast { enable_keys, .. }
            | Self::Monochrome { enable_keys, .. }
            | Self::LumaRange { enable_keys, .. }
            | Self::Posterize { enable_keys, .. }
            | Self::Gamma { enable_keys, .. }
            | Self::Levels { enable_keys, .. }
            | Self::Curves { enable_keys, .. }
            | Self::TwoColorTint { enable_keys, .. }
            | Self::ChannelMix { enable_keys, .. }
            | Self::Arithmetic { enable_keys, .. }
            | Self::Minimax { enable_keys, .. }
            | Self::BoxBlur { enable_keys, .. }
            | Self::FlipHorizontal { enable_keys, .. }
            | Self::FlipVertical { enable_keys, .. }
            | Self::Transform { enable_keys, .. }
            | Self::CropMask { enable_keys, .. } => enable_keys,
            Self::DipToBlack { .. } => &[],
        }
    }

    pub fn validate(&self) -> Result<()> {
        match self {
            Self::Transform { placement, .. } => placement.validate()?,
            Self::CropMask { margins, .. } => margins.validate()?,
            Self::ChannelMix { settings, .. } => settings.validate()?,
            Self::Curves { settings, .. } => settings.validate()?,
            Self::LumaRange { settings, .. } => settings.validate()?,
            Self::Minimax { settings, .. } => settings.validate()?,
            Self::Posterize { levels, .. } if *levels < MIN_POSTERIZE_LEVELS => {
                return Err(invalid(
                    "Posterize requires 2 to 255 levels per RGB channel",
                ));
            }
            Self::Gamma {
                exponent_tenths, ..
            } if !(MIN_GAMMA_EXPONENT_TENTHS..=MAX_GAMMA_EXPONENT_TENTHS)
                .contains(exponent_tenths) =>
            {
                return Err(invalid("Gamma exponent must be between 0.1 and 2.8"));
            }
            Self::DipToBlack { arm } => return arm.validate(),
            Self::TwoColorTint { settings, .. }
                if settings.amount_basis_points > MAX_TINT_AMOUNT_BASIS_POINTS =>
            {
                return Err(invalid(
                    "Tint amount must be between 0 and 10000 basis points",
                ));
            }
            Self::Levels { settings, .. }
                if !(MIN_LEVELS_GAMMA_HUNDREDTHS..=MAX_LEVELS_GAMMA_HUNDREDTHS)
                    .contains(&settings.gamma_hundredths) =>
            {
                return Err(invalid(
                    "Levels midpoint gamma must be between 0.1 and 10.0",
                ));
            }
            Self::Invert {
                mix_basis_points, ..
            } if *mix_basis_points > 10_000 => {
                return Err(invalid(
                    "Invert mix must be between 0 and 10000 basis points",
                ));
            }
            Self::BrightnessContrast {
                brightness_steps,
                contrast_basis_points,
                ..
            } if !(-MAX_BRIGHTNESS_STEPS..=MAX_BRIGHTNESS_STEPS).contains(brightness_steps)
                || *contrast_basis_points > MAX_CONTRAST_BASIS_POINTS =>
            {
                return Err(invalid(
                    "Brightness steps must be between -255 and 255 and contrast must be between 0 and 40000 basis points",
                ));
            }
            _ => {}
        }
        let enable_keys = self.enable_keys();
        if enable_keys.len() > MAX_ENABLE_KEYS {
            return Err(limit("A clip effect admits at most 16 enable keyframes"));
        }
        let mut ids = BTreeSet::new();
        let mut previous = None;
        for key in enable_keys {
            if !ids.insert(&key.id)
                || key.source_time < Rational::ZERO
                || previous.is_some_and(|at| at >= key.source_time)
            {
                return Err(invalid(
                    "Enable keyframes require distinct IDs and strictly increasing nonnegative source times",
                ));
            }
            previous = Some(key.source_time);
        }
        Ok(())
    }

    pub fn has_alpha_curve(&self) -> bool {
        matches!(self, Self::Curves { settings, .. } if settings.alpha.is_some())
    }

    pub fn enabled_at(&self, at: Rational) -> bool {
        if self.bypassed() {
            return false;
        }
        let enable_keys = self.enable_keys();
        let next = enable_keys.partition_point(|key| key.source_time <= at);
        enable_keys
            .get(next.saturating_sub(1))
            .is_none_or(|key| key.enabled)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ClipEffect {
    pub id: EntityId,
    pub effect: PictureEffect,
}

pub(crate) fn single_curves(stack: &[ClipEffect]) -> bool {
    matches!(
        stack,
        [ClipEffect {
            effect: PictureEffect::Curves { .. },
            ..
        }]
    )
}

pub(crate) fn encoded_alpha(alpha: f64) -> Option<u8> {
    let value = (alpha * 255.0).round() as u8;
    (value != u8::MAX).then_some(value)
}

pub fn validate_stack(stack: &[ClipEffect]) -> Result<()> {
    if stack.len() > MAX_EFFECTS {
        return Err(limit("A clip admits at most four picture effects"));
    }
    if stack.len() > 1 && stack.iter().any(|item| item.effect.has_alpha_curve()) {
        return Err(DomainError::new(
            "UNSUPPORTED_COMPOSITION",
            "A generated alpha curve requires a single Curves effect",
        ));
    }
    let mut ids = BTreeSet::new();
    for (index, item) in stack.iter().enumerate() {
        if !ids.insert(&item.id) {
            return Err(invalid("Clip effect IDs must be distinct"));
        }
        if matches!(item.effect, PictureEffect::DipToBlack { .. }) && index + 1 != stack.len() {
            return Err(invalid("A clip transition must follow all picture effects"));
        }
        item.effect.validate()?;
    }
    Ok(())
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct AddInput {
    pub clip_id: EntityId,
    pub effect: PictureEffect,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct UpdateInput {
    pub clip_id: EntityId,
    pub effect_id: EntityId,
    pub effect: PictureEffect,
    #[serde(default)]
    pub index: Option<usize>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct RemoveInput {
    pub clip_id: EntityId,
    pub effect_id: EntityId,
}
