//! Wave 2B mandate slice: audio profiles, ducking, loudness, music remix,
//! mixer, automation, keyframes, captions, transcripts, narration, components.
mod audio_ops;
mod captions_ops;
mod mixer_ops;
mod specs;
mod state;
#[cfg(test)]
mod tests;
mod transcript_narration_ops;

use crate::{DomainError, Result, commands::StateClass};
use serde_json::Value;

pub use captions_ops::{export_srt, export_vtt, parse_srt, parse_vtt};
pub use specs::SPECS;
pub use state::{
    ActiveGesture, AudioCaptionsState, AudioProfile, AutomationMode, AutomationPass,
    AutomationPoint, Bus, CaptionCue, CaptionStyle, CaptionTrack, ClipAudioState, ComponentEntry,
    Keyframe, MAX_DBFS, MAX_GAIN_DB, MAX_LUFS, MAX_PAN, MIN_DBFS, MIN_GAIN_DB, MIN_LUFS, MIN_PAN,
    NarrationPlan, RemixPlan, RemixSegment, RemixSnapshot, SendRoute, Speaker, Strip, Transcript,
    TranscriptSegment, TranscriptWord,
};

/// Canonical descriptor metadata matching the Wave 2 mandate table shape.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MandateCommandSpec {
    pub id: &'static str,
    pub label: &'static str,
    pub domain_id: &'static str,
    pub state_class: StateClass,
    pub canonical_params: &'static str,
    pub summary: &'static str,
}

/// Dispatch any of the 65 Wave 2B canonical command IDs against `state`.
pub fn apply_operation(state: &mut AudioCaptionsState, id: &str, params: &Value) -> Result<Value> {
    if !params.is_object() {
        return Err(validation_err("params", "params must be a JSON object"));
    }
    if let Some(res) = audio_ops::handle(state, id, params) {
        return res;
    }
    if let Some(res) = mixer_ops::handle(state, id, params) {
        return res;
    }
    if let Some(res) = captions_ops::handle(state, id, params) {
        return res;
    }
    if let Some(res) = transcript_narration_ops::handle(state, id, params) {
        return res;
    }
    Err(DomainError::new(
        "UNKNOWN_COMMAND",
        format!("Unknown audio_captions command: {id}"),
    ))
}

pub(crate) fn validation_err(field: &str, message: impl Into<String>) -> DomainError {
    DomainError::new("VALIDATION_ERROR", message).field(field)
}

pub(crate) fn not_found(kind: &str, id: &str) -> DomainError {
    DomainError::new("OBJECT_NOT_FOUND", format!("{kind} '{id}' not found"))
}

pub(crate) fn opt_str<'a>(params: &'a Value, keys: &[&str]) -> Option<&'a str> {
    for key in keys {
        if let Some(s) = params.get(*key).and_then(Value::as_str) {
            let trimmed = s.trim();
            if !trimmed.is_empty() {
                return Some(trimmed);
            }
        }
    }
    None
}

pub(crate) fn req_str<'a>(params: &'a Value, keys: &[&str]) -> Result<&'a str> {
    opt_str(params, keys).ok_or_else(|| {
        validation_err(
            keys[0],
            format!("missing required non-empty string '{}'", keys[0]),
        )
    })
}

pub(crate) fn opt_f64(params: &Value, keys: &[&str]) -> Option<f64> {
    for key in keys {
        if let Some(n) = params.get(*key).and_then(Value::as_f64)
            && n.is_finite()
        {
            return Some(n);
        }
    }
    None
}

pub(crate) fn req_f64(params: &Value, keys: &[&str]) -> Result<f64> {
    opt_f64(params, keys)
        .ok_or_else(|| validation_err(keys[0], format!("missing finite number '{}'", keys[0])))
}

pub(crate) fn opt_u64(params: &Value, keys: &[&str]) -> Option<u64> {
    for key in keys {
        if let Some(n) = params.get(*key).and_then(Value::as_u64) {
            return Some(n);
        }
    }
    None
}

pub(crate) fn opt_i64(params: &Value, keys: &[&str]) -> Option<i64> {
    for key in keys {
        if let Some(n) = params.get(*key).and_then(Value::as_i64) {
            return Some(n);
        }
    }
    None
}

pub(crate) fn opt_bool(params: &Value, keys: &[&str]) -> Option<bool> {
    for key in keys {
        if let Some(b) = params.get(*key).and_then(Value::as_bool) {
            return Some(b);
        }
    }
    None
}

pub(crate) fn opt_str_list(params: &Value, keys: &[&str]) -> Vec<String> {
    for key in keys {
        if let Some(arr) = params.get(*key).and_then(Value::as_array) {
            return arr
                .iter()
                .filter_map(Value::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_owned)
                .collect();
        }
        if let Some(s) = params.get(*key).and_then(Value::as_str) {
            let trimmed = s.trim();
            if !trimmed.is_empty() {
                return vec![trimmed.to_owned()];
            }
        }
    }
    Vec::new()
}

pub(crate) fn clamp_finite(value: f64, min: f64, max: f64, field: &str) -> Result<f64> {
    if !value.is_finite() {
        return Err(validation_err(field, "value must be finite"));
    }
    Ok(value.clamp(min, max))
}
