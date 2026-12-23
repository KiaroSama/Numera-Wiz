//! Measure the protected hosted candidate's packaged CPU-only reference.

use crate::{
    case_inputs::{self, PreparedBundle},
    compute,
    owner_case_inputs::CPU_CASE,
    proof_files::write_report,
    windows::{PROBE, admitted_components, digest_arg, path_arg, run_app},
};
use anyhow::{Context, Result, ensure};
use nw_domain::capabilities::{CapabilityReport, Observation};
use serde_json::{Value, json};
use std::{env, ffi::OsString, fs, time::Instant};

const WORKFLOW_JOB: &str = "owner-preflight-bundle";
const REPORT: &str = "hosted-cpu-reference-observation.json";

fn hosted_origin(bundle: &Value) -> Result<(String, u64)> {
    let run_id = env::var("GITHUB_RUN_ID").context("Missing hosted run identity")?;
    let attempt = env::var("GITHUB_RUN_ATTEMPT")
        .context("Missing hosted run attempt")?
        .parse::<u64>()
        .context("Invalid hosted run attempt")?;
    let source = env::var("GITHUB_SHA").context("Missing hosted source identity")?;
    ensure!(
        !run_id.is_empty()
            && run_id.bytes().all(|byte| byte.is_ascii_digit())
            && attempt > 0
            && bundle["bundle_run_id"] == run_id
            && bundle["bundle_run_attempt"] == attempt
            && bundle["source_sha"] == source,
        "The hosted candidate bundle does not identify this run"
    );
    Ok((run_id, attempt))
}

pub(super) async fn run(mut args: impl Iterator<Item = OsString>) -> Result<()> {
    ensure!(
        env::var("GITHUB_ACTIONS").as_deref() == Ok("true")
            && env::var("GITHUB_REPOSITORY").as_deref() == Ok("KiaroSama/Numera-Wiz")
            && env::var("GITHUB_REF").as_deref() == Ok("refs/heads/main")
            && env::var("GITHUB_JOB").as_deref() == Ok(WORKFLOW_JOB),
        "The hosted CPU reference requires the protected main candidate job"
    );
    let manifest = path_arg(&mut args, "owner bundle manifest")?;
    let bundle_digest = digest_arg(&mut args)?;
    let application = path_arg(&mut args, "extracted Windows package")?;
    let output = path_arg(&mut args, "new hosted CPU observation directory")?;
    ensure!(
        args.next().is_none(),
        "Unexpected hosted CPU reference argument"
    );
    let PreparedBundle {
        bundle,
        candidate,
        fixtures_root,
        fixtures,
        device_policy_sha256,
        inputs,
    } = case_inputs::open(&manifest, &bundle_digest, &application)?;
    let (run_id, attempt) = hosted_origin(&bundle)?;
    ensure!(
        !output.try_exists()?,
        "The hosted CPU observation directory already exists"
    );
    let output = nw_platform::security::private_directory(&output)?.canonicalize()?;
    let probe_state = output.join("probe-state");
    let capabilities: CapabilityReport = serde_json::from_value(
        compute::with_owner(
            &candidate.executable,
            candidate.executable_sha256,
            &probe_state,
            run_app(&candidate.executable, &probe_state, &PROBE[..4]),
        )
        .await?,
    )?;
    ensure!(
        capabilities.cpu_round_trip == Observation::Exercised
            && capabilities.hardware == Observation::Unknown
            && capabilities.nvenc.is_none(),
        "The packaged hosted CPU-only capability control did not pass"
    );
    let bin = admitted_components(&candidate, &probe_state, &capabilities)?;
    let fixture = decode_fixture(&fixtures)?;
    let clock = Instant::now();
    let observed = compute::exercise_reference(
        &candidate.executable,
        candidate.executable_sha256,
        &crate::decode::h264_fixture(&fixtures_root),
        &output,
        &bin,
        &capabilities,
        fixture,
    )
    .await?;
    let elapsed_ms = clock.elapsed().as_millis();
    let unsupported_gpu_profile = compute::exercise_profile_refusal(
        &candidate.executable,
        candidate.executable_sha256,
        &fixtures_root,
        &fixtures,
        &output,
    )
    .await?;
    fs::remove_dir_all(probe_state)?;
    fs::remove_dir_all(output.join("cpu-only-reference"))?;
    let report = case_inputs::bind(
        json!({
            "schema_version":1, "scope":"hosted_windows_x64_packaged_cpu_reference_observation",
            "case_id":CPU_CASE, "qualifies_release":false,
            "recorded_epoch_seconds":nw_platform::epoch_seconds(), "elapsed_ms":elapsed_ms,
            "source_sha":bundle["source_sha"], "candidate_sha256":bundle["candidate_sha256"],
            "candidate_run_id":bundle["candidate_run_id"],
            "candidate_manifest_artifact_id":bundle["candidate_manifest_artifact_id"],
            "workflow_run_id":run_id, "workflow_run_attempt":attempt, "workflow_job":WORKFLOW_JOB,
            "bundle_manifest_sha256":bundle_digest,
            "application_sha256":candidate.manifest["owner_target"]["application_sha256"],
            "profile_sha256":candidate.manifest["owner_target"]["profile_sha256"],
            "harness_sha256":bundle["harness_sha256"], "decode_fixtures_sha256":bundle["decode_fixtures_sha256"],
            "device_policy_sha256":device_policy_sha256, "observation":observed,
            "unsupported_gpu_profile":unsupported_gpu_profile.into_wire(),
        }),
        &bundle,
        &inputs,
        "cpu_reference",
    );
    ensure!(
        serde_json::to_vec_pretty(&report)?.len() < 16 * 1024,
        "Hosted CPU observation exceeds its byte limit"
    );
    write_report(&output.join(REPORT), &report)
}

fn decode_fixture(fixtures: &[Value]) -> Result<&Value> {
    fixtures
        .first()
        .filter(|fixture| fixture["id"] == "h264_8bit")
        .context("Missing verified H.264 CPU reference fixture")
}
