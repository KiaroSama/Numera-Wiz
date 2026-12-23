//! Shared validation for original CPU and required-device refusal observations.

use crate::owner_case_inputs::{CPU_CASE as CASE, GPU_REJECTION_CASE, sha256};
use anyhow::{Context, Result, bail, ensure};
use serde_json::{Value, json};

pub(crate) const REFUSAL_REPORT: &str = "owner-application-gpu-required-rejection-observation.json";
pub(crate) const MAX_REPORT_BYTES: u64 = 16 * 1024;
pub(crate) const RECORDING_WINDOW_SECONDS: u64 = 720;
pub(crate) const FAILURE: &str =
    "The strict GPU refusal, accepted jobs, source or owner closure could not be verified";
pub(crate) const SKIPPED: &str = "The independent packaged CPU-only reference did not pass";
pub(crate) const CPU_FAILURE: &str = "CPU-only reference or native owner closure failed";

pub(crate) fn fields(object: &Value, expected: &[&str]) -> Result<()> {
    ensure!(
        object.as_object().is_some_and(|object| {
            object.len() == expected.len()
                && expected.iter().all(|field| object.contains_key(*field))
        }),
        "Unexpected object fields in the fixed preflight contract"
    );
    Ok(())
}

pub(crate) fn text<'a>(object: &'a Value, field: &str, limit: usize) -> Result<&'a str> {
    object[field]
        .as_str()
        .filter(|text| !text.is_empty() && text.len() <= limit && text.trim() == *text)
        .filter(|text| !text.chars().any(char::is_control))
        .with_context(|| format!("Invalid preflight field {field}"))
}

pub(crate) fn is_hex(value: &str, len: usize) -> bool {
    value.len() == len
        && value
            .bytes()
            .all(|byte| matches!(byte, b'0'..=b'9' | b'a'..=b'f'))
        && value.bytes().any(|byte| byte != b'0')
}

pub(crate) fn digest<'a>(object: &'a Value, field: &str) -> Result<&'a str> {
    let value = text(object, field, 64)?;
    ensure!(is_hex(value, 64), "Invalid preflight SHA-256 in {field}");
    Ok(value)
}

pub(crate) fn closure(value: &Value) -> Result<()> {
    const SETTLED: &[&str] = &[
        "child_spawned",
        "child_reaped",
        "outputs_joined",
        "namespace_cleaned",
        "coordinator_joined",
    ];
    fields(
        value,
        &[
            "session_id",
            "child_spawned",
            "child_reaped",
            "outputs_joined",
            "namespace_cleaned",
            "coordinator_joined",
        ],
    )?;
    ensure!(
        value["session_id"].as_u64().is_some_and(|id| id > 0)
            && SETTLED.iter().all(|field| value[*field] == true),
        "The isolated CPU owner Job did not prove full closure"
    );
    Ok(())
}

pub(crate) fn validate_cpu_report(
    report: &Value,
    preflight: &Value,
    recording_window_seconds: u64,
) -> Result<()> {
    fields(
        report,
        &[
            "schema_version",
            "scope",
            "case_id",
            "source_sha",
            "candidate_sha256",
            "bundle_manifest_sha256",
            "owner_preflight_receipt_sha256",
            "owner_preflight_report_sha256",
            "application_sha256",
            "profile_sha256",
            "harness_sha256",
            "owner_case_inputs_sha256",
            "case_input_sha256",
            "recorded_epoch_seconds",
            "qualifies_release",
            "observation",
        ],
    )?;
    const FAMILY: &[&str] = &[
        "source_sha",
        "candidate_sha256",
        "bundle_manifest_sha256",
        "application_sha256",
        "profile_sha256",
        "harness_sha256",
        "owner_case_inputs_sha256",
    ];
    let preflight_epoch = preflight["recorded_epoch_seconds"]
        .as_u64()
        .context("Missing preflight recording time")?;
    ensure!(
        report["schema_version"] == 1
            && report["scope"] == "packaged_windows_x64_cpu_reference_observation"
            && report["case_id"] == CASE
            && report["qualifies_release"] == false
            && FAMILY.iter().all(|key| report[*key] == preflight[*key])
            && digest(report, "case_input_sha256")?
                == digest(preflight, "cpu_reference_input_sha256")?
            && report["owner_preflight_receipt_sha256"] == preflight["owner_receipt_sha256"]
            && report["owner_preflight_report_sha256"] == preflight["owner_report_sha256"]
            && report["recorded_epoch_seconds"]
                .as_u64()
                .is_some_and(|epoch| {
                    (preflight_epoch..=preflight_epoch.saturating_add(recording_window_seconds))
                        .contains(&epoch)
                }),
        "The CPU reference did not come from the exact reviewed preflight family"
    );
    Ok(())
}

fn inspect_pass(observed: &Value, planned: &Value, cpu: &Value) -> Result<()> {
    fields(
        observed,
        &[
            "status",
            "elapsed_ms",
            "request_id",
            "request_sha256",
            "response_sha256",
            "selected_device_review_sha256",
            "refusal",
            "jobs_before",
            "jobs_after",
            "output_published",
            "owner_job_closure",
            "cpu_reference_observation_sha256",
            "unchanged_source",
        ],
    )?;
    let input = &planned["input"];
    let recipe = &input["recipe"];
    ensure!(
        observed["elapsed_ms"].as_u64().is_some()
            && observed["request_id"] == recipe["request_id"]
            && observed["refusal"] == recipe["expected_refusal"]
            && observed["jobs_before"] == 0
            && observed["jobs_after"] == 0
            && observed["output_published"] == false
            && observed["unchanged_source"] == input["fixture"]["encoded"]
            && digest(observed, "cpu_reference_observation_sha256")?
                == sha256(&serde_json::to_vec(cpu)?),
        "The strict refusal, original source, job and output checks or paired CPU observation differ"
    );
    for key in [
        "request_sha256",
        "response_sha256",
        "selected_device_review_sha256",
    ] {
        digest(observed, key)?;
    }
    closure(&observed["owner_job_closure"])
}

pub(crate) fn validate_refusal_report(
    report: &Value,
    preflight: &Value,
    planned: &Value,
    cpu: &Value,
) -> Result<()> {
    const FAMILY: &[&str] = &[
        "source_sha",
        "candidate_sha256",
        "bundle_manifest_sha256",
        "application_sha256",
        "profile_sha256",
        "harness_sha256",
        "device_sha256",
        "device_policy_sha256",
        "decode_fixtures_sha256",
        "owner_case_inputs_sha256",
    ];
    fields(
        report,
        &[
            "schema_version",
            "scope",
            "case_id",
            "source_sha",
            "candidate_sha256",
            "bundle_manifest_sha256",
            "application_sha256",
            "profile_sha256",
            "harness_sha256",
            "device_sha256",
            "device_policy_sha256",
            "decode_fixtures_sha256",
            "owner_case_inputs_sha256",
            "case_input_sha256",
            "owner_preflight_receipt_sha256",
            "owner_preflight_report_sha256",
            "recorded_epoch_seconds",
            "release_qualified",
            "observation",
        ],
    )?;
    let start = preflight["recorded_epoch_seconds"]
        .as_u64()
        .context("Missing preflight recording time")?;
    let refusal_epoch = report["recorded_epoch_seconds"]
        .as_u64()
        .context("Missing GPU refusal recording time")?;
    let cpu_epoch = cpu["recorded_epoch_seconds"]
        .as_u64()
        .context("Missing paired CPU recording time")?;
    ensure!(
        report["schema_version"] == 1
            && report["scope"] == "packaged_application_required_gpu_rejection"
            && report["case_id"] == GPU_REJECTION_CASE
            && report["release_qualified"] == false
            && FAMILY.iter().all(|key| report[*key] == preflight[*key])
            && report["owner_preflight_receipt_sha256"] == preflight["owner_receipt_sha256"]
            && report["owner_preflight_report_sha256"] == preflight["owner_report_sha256"]
            && planned["status"] == "owner_run_pending"
            && planned["input"]["policy"]["id"] == GPU_REJECTION_CASE
            && planned["input"]["fixture"]["id"] == "h264_8bit"
            && digest(report, "case_input_sha256")? == digest(planned, "input_sha256")?
            && (start..=start.saturating_add(RECORDING_WINDOW_SECONDS)).contains(&refusal_epoch)
            && (refusal_epoch..=start.saturating_add(RECORDING_WINDOW_SECONDS))
                .contains(&cpu_epoch),
        "The strict GPU refusal differs from the reviewed preflight family or exact prepared input"
    );
    let observed = &report["observation"];
    let cpu = &cpu["observation"];
    match observed["status"].as_str() {
        Some("supported_and_passed") => {
            ensure!(
                cpu["status"] == "supported_and_passed",
                "Missing passing paired CPU reference"
            );
            inspect_pass(observed, planned, cpu)?;
        }
        Some("supported_but_failed") => ensure!(
            *observed == json!({"status":"supported_but_failed","reason":FAILURE})
                && cpu["status"] == "supported_and_passed",
            "The failed strict GPU refusal differs from the producer disposition or paired CPU reference"
        ),
        Some("not_run") => ensure!(
            *observed == json!({"status":"not_run","reason":SKIPPED})
                && *cpu == json!({"status":"supported_but_failed","reason":CPU_FAILURE}),
            "The unrun GPU refusal requires the paired CPU reference failure"
        ),
        _ => bail!("Unknown packaged strict GPU refusal status"),
    }
    Ok(())
}

/// Candidate-input evidence awaiting the full reviewed hardware qualification.
pub(crate) fn refusal_readiness(
    report: &Value,
    cpu: &Value,
    preflight: &Value,
    planned: &Value,
) -> Result<Value> {
    validate_cpu_report(cpu, preflight, RECORDING_WINDOW_SECONDS)?;
    validate_refusal_report(report, preflight, planned, cpu)?;
    let evidence = &report["observation"];
    let (outcome, observed) = match evidence["status"].as_str() {
        Some("supported_and_passed") => (
            "observed_required_device_refusal",
            json!({
                "request_sha256": evidence["request_sha256"],
                "response_sha256": evidence["response_sha256"],
                "selected_device_review_sha256": evidence["selected_device_review_sha256"],
                "refusal": evidence["refusal"],
            }),
        ),
        Some("supported_but_failed") => ("observer_failed", Value::Null),
        _ => ("not_run", Value::Null),
    };
    Ok(json!({
        "id": GPU_REJECTION_CASE,
        "input_sha256": report["case_input_sha256"],
        "observed_outcome": outcome,
        "observed": observed,
        "samples": {
            "elapsed_ms": evidence["elapsed_ms"],
            "peak_rss_bytes": null,
            "peak_vram_bytes": null,
        },
        "resource_usage": "not_measured",
        "qualification_case_complete": false,
    }))
}
