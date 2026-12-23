//! Preserve the exact historical version-one digest layouts.
use super::{Plan, invalid};
use crate::{
    Result,
    mux::{CleanResolution, Stream},
    records::FileIdentity,
};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;

#[derive(Serialize)]
struct HistoricalPlan<'a> {
    id: &'a str,
    creator: &'a str,
    hash: &'a str,
    source: HistoricalSource<'a>,
    output: &'a str,
    ffmpeg: &'a FileIdentity,
    ffprobe: &'a FileIdentity,
    resolution: &'a CleanResolution,
    argv_template: &'a [String],
    created_at: &'a str,
    expires_at: &'a str,
    verification_scope: &'a str,
}

#[derive(Serialize)]
struct HistoricalSource<'a> {
    #[serde(skip_serializing_if = "Option::is_none")]
    display_name: Option<&'a str>,
    id: &'a str,
    creator: &'a str,
    identity: &'a FileIdentity,
    probe: HistoricalProbe<'a>,
}

#[derive(Serialize)]
struct HistoricalProbe<'a> {
    streams: &'a [Stream],
    format: &'a str,
    global_tags: &'a BTreeMap<String, String>,
    chapters: &'a Value,
    verification_scope: &'a str,
}

fn historical_candidate(plan: &Plan) -> HistoricalPlan<'_> {
    let source = &plan.source;
    let probe = &source.probe;
    HistoricalPlan {
        id: &plan.id,
        creator: &plan.creator,
        hash: "",
        source: HistoricalSource {
            display_name: Some(&source.display_name),
            id: &source.id,
            creator: &source.creator,
            identity: &source.identity,
            probe: HistoricalProbe {
                streams: &probe.streams,
                format: &probe.format,
                global_tags: &probe.global_tags,
                chapters: &probe.chapters,
                verification_scope: &probe.verification_scope,
            },
        },
        output: &plan.output,
        ffmpeg: &plan.ffmpeg,
        ffprobe: &plan.ffprobe,
        resolution: &plan.resolution,
        argv_template: &plan.argv_template,
        created_at: &plan.created_at,
        expires_at: &plan.expires_at,
        verification_scope: &plan.verification_scope,
    }
}

fn sha256(value: &impl Serialize) -> Result<String> {
    let bytes = serde_json::to_vec(value).map_err(|_| invalid("Cannot encode legacy plan"))?;
    Ok(hex::encode(Sha256::digest(bytes)))
}

pub(super) fn digest(plan: &Plan) -> Result<String> {
    let mut canonical = plan.clone();
    canonical.hash.clear();
    let current = sha256(&canonical)?;
    let source = &plan.source;
    if current == plan.hash
        || plan.hash.len() != current.len()
        || source.source_object.is_some()
        || source.probe.container_duration.is_some()
        || !source.probe.stream_details.is_empty()
    {
        return Ok(current);
    }
    // Job state writes can add serde defaults. Only an exact historical digest
    // and equivalent empty defaults make either older layout admissible.
    let mut candidate = historical_candidate(plan);
    let with_display_name = sha256(&candidate)?;
    if with_display_name == plan.hash {
        return Ok(with_display_name);
    }
    if source.display_name.is_empty() {
        candidate.source.display_name = None;
        let original = sha256(&candidate)?;
        if original == plan.hash {
            return Ok(original);
        }
    }
    Ok(current)
}

pub(super) fn decode(value: Value) -> Result<Plan> {
    let plan =
        Plan::deserialize(&value).map_err(|_| invalid("Stored execution plan shape is invalid"))?;
    validate_shape(&value, &plan)?;
    if super::digest(&plan)? != plan.hash {
        return Err(invalid("Stored legacy plan hash does not match"));
    }
    Ok(plan)
}

fn validate_shape(raw: &Value, plan: &Plan) -> Result<()> {
    let mut typed = serde_json::to_value(plan).map_err(|_| invalid("Cannot encode legacy plan"))?;
    if raw.get("schema_version").and_then(Value::as_u64) == Some(1) {
        typed["schema_version"] = Value::from(1);
    }
    if represents_all_fields(raw, &typed) {
        Ok(())
    } else {
        Err(invalid(
            "Stored legacy plan fields cannot be represented without loss",
        ))
    }
}

fn represents_all_fields(raw: &Value, typed: &Value) -> bool {
    match (raw, typed) {
        (Value::Object(raw), Value::Object(typed)) => raw.iter().all(|(key, value)| {
            typed
                .get(key)
                .is_some_and(|typed| represents_all_fields(value, typed))
        }),
        (Value::Array(raw), Value::Array(typed)) => {
            raw.len() == typed.len()
                && raw
                    .iter()
                    .zip(typed)
                    .all(|(raw, typed)| represents_all_fields(raw, typed))
        }
        _ => raw == typed,
    }
}
