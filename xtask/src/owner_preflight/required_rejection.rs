//! Verify the reviewed refusal of one absent device by the packaged application.

use super::{Origin, cpu_reference, decimal, digest, fields, is_hex, read_file, sha256};
use crate::owner_case_inputs::{self, GPU_REJECTION_CASE, GPU_REJECTION_INPUT};
use anyhow::{Context, Result, bail, ensure};
use nw_domain::commands::decode_json;
use serde_json::{Value, json};
use std::{env, path::Path};

mod fixtures;

const REPORT: &str = "owner-application-gpu-required-rejection-observation.json";
const MAX_REPORT_BYTES: u64 = 16 * 1024;
const RECORDING_WINDOW_SECONDS: u64 = 720;
const FAILURE: &str =
    "The strict GPU refusal, accepted jobs, source or owner closure could not be verified";
const SKIPPED: &str = "The independent packaged CPU-only reference did not pass";
const CPU_FAILURE: &str = "CPU-only reference or native owner closure failed";

pub(super) struct ReviewedRefusal(Value);

impl ReviewedRefusal {
    pub(super) fn cpu_recording_window(&self, expected: &str) -> Option<u64> {
        (self.0["reviewed_cpu_reference"]["sha256"].as_str() == Some(expected))
            .then_some(RECORDING_WINDOW_SECONDS)
    }

    pub(super) fn receipt(&self) -> &Value {
        &self.0
    }
}

fn selection(value: &str) -> Result<(&str, &str)> {
    let (refusal, cpu) = value
        .split_once(':')
        .context("Select both reviewed refusal and CPU reference SHA-256 digests")?;
    ensure!(
        is_hex(refusal, 64) && is_hex(cpu, 64),
        "Invalid reviewed GPU refusal or CPU reference SHA-256"
    );
    Ok((refusal, cpu))
}

fn decode_report(bytes: &[u8], expected: &str) -> Result<Value> {
    ensure!(
        !bytes.is_empty() && bytes.len() as u64 <= MAX_REPORT_BYTES && sha256(bytes) == expected,
        "The reviewed strict GPU refusal bytes differ from the selected report"
    );
    decode_json(bytes).context("Invalid reviewed strict GPU refusal JSON")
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
    cpu_reference::closure(&observed["owner_job_closure"])
}

fn validate_report(report: &Value, preflight: &Value, planned: &Value, cpu: &Value) -> Result<()> {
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

pub(super) fn optional_import(
    work: &Path,
    origin: &Origin,
    preflight: &Value,
) -> Result<Option<ReviewedRefusal>> {
    let requested = env::var("OWNER_GPU_REQUIRED_REJECTION").unwrap_or_default();
    if requested.is_empty() {
        return Ok(None);
    }
    let (refusal_sha, cpu_sha) = selection(&requested)?;
    let standalone = env::var("OWNER_CPU_REFERENCE_SHA256").unwrap_or_default();
    ensure!(
        standalone.is_empty() || standalone == cpu_sha,
        "The paired and standalone CPU reference selections differ"
    );

    let plan_bytes = read_file(
        &work.join("bundle").join(owner_case_inputs::FILE),
        16 * 1024,
    )?;
    ensure!(
        sha256(&plan_bytes) == digest(preflight, "owner_case_inputs_sha256")?,
        "The authenticated owner case inputs changed during import"
    );
    let plan = decode_json(&plan_bytes).context("Invalid authenticated owner case inputs")?;
    let planned = plan
        .get(GPU_REJECTION_INPUT)
        .context("The selected protected bundle did not prepare a strict GPU refusal")?;
    let bytes = read_file(&work.join("receipt").join(REPORT), MAX_REPORT_BYTES)?;
    let report = decode_report(&bytes, refusal_sha)?;
    let cpu = cpu_reference::reviewed_report(work, preflight, cpu_sha, RECORDING_WINDOW_SECONDS)?;
    validate_report(&report, preflight, planned, &cpu)?;
    if cpu["observation"]["status"] == "supported_and_passed" {
        cpu_reference::validate_pass_in_family(work, preflight, &cpu["observation"])?;
    }

    Ok(Some(ReviewedRefusal(json!({
        "schema_version":1,"scope":"verified_packaged_gpu_required_rejection_observation",
        "case_id":GPU_REJECTION_CASE,"release_qualified":false,"resource_usage":"not_measured",
        "source_sha":origin.source,"candidate_sha256":preflight["candidate_sha256"],
        "candidate_run_id":origin.candidate_run,"candidate_manifest_artifact_id":origin.candidate_artifact,
        "bundle_run_id":origin.bundle_run,"bundle_run_attempt":origin.bundle_attempt,
        "bundle_artifact_id":origin.bundle_artifact,"bundle_job_id":decimal("PREFLIGHT_BUNDLE_JOB_ID")?,
        "bundle_archive_sha256":origin.bundle_archive_sha256,"bundle_manifest_sha256":preflight["bundle_manifest_sha256"],
        "application_sha256":preflight["application_sha256"],"profile_sha256":preflight["profile_sha256"],
        "harness_sha256":preflight["harness_sha256"],"device_sha256":preflight["device_sha256"],
        "device_policy_sha256":preflight["device_policy_sha256"],"decode_fixtures_sha256":preflight["decode_fixtures_sha256"],
        "owner_case_inputs_sha256":preflight["owner_case_inputs_sha256"],"case_input_sha256":report["case_input_sha256"],
        "owner_preflight_receipt_sha256":preflight["owner_receipt_sha256"],"owner_preflight_report_sha256":preflight["owner_report_sha256"],
        "recorded_epoch_seconds":report["recorded_epoch_seconds"],"receipt_commit":origin.receipt_commit,
        "reviewed_rejection":{"name":REPORT,"bytes":bytes.len(),"sha256":refusal_sha},
        "reviewed_cpu_reference":{"name":cpu_reference::REPORT,"sha256":cpu_sha,"status":cpu["observation"]["status"]},
        "import_run_id":decimal("GITHUB_RUN_ID")?,"import_run_attempt":decimal("GITHUB_RUN_ATTEMPT")?,
        "observation":report["observation"],
    }))))
}

pub(super) fn self_check() -> Result<()> {
    fixtures::self_check()
}
