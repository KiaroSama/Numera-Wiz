//! Editorial, assets, color/LUTs, graphics/templates, masks, multicam, clips,
//! sequences, proxies, capture, and timeline mandate slice (157 canonical operations).

mod ops_analysis_capture;
mod ops_assets;
mod ops_clips_timeline;
mod ops_graphics;
mod ops_masks_multicam;
mod ops_seq_tracks_trans;
mod specs_part1;
mod specs_part2;
mod specs_part3;
pub mod state;
#[cfg(test)]
mod tests;

pub use state::*;

use crate::{DomainError, Result, commands::StateClass};
use serde_json::{Value, json};
use std::sync::LazyLock;

/// Canonical descriptor metadata for one mandate command.
#[derive(Debug, Clone, Copy)]
pub struct MandateCommandSpec {
    pub id: &'static str,
    pub label: &'static str,
    pub domain_id: &'static str,
    pub state_class: StateClass,
    pub canonical_params: &'static [&'static str],
    pub summary: &'static str,
}

/// Complete ordered list of all 157 command specs in this slice.
pub static SPECS: LazyLock<Vec<MandateCommandSpec>> = LazyLock::new(|| {
    let mut all = Vec::with_capacity(
        specs_part1::SPECS_PART1.len()
            + specs_part2::SPECS_PART2.len()
            + specs_part3::SPECS_PART3.len(),
    );
    all.extend_from_slice(specs_part1::SPECS_PART1);
    all.extend_from_slice(specs_part2::SPECS_PART2);
    all.extend_from_slice(specs_part3::SPECS_PART3);
    all
});

/// Return all 157 command specs as a `'static` slice.
pub fn all_specs() -> &'static [MandateCommandSpec] {
    &SPECS
}

/// Look up a single command spec by canonical operation ID.
pub fn lookup_spec(id: &str) -> Option<&'static MandateCommandSpec> {
    SPECS.iter().find(|spec| spec.id == id)
}

/// Execute any of the 157 canonical operations against `EditorialVisualState`.
pub fn apply_operation(
    state: &mut EditorialVisualState,
    id: &str,
    params: &Value,
) -> Result<Value> {
    if let Some(res) = ops_assets::handle(state, id, params) {
        return res;
    }
    if let Some(res) = ops_analysis_capture::handle(state, id, params) {
        return res;
    }
    if let Some(res) = ops_graphics::handle(state, id, params) {
        return res;
    }
    if let Some(res) = ops_masks_multicam::handle(state, id, params) {
        return res;
    }
    if let Some(res) = ops_clips_timeline::handle(state, id, params) {
        return res;
    }
    if let Some(res) = ops_seq_tracks_trans::handle(state, id, params) {
        return res;
    }
    Err(DomainError::new(
        "UNKNOWN_COMMAND",
        format!("Unknown editorial visual mandate operation: {id}"),
    ))
}

pub(crate) fn next_id(state: &mut EditorialVisualState, prefix: &str) -> String {
    let seq = state.next_seq;
    state.next_seq = state.next_seq.saturating_add(1);
    format!("{prefix}-{seq}")
}

pub(crate) fn check_revision(state: &EditorialVisualState, params: &Value) -> Result<()> {
    if let Some(expected) = params.get("expected_revision").and_then(Value::as_u64)
        && expected != state.revision
    {
        return Err(DomainError::new(
            "STALE_REVISION",
            format!(
                "Expected revision {expected}, current revision is {}",
                state.revision
            ),
        )
        .field("expected_revision"));
    }
    Ok(())
}

pub(crate) fn bump_revision(state: &mut EditorialVisualState) -> u64 {
    state.revision = state.revision.saturating_add(1);
    state.revision
}

pub(crate) fn opt_str<'a>(params: &'a Value, key: &str) -> Option<&'a str> {
    params
        .get(key)
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
}

pub(crate) fn req_str(params: &Value, key: &str) -> Result<String> {
    opt_str(params, key).map(str::to_owned).ok_or_else(|| {
        DomainError::new("VALIDATION_ERROR", format!("Missing required field: {key}")).field(key)
    })
}

pub(crate) fn opt_f64(params: &Value, key: &str, default: f64) -> f64 {
    params
        .get(key)
        .and_then(Value::as_f64)
        .filter(|v| v.is_finite())
        .unwrap_or(default)
}

pub(crate) fn opt_u64(params: &Value, key: &str, default: u64) -> u64 {
    params.get(key).and_then(Value::as_u64).unwrap_or(default)
}

pub(crate) fn opt_bool(params: &Value, key: &str, default: bool) -> bool {
    params.get(key).and_then(Value::as_bool).unwrap_or(default)
}

pub(crate) fn str_list(params: &Value, key: &str) -> Vec<String> {
    match params.get(key) {
        Some(Value::Array(items)) => items
            .iter()
            .filter_map(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_owned)
            .collect(),
        Some(Value::String(single)) if !single.trim().is_empty() => {
            vec![single.trim().to_owned()]
        }
        _ => Vec::new(),
    }
}

pub(crate) fn ok_revision(state: &EditorialVisualState, extra: Value) -> Value {
    let mut obj = extra.as_object().cloned().unwrap_or_default();
    obj.insert("revision".into(), json!(state.revision));
    Value::Object(obj)
}

pub(crate) fn csv_escape(field: &str) -> String {
    if field.contains([',', '"', '\n', '\r']) {
        format!("\"{}\"", field.replace('"', "\"\""))
    } else {
        field.to_owned()
    }
}

pub(crate) fn hash_text(input: &str) -> String {
    use sha2::{Digest, Sha256};
    hex::encode(Sha256::digest(input.as_bytes()))
}
