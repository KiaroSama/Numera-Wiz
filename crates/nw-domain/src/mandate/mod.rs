//! Unified Wave 2 mandate facade across all 34 command domains (`CD01`–`CD34`).
//!
//! Aggregates `app_workspace` (153 ops), `audio_captions` (65 ops), and
//! `editorial_visual` (157 ops) covering 100% of `donor-commands-coverage-v7.csv`
//! (407 unique canonical IDs, deduplicated cleanly against existing handlers).

pub mod app_workspace;
pub mod audio_captions;
#[cfg(test)]
mod coverage_tests;
pub mod editorial_visual;

use crate::{Result, commands::StateClass};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::BTreeMap;
use std::sync::OnceLock;

/// Shared compact parameter envelope so `commands.list` stays well below `MAX_RESULT_BYTES`.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct MandateParams(pub BTreeMap<String, Value>);

/// Normalized descriptor metadata across all three Wave 2 slices.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct UnifiedSpec {
    pub id: &'static str,
    pub label: &'static str,
    pub domain_id: &'static str,
    pub state_class: StateClass,
    pub summary: &'static str,
}

fn parse_state_class(raw: &str) -> StateClass {
    match raw {
        "bootstrap" => StateClass::Bootstrap,
        "durable_mutation" => StateClass::DurableMutation,
        "volatile_session" => StateClass::VolatileSession,
        _ => StateClass::Query,
    }
}

/// All 375 mandate command descriptors across the three cohesive slices.
pub fn all_specs() -> &'static [UnifiedSpec] {
    static ALL: OnceLock<Vec<UnifiedSpec>> = OnceLock::new();
    ALL.get_or_init(|| {
        let mut out = Vec::with_capacity(
            app_workspace::specs().len()
                + audio_captions::SPECS.len()
                + editorial_visual::all_specs().len(),
        );
        for spec in app_workspace::specs() {
            out.push(UnifiedSpec {
                id: spec.id,
                label: spec.label,
                domain_id: spec.domain_id,
                state_class: parse_state_class(spec.state_class),
                summary: spec.summary,
            });
        }
        for spec in audio_captions::SPECS {
            out.push(UnifiedSpec {
                id: spec.id,
                label: spec.label,
                domain_id: spec.domain_id,
                state_class: spec.state_class,
                summary: spec.summary,
            });
        }
        for spec in editorial_visual::all_specs() {
            out.push(UnifiedSpec {
                id: spec.id,
                label: spec.label,
                domain_id: spec.domain_id,
                state_class: spec.state_class,
                summary: spec.summary,
            });
        }
        out
    })
}

/// Look up a mandate command descriptor by canonical ID.
pub fn lookup(id: &str) -> Option<&'static UnifiedSpec> {
    static INDEX: OnceLock<std::collections::HashMap<&'static str, usize>> = OnceLock::new();
    let specs = all_specs();
    let index = INDEX.get_or_init(|| {
        specs
            .iter()
            .enumerate()
            .map(|(idx, spec)| (spec.id, idx))
            .collect()
    });
    index.get(id).map(|&idx| &specs[idx])
}

/// Which slice owns a given mandate command ID.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MandateSlice {
    AppWorkspace,
    AudioCaptions,
    EditorialVisual,
}

/// Identify the owning slice for a canonical mandate command ID.
pub fn slice_for(id: &str) -> Option<MandateSlice> {
    if app_workspace::lookup(id).is_some() {
        Some(MandateSlice::AppWorkspace)
    } else if audio_captions::SPECS.iter().any(|spec| spec.id == id) {
        Some(MandateSlice::AudioCaptions)
    } else if editorial_visual::lookup_spec(id).is_some() {
        Some(MandateSlice::EditorialVisual)
    } else {
        None
    }
}

/// Aggregate test check verifying descriptor count across all three slices.
pub fn total_spec_count() -> usize {
    all_specs().len()
}

/// Convenience helper validating a mandate JSON payload object.
pub fn parse_params_object(params: Value) -> Result<Value> {
    if params.is_null() {
        return Ok(Value::Object(Default::default()));
    }
    if params.is_object() {
        Ok(params)
    } else {
        Err(crate::DomainError::new(
            "VALIDATION_ERROR",
            "Mandate operation parameters must be a JSON object",
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn unified_specs_lookup_slices_and_params_validation() {
        let specs = all_specs();
        assert_eq!(specs.len(), total_spec_count());
        assert_eq!(specs.len(), 153 + 65 + 157);
        assert!(lookup("app.about").is_some());
        assert!(lookup("captions.add").is_some());
        assert!(lookup("color.spaces.list").is_some());
        assert!(lookup("missing.command").is_none());

        assert_eq!(slice_for("app.about"), Some(MandateSlice::AppWorkspace));
        assert_eq!(slice_for("captions.add"), Some(MandateSlice::AudioCaptions));
        assert_eq!(
            slice_for("color.spaces.list"),
            Some(MandateSlice::EditorialVisual)
        );
        assert_eq!(slice_for("missing.command"), None);

        assert_eq!(parse_params_object(Value::Null).unwrap(), json!({}));
        assert_eq!(
            parse_params_object(json!({"k": "v"})).unwrap(),
            json!({"k": "v"})
        );
        assert_eq!(
            parse_params_object(json!(["bad"])).unwrap_err().code,
            "VALIDATION_ERROR"
        );
    }
}
