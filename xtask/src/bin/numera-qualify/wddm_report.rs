//! Candidate-bound, completion-neutral Windows process-local memory evidence.
use crate::windows::write_report;
use anyhow::Result;
use nw_platform::process::wddm_probe::{ProbeObservation, WddmCapture};
use serde_json::{Value, json};
use std::path::Path;

pub(super) fn record(
    output: &Path,
    mut family: Value,
    fixture_sha256: &str,
    component_sha256: &str,
    device_sha256: &str,
    device_policy_sha256: &str,
    observation: Option<WddmCapture>,
) -> Result<()> {
    let observation = match observation {
        Some(WddmCapture::Observed(ProbeObservation::Measured {
            current_usage_bytes,
            ..
        })) => json!({"status":"observed","current_usage_bytes":current_usage_bytes}),
        Some(WddmCapture::Observed(ProbeObservation::Failed {
            stage,
            native_status,
        })) => json!({"status":"unavailable","stage":stage,"native_status":native_status}),
        Some(WddmCapture::Unavailable(reason)) => {
            json!({"status":"unavailable","reason":reason})
        }
        None => json!({"status":"not_run","reason":"verified_overlap_unavailable"}),
    };
    family["schema_version"] = json!(1);
    family["scope"] = json!("owner_preflight_component_process_local_wddm");
    family["qualifies_release"] = json!(false);
    family["measurement"] = json!("wddm_local_segment_current_usage");
    family["fixture_sha256"] = json!(fixture_sha256);
    family["ffmpeg_sha256"] = json!(component_sha256);
    family["device_sha256"] = json!(device_sha256);
    family["device_policy_sha256"] = json!(device_policy_sha256);
    family["observation"] = observation;
    write_report(
        &output.join("owner-wddm-local-memory-observation.json"),
        &family,
    )
}
