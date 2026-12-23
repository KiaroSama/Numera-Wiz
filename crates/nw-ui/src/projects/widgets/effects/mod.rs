//! The shared clip Inspector edits a revision-bound draft through project commands.
mod actions;
mod arithmetic;
mod channel_matrix;
mod curves;
mod draft_panel;
mod draft_refresh;
mod luma_range;
mod minimax;

#[cfg(test)]
pub(in crate::projects) use curves::exercise_draft as exercise_curves_draft;
pub(in crate::projects) use draft_refresh::{EFFECT_DRAFT_CLOSED, reconcile_effect_draft};

use super::*;
use nw_domain::projects::{
    EntityId,
    effects::{ClipEffect, EnableKeyframe, InvertChannels, PictureEffect, QuarterTurn},
    hash,
};

pub(in crate::projects) enum EffectEdit {
    Add,
    AddBrightnessContrast,
    AddMonochrome,
    AddLumaRange,
    AddPosterize,
    AddGamma,
    AddLevels,
    AddCurves,
    AddTint,
    AddChannelMix,
    AddArithmetic,
    AddMinimax,
    AddBoxBlur,
    AddHorizontalFlip,
    AddVerticalFlip,
    AddCrop,
    AddTransform,
    Update {
        item: ClipEffect,
        index: Option<usize>,
    },
    Remove(EntityId),
}

pub(in crate::projects) struct EffectDraft {
    project: String,
    clip: String,
    id: EntityId,
    baseline: PictureEffect,
    effect: PictureEffect,
    keys: Vec<KeyDraft>,
    next_at: ExactForm,
}

struct KeyDraft {
    id: EntityId,
    at: ExactForm,
    enabled: bool,
}

fn video_clip(group: &Group) -> Option<(&str, &Clip)> {
    let track = group.track.as_ref()?;
    if track.kind != TrackKind::Video {
        return None;
    }
    Some((group.view.clip.as_deref()?, group.clip.as_ref()?))
}

fn editable(group: &Group, clip: &Clip) -> bool {
    group.clip_enabled
        && !clip.locked
        && group.track.as_ref().is_some_and(|track| !track.locked)
        && group
            .sequence
            .as_ref()
            .is_some_and(|sequence| !sequence.locked)
}

fn channel_label(channel: InvertChannels) -> &'static str {
    match channel {
        InvertChannels::Rgb => "RGB",
        InvertChannels::Red => "Red",
        InvertChannels::Green => "Green",
        InvertChannels::Blue => "Blue",
    }
}

fn rotation_label(turn: QuarterTurn) -> &'static str {
    match turn {
        QuarterTurn::None => "None",
        QuarterTurn::Clockwise90 => "90° clockwise",
        QuarterTurn::Counterclockwise90 => "90° counterclockwise",
        QuarterTurn::HalfTurn => "180°",
    }
}

fn time_form(time: Rational) -> ExactForm {
    ExactForm::new(
        &time.numerator().to_string(),
        &time.denominator().to_string(),
    )
}

impl EffectDraft {
    fn new(group: &Group, clip: &str, item: &ClipEffect, source_start: Rational) -> Self {
        Self {
            project: group.key.project.clone(),
            clip: clip.into(),
            id: item.id.clone(),
            baseline: item.effect.clone(),
            effect: item.effect.clone(),
            keys: item
                .effect
                .enable_keys()
                .iter()
                .map(|key| KeyDraft {
                    id: key.id.clone(),
                    at: time_form(key.source_time),
                    enabled: key.enabled,
                })
                .collect(),
            next_at: time_form(source_start),
        }
    }

    pub(in crate::projects) fn item(&self) -> Result<ClipEffect, String> {
        let mut enable_keys = self
            .keys
            .iter()
            .map(|key| {
                Ok(EnableKeyframe {
                    id: key.id.clone(),
                    source_time: key.at.value()?,
                    enabled: key.enabled,
                })
            })
            .collect::<Result<Vec<_>, String>>()?;
        enable_keys.sort_by_key(|key| key.source_time);
        let mut effect = self.effect.clone();
        match &mut effect {
            PictureEffect::Invert {
                enable_keys: keys, ..
            }
            | PictureEffect::BrightnessContrast {
                enable_keys: keys, ..
            }
            | PictureEffect::Monochrome {
                enable_keys: keys, ..
            }
            | PictureEffect::LumaRange {
                enable_keys: keys, ..
            }
            | PictureEffect::Posterize {
                enable_keys: keys, ..
            }
            | PictureEffect::Gamma {
                enable_keys: keys, ..
            }
            | PictureEffect::Levels {
                enable_keys: keys, ..
            }
            | PictureEffect::Curves {
                enable_keys: keys, ..
            }
            | PictureEffect::TwoColorTint {
                enable_keys: keys, ..
            }
            | PictureEffect::ChannelMix {
                enable_keys: keys, ..
            }
            | PictureEffect::Arithmetic {
                enable_keys: keys, ..
            }
            | PictureEffect::Minimax {
                enable_keys: keys, ..
            }
            | PictureEffect::BoxBlur {
                enable_keys: keys, ..
            }
            | PictureEffect::FlipHorizontal {
                enable_keys: keys, ..
            }
            | PictureEffect::FlipVertical {
                enable_keys: keys, ..
            }
            | PictureEffect::Transform {
                enable_keys: keys, ..
            }
            | PictureEffect::CropMask {
                enable_keys: keys, ..
            } => *keys = enable_keys,
            PictureEffect::DipToBlack { .. } => {
                return Err("Use the paired transition controls".into());
            }
        }
        effect.validate().map_err(|error| error.message)?;
        Ok(ClipEffect {
            id: self.id.clone(),
            effect,
        })
    }

    fn add_key(&mut self) -> Result<(), String> {
        let at = self.next_at.value()?;
        if at < Rational::ZERO || self.keys.iter().any(|key| key.at.value().ok() == Some(at)) {
            return Err("Choose a distinct nonnegative source time.".into());
        }
        for attempt in 0..=self.keys.len() {
            let digest = hash(format!("{}:{}:{attempt}", self.id, exact(at)).as_bytes());
            let id = EntityId::parse(format!(
                "{}-{}-{}-{}-{}",
                &digest[..8],
                &digest[8..12],
                &digest[12..16],
                &digest[16..20],
                &digest[20..32],
            ))
            .map_err(|error| error.message)?;
            if self.keys.iter().all(|key| key.id != id) {
                self.keys.push(KeyDraft {
                    id,
                    at: time_form(at),
                    enabled: true,
                });
                return Ok(());
            }
        }
        Err("Could not reserve a distinct hold key identity.".into())
    }
}
