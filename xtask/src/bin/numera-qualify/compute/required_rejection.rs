//! Verify that a required encode refuses a device absent from the owner machine.
use super::{string, text, with_owner_closed};
use crate::{
    application_lifecycle::owner::Owner,
    application_nvenc::Route,
    case_inputs,
    overlap::closure_receipt,
    owner_case_inputs::{
        GPU_REJECTION_CASE, GPU_REJECTION_DEVICE, GPU_REJECTION_INPUT, cpu_settings,
        validate_gpu_rejection,
    },
    preflight_contract::owner_observation::{MAX_REPORT_BYTES, REFUSAL_REPORT},
    windows::{hash_bytes, hash_file, write_report},
};
use anyhow::{Context, Result, ensure};
use nw_domain::views::{JobSummary, SnapshotPage};
use nw_platform::security::{private_directory, write_private};
use serde_json::{Value, json};
use std::{fs, path::Path, time::Instant};

async fn empty_jobs(owner: &Owner<'_>) -> Result<usize> {
    let observed: SnapshotPage<JobSummary> =
        serde_json::from_value(owner.required(&["jobs", "list", "--limit", "1"]).await?)?;
    ensure!(
        observed.schema_version == 1
            && observed.projection == "jobs.summary.v1"
            && observed.count_accuracy == "exact"
            && observed.items.is_empty()
            && observed.next_cursor.is_none()
            && observed.total_count == 0,
        "The private strict rejection session has an unexpected accepted job"
    );
    Ok(observed.total_count)
}

async fn observe(
    route: &Route<'_>,
    recipe: &Value,
    directory: &Path,
    state: &Path,
) -> Result<Value> {
    let started = Instant::now();
    let executable_digest = hex::encode(route.application_sha256);
    let owner = Owner::open(route.app, &executable_digest, state)?;
    let reviewed = route
        .review(state, directory, route.fixture, route.fixture_sha256)
        .await?;
    let mut selected_settings = recipe["settings"].clone();
    selected_settings["compute"]["device"] = json!(route.device.device.as_str());
    ensure!(
        reviewed.request["settings"] == selected_settings && !reviewed.output.try_exists()?,
        "The live device review did not match the protected strict settings"
    );
    let jobs_before = empty_jobs(&owner).await?;
    let output = directory.join("required-device-refusal.mkv");
    let request = directory.join("required-device-request.json");
    let bytes = serde_json::to_vec(&json!({
        "api_version":1, "request_id":recipe["request_id"], "command":recipe["command"],
        "params":{"asset_id":string(&reviewed.request, "asset_id")?,
            "output":text(&output)?, "settings":recipe["settings"]},
    }))?;
    write_private(&request, &bytes, false)?;
    let (response, response_digest) = owner
        .call_query(&["request", "--file", text(&request)?], 30)
        .await?;
    validate_gpu_rejection(&response)?;
    let error = response.error.context("Missing strict GPU refusal")?;
    let jobs_after = empty_jobs(&owner).await?;
    ensure!(
        !output.try_exists()? && !reviewed.output.try_exists()?,
        "The strict GPU request produced output despite the refusal"
    );
    Ok(json!({
        "status":"supported_and_passed", "elapsed_ms":started.elapsed().as_millis(),
        "request_id":response.request_id, "request_sha256":hash_bytes(&bytes),
        "response_sha256":response_digest,
        "selected_device_review_sha256":reviewed.plan.hash,
        "refusal":{"code":error.code,"field":error.field,"retryable":error.retryable},
        "jobs_before":jobs_before, "jobs_after":jobs_after, "output_published":false,
    }))
}

async fn exercise(route: &Route<'_>, case: &Value, cpu: &Value) -> Result<Value> {
    let fixture = &case["input"]["fixture"];
    let expected = &fixture["encoded"];
    let original = hash_file(route.fixture)?;
    ensure!(
        route.device.device.as_str() != GPU_REJECTION_DEVICE
            && case["input"]["recipe"]["settings"]["compute"]["device"] == GPU_REJECTION_DEVICE
            && case["input"]["policy"]["id"] == GPU_REJECTION_CASE
            && fixture["id"] == "h264_8bit"
            && expected["bytes"] == original.0
            && expected["sha256"] == original.1
            && original.1 == route.fixture_sha256,
        "The strict GPU rejection does not match the protected device control and fixture"
    );
    ensure!(
        cpu["source"]["sha256"] == expected["sha256"]
            && cpu["source"]["bytes"] == expected["bytes"]
            && cpu["source"]["decoded_sha256"] == fixture["cpu_reference_sha256"]
            && cpu["settings"] == cpu_settings()
            && cpu["reviewed_encoder"] == "libx264"
            && cpu["observed_hardware_media_arguments"] == false
            && cpu["ffmpeg_sha256"] == route.ffmpeg_sha256
            && cpu["ffprobe_sha256"] == route.ffprobe_sha256
            && cpu["owner_job_closure"]["child_reaped"] == true
            && cpu["owner_job_closure"]["coordinator_joined"] == true,
        "The independent CPU-only reference does not verify the same source and components"
    );
    let directory = route.output.join("gpu-required-rejection");
    ensure!(
        !directory.try_exists()?,
        "Strict GPU rejection needs a new private owner directory"
    );
    let directory = private_directory(&directory)?;
    let state = directory.join("state");
    let (mut observed, closed) = with_owner_closed(
        route.app,
        route.application_sha256,
        &state,
        observe(route, &case["input"]["recipe"], &directory, &state),
    )
    .await?;
    ensure!(
        hash_file(route.fixture)? == original,
        "The strict GPU refusal changed the protected source"
    );
    observed["owner_job_closure"] = closure_receipt(&closed);
    observed["cpu_reference_observation_sha256"] = json!(hash_bytes(&serde_json::to_vec(cpu)?));
    observed["unchanged_source"] = expected.clone();
    fs::remove_dir_all(directory)?;
    Ok(observed)
}

pub(crate) async fn record(
    route: &Route<'_>,
    bundle: &Value,
    inputs: &Value,
    cpu: &Value,
    device_sha256: &str,
    mut receipt: Value,
) -> Result<Option<Value>> {
    let Some(case) = inputs.get(GPU_REJECTION_INPUT) else {
        return Ok(None);
    };
    let observation = if cpu["status"] == "supported_and_passed" {
        exercise(route, case, cpu).await.unwrap_or_else(|error| {
            eprintln!("Required GPU refusal verification: {error:#}");
            json!({
                "status":"supported_but_failed",
                "reason":"The strict GPU refusal, accepted jobs, source or owner closure could not be verified"
            })
        })
    } else {
        json!({"status":"not_run","reason":"The independent packaged CPU-only reference did not pass"})
    };
    receipt["schema_version"] = json!(1);
    receipt["scope"] = json!("packaged_application_required_gpu_rejection");
    receipt["case_id"] = json!(GPU_REJECTION_CASE);
    receipt["release_qualified"] = json!(false);
    receipt["device_sha256"] = json!(device_sha256);
    receipt["device_policy_sha256"] = bundle["device_policy_sha256"].clone();
    receipt["decode_fixtures_sha256"] = bundle["decode_fixtures_sha256"].clone();
    receipt["recorded_epoch_seconds"] = json!(nw_platform::epoch_seconds());
    receipt["observation"] = observation;
    let receipt = case_inputs::bind(receipt, bundle, inputs, GPU_REJECTION_INPUT);
    ensure!(
        serde_json::to_vec_pretty(&receipt)?.len() < MAX_REPORT_BYTES as usize,
        "The strict GPU rejection receipt exceeds its byte limit"
    );
    write_report(&route.output.join(REFUSAL_REPORT), &receipt)?;
    Ok(Some(receipt))
}
