//! Verify the reviewed refusal of one absent device by the packaged application.

use super::{Origin, cpu_reference, decimal, digest, is_hex, read_file, sha256};
use crate::preflight_contract::owner_observation::{CPU_FAILURE, FAILURE, SKIPPED};
use crate::{
    owner_case_inputs::{self, GPU_REJECTION_CASE, GPU_REJECTION_INPUT},
    preflight_contract::owner_observation::{
        MAX_REPORT_BYTES, RECORDING_WINDOW_SECONDS, REFUSAL_REPORT as REPORT,
        validate_refusal_report as validate_report,
    },
};
use anyhow::{Context, Result, ensure};
use nw_domain::commands::decode_json;
use serde_json::{Value, json};
use std::{env, path::Path};

mod fixtures;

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
