//! Explicit project interpretation of an unchanged registered picture source.
use super::{EntityId, Rational, frames, nominal_clock};
use crate::{DomainError, Result, projects::EntityEnvelope};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::value::to_raw_value;

pub const UPDATE: &str = "assets.timecode.update";
pub(crate) const KEY: &str = "numera_source_timecode_v1";
const MAX_TAPE_BYTES: usize = 128;

#[derive(Debug, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct UpdateInput {
    pub source_binding_id: EntityId,
    pub asset_id: EntityId,
    pub change: Change,
}

#[derive(Debug, Deserialize, Serialize, JsonSchema)]
#[serde(tag = "mode", rename_all = "snake_case", deny_unknown_fields)]
pub enum Change {
    Set {
        origin: Origin,
        rate: Rational,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[schemars(length(min = 1, max = 128))]
        tape_name: Option<String>,
    },
    Reset,
}

#[derive(Debug, Deserialize, Serialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum Origin {
    Timecode {
        #[schemars(length(min = 11, max = 11))]
        value: String,
    },
    Frame {
        #[schemars(range(min = 0, max = 5183999))]
        number: u32,
        drop_frame: bool,
    },
}

impl Origin {
    pub fn from_text(value: &str, drop_frame: bool) -> Result<Self> {
        if !value.is_empty() && value.bytes().all(|byte| byte.is_ascii_digit()) {
            let number = value.parse().map_err(|_| invalid_origin())?;
            return Ok(Self::Frame { number, drop_frame });
        }
        if drop_frame {
            return Err(DomainError::new(
                "VALIDATION_ERROR",
                "Use a semicolon in a text drop-frame timecode",
            ));
        }
        Ok(Self::Timecode {
            value: value.to_owned(),
        })
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Interpretation {
    pub timecode: String,
    pub rate: Rational,
    pub drop_frame: bool,
    pub frames_since_midnight: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tape_name: Option<String>,
}

impl UpdateInput {
    pub fn interpretation(&self) -> Result<Option<Interpretation>> {
        let Change::Set {
            origin,
            rate,
            tape_name,
        } = &self.change
        else {
            return Ok(None);
        };
        validate_tape(tape_name.as_deref())?;
        let timecode = match origin {
            Origin::Timecode { value } => value.clone(),
            Origin::Frame { number, drop_frame } => {
                timecode_for_frame(*number, *rate, *drop_frame)?
            }
        };
        let (drop_frame, frames_since_midnight) =
            frames(&timecode, *rate).map_err(|_| invalid_origin())?;
        Ok(Some(Interpretation {
            timecode,
            rate: *rate,
            drop_frame,
            frames_since_midnight,
            tape_name: tape_name.clone(),
        }))
    }
}

pub fn read_interpretation(entity: &EntityEnvelope) -> Result<Option<Interpretation>> {
    let Some(raw) = entity.extensions.get(KEY) else {
        return Ok(None);
    };
    let saved: Interpretation = serde_json::from_str(raw.get()).map_err(|_| invalid_origin())?;
    validate_tape(saved.tape_name.as_deref())?;
    if frames(&saved.timecode, saved.rate).ok()
        != Some((saved.drop_frame, saved.frames_since_midnight))
    {
        return Err(invalid_origin());
    }
    Ok(Some(saved))
}

pub(in crate::projects) fn write_interpretation(
    entity: &mut EntityEnvelope,
    value: Option<&Interpretation>,
) -> Result<()> {
    if let Some(value) = value {
        entity.extensions.insert(
            KEY.into(),
            to_raw_value(value).map_err(|_| invalid_origin())?,
        );
    } else {
        entity.extensions.remove(KEY);
    }
    Ok(())
}

fn validate_tape(tape: Option<&str>) -> Result<()> {
    if tape.is_some_and(|name| {
        name.is_empty() || name.len() > MAX_TAPE_BYTES || name.chars().any(char::is_control)
    }) {
        return Err(DomainError::new(
            "VALIDATION_ERROR",
            "Tape name needs 1-128 UTF-8 bytes of single-line text",
        ));
    }
    Ok(())
}

fn timecode_for_frame(number: u32, rate: Rational, drop_frame: bool) -> Result<String> {
    let (nominal, omitted) = nominal_clock(rate).map_err(|_| invalid_origin())?;
    let slots_per_day = 86_400 * nominal;
    let frames_per_day = slots_per_day - if drop_frame { omitted * 1296 } else { 0 };
    if number >= frames_per_day || drop_frame && omitted == 0 {
        return Err(invalid_origin());
    }
    let slot = if drop_frame {
        let ten_minutes = 600 * nominal - 9 * omitted;
        let omitted_minutes = 9 * (number / ten_minutes)
            + (number % ten_minutes).saturating_sub(omitted) / (60 * nominal - omitted);
        number + omitted * omitted_minutes
    } else {
        number
    };
    let seconds = slot / nominal;
    let delimiter = if drop_frame { ';' } else { ':' };
    Ok(format!(
        "{:02}:{:02}:{:02}{delimiter}{:02}",
        seconds / 3600,
        seconds / 60 % 60,
        seconds % 60,
        slot % nominal
    ))
}

fn invalid_origin() -> DomainError {
    DomainError::new(
        "INVALID_SOURCE_TIMECODE",
        "Choose a valid source timecode or a frame count within one day at the admitted rate",
    )
}
