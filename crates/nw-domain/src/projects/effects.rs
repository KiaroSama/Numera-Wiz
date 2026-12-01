//! Versioned clip effect values and source-clock hold lanes.
use super::transitions::DipArm;
use super::{EntityId, Rational, Result, invalid, limit};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;

pub const CLIP_EFFECTS_EXTENSION: &str = "numera_clip_effects_v1";
pub const MAX_EFFECTS: usize = 4;
pub const MAX_ENABLE_KEYS: usize = 16;
pub const MAX_BRIGHTNESS_STEPS: i16 = 255;
pub const MAX_CONTRAST_BASIS_POINTS: u16 = 40_000;
pub const MAX_CROP_BASIS_POINTS: u16 = 9_999;
pub const MAX_POSITION_BASIS_POINTS: i16 = 10_000;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum InvertChannels {
    Rgb,
    Red,
    Green,
    Blue,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum SignalDomain {
    Rgb8,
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
            Self::DipToBlack { arm } => return arm.validate(),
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

pub fn validate_stack(stack: &[ClipEffect]) -> Result<()> {
    if stack.len() > MAX_EFFECTS {
        return Err(limit("A clip admits at most four picture effects"));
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
