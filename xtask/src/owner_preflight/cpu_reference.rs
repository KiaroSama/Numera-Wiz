//! Verify a reviewed packaged CPU application observation on its own scope.

use super::required_rejection::ReviewedRefusal;
use super::{
    Origin, decimal, digest, env_hash, fields, one, policy, read_file, read_json, sha256, text,
};
use crate::owner_case_inputs::{CPU_CASE as CASE, CPU_TICKS, cpu_policy_identity, cpu_settings};
use anyhow::{Context, Result, ensure};
use nw_domain::{
    avc_export::H264Profile, commands::decode_json, media_execution::MAX_OUTPUT_BYTES,
};
use serde_json::{Value, json};
use std::{env, path::Path};
use uuid::Uuid;

pub(super) const REPORT: &str = "owner-application-cpu-reference-observation.json";
const FRAME_BYTES: u64 = (policy::WIDTH * policy::HEIGHT * 3 / 2) as u64;
const STANDALONE_RECORDING_WINDOW_SECONDS: u64 = 60;
const AUTHENTICATED_CPU_RECORDING_WINDOW_SECONDS: u64 = 12 * 60;

fn clock(value: &Value) -> Result<()> {
    ensure!(
        *value == json!({"time_base":"1/1000","presentation_ticks":CPU_TICKS}),
        "The CPU reference does not cover the exact six presentation ticks"
    );
    Ok(())
}

fn presentation_stream(value: &Value) -> Result<Value> {
    let mut projected = value.clone();
    let row = projected
        .as_object_mut()
        .context("Missing CPU reference video stream")?;
    ensure!(
        row.remove("time_base") == Some(json!("1/1000"))
            && row
                .remove("start_pts")
                .is_none_or(|value| value.is_null() || value == 0),
        "The CPU reference stream has a different start or time base"
    );
    Ok(projected)
}

pub(super) fn closure(value: &Value) -> Result<()> {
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

fn fidelity(value: &Value) -> Result<()> {
    fields(value, &["frames", "max_frame_mse", "max_sample_error"])?;
    let frames = value["frames"]
        .as_array()
        .context("Missing CPU fidelity frames")?;
    ensure!(
        value["max_frame_mse"] == policy::MAX_FRAME_MSE
            && value["max_sample_error"] == policy::MAX_SAMPLE_ERROR
            && frames.len() == policy::FRAMES,
        "The CPU reference pixel comparison differs from the fixed bounds"
    );
    for row in frames {
        fields(row, &["squared_error", "max_sample_error", "samples"])?;
        let max = row["max_sample_error"]
            .as_u64()
            .context("Missing maximum CPU sample error")?;
        let sum = row["squared_error"]
            .as_u64()
            .context("Missing squared CPU sample error")?;
        ensure!(
            row["samples"] == FRAME_BYTES
                && max <= u64::from(policy::MAX_SAMPLE_ERROR)
                && (max.pow(2)..=FRAME_BYTES * max.pow(2)).contains(&sum)
                && sum <= FRAME_BYTES * policy::MAX_FRAME_MSE,
            "CPU reference pixels exceed the admitted fidelity bounds"
        );
    }
    Ok(())
}

fn validate_pass(value: &Value, fixture: &Value, owner: &Value) -> Result<()> {
    ensure!(
        value["status"] == "supported_and_passed",
        "No passing packaged CPU reference was observed"
    );
    fields(
        value,
        &[
            "status",
            "canonical_route",
            "source",
            "settings",
            "settings_sha256",
            "reviewed_encoder",
            "observed_hardware_media_arguments",
            "ffmpeg_sha256",
            "ffprobe_sha256",
            "plan_sha256",
            "output",
            "independent_pixel_oracle",
            "owner_job_closure",
            "policy",
        ],
    )?;
    let settings = cpu_settings();
    ensure!(
        value["canonical_route"] == "media.encode"
            && value["reviewed_encoder"] == "libx264"
            && value["observed_hardware_media_arguments"] == false
            && value["settings"] == settings
            && digest(value, "settings_sha256")? == sha256(&serde_json::to_vec(&settings)?)
            && digest(value, "ffmpeg_sha256")? == digest(&owner["ffmpeg"], "sha256")?
            && digest(value, "ffprobe_sha256")? == digest(&owner["ffprobe"], "sha256")?
            && value["policy"] == cpu_policy_identity()?,
        "The packaged CPU route, component or fixed case policy differs"
    );
    digest(value, "plan_sha256")?;
    let source = &value["source"];
    let output = &value["output"];
    for media in [source, output] {
        fields(
            media,
            &["sha256", "bytes", "decoded_sha256", "stream", "clock"],
        )?;
        digest(media, "sha256")?;
        digest(media, "decoded_sha256")?;
        clock(&media["clock"])?;
    }
    let mut fixture_stream = fixture["stream"].clone();
    let authenticated_packet_count = fixture_stream
        .as_object_mut()
        .context("Missing authenticated fixture stream")?
        .remove("nb_read_packets");
    let mut source_stream = presentation_stream(&source["stream"])?;
    ensure!(
        source["sha256"] == fixture["encoded"]["sha256"]
            && source["bytes"] == fixture["encoded"]["bytes"]
            && source["decoded_sha256"] == fixture["cpu_reference_sha256"]
            && source_stream == fixture_stream
            && authenticated_packet_count == Some(json!(policy::FRAMES.to_string()))
            && output["bytes"]
                .as_u64()
                .is_some_and(|bytes| (1..=MAX_OUTPUT_BYTES).contains(&bytes)),
        "The CPU reference input differs from the protected fixture or output is absent"
    );
    let output_stream = presentation_stream(&output["stream"])?;
    source_stream["profile"] = output_stream["profile"].clone();
    ensure!(
        output_stream == source_stream
            && H264Profile::from_probe(&output_stream["profile"]) == Some(H264Profile::High),
        "The measured CPU output differs from the H.264 profile or source stream facts"
    );
    fidelity(&value["independent_pixel_oracle"])?;
    closure(&value["owner_job_closure"])
}

pub(super) fn reviewed_report(
    work: &Path,
    preflight: &Value,
    expected: &str,
    recording_window_seconds: u64,
) -> Result<Value> {
    let bytes = read_file(&work.join("receipt").join(REPORT), 16 * 1024)?;
    ensure!(
        sha256(&bytes) == expected,
        "The reviewed CPU reference SHA-256 differs"
    );
    let report = decode_json(&bytes).context("Invalid reviewed CPU reference JSON")?;
    validate_reviewed_report(&report, preflight, recording_window_seconds)?;
    Ok(report)
}

pub(super) fn validate_reviewed_report(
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

pub(super) fn validate_pass_in_family(
    work: &Path,
    preflight: &Value,
    measured: &Value,
) -> Result<()> {
    let (fixtures, _, fixtures_sha) = read_json(
        &work.join("bundle/fixtures/decode-fixtures.json"),
        128 * 1024,
    )?;
    let (owner, _, owner_sha) = read_json(&work.join("receipt/owner-preflight.json"), 256 * 1024)?;
    ensure!(
        fixtures_sha == digest(preflight, "decode_fixtures_sha256")?
            && owner_sha == digest(preflight, "owner_report_sha256")?,
        "Protected fixture corpus or owner report changed during CPU import"
    );
    let fixture = one(&fixtures["fixtures"], "id", "h264_8bit")?;
    validate_pass(measured, fixture, &owner)
}

pub(super) fn optional_import(
    work: &Path,
    origin: &Origin,
    preflight: &Value,
    invocation: Option<Uuid>,
    refusal: Option<&ReviewedRefusal>,
) -> Result<Option<Value>> {
    if env::var("OWNER_CPU_REFERENCE_SHA256")
        .unwrap_or_default()
        .is_empty()
    {
        return Ok(None);
    }
    let expected = env_hash("OWNER_CPU_REFERENCE_SHA256", 64)?;
    let bundle_job = decimal("PREFLIGHT_BUNDLE_JOB_ID")?;
    let report = reviewed_report(
        work,
        preflight,
        &expected,
        authenticated_recording_window(invocation, recording_window(refusal, &expected)),
    )?;
    let (candidate, _, candidate_sha) =
        read_json(&work.join("candidate/candidate-manifest.json"), super::MIB)?;
    ensure!(
        candidate_sha == digest(preflight, "candidate_sha256")?,
        "The protected candidate changed during CPU import"
    );
    let release = text(&candidate, "release_tag", 32)?
        .strip_prefix('v')
        .context("Invalid candidate tag")?;
    let archive_name = format!("numera-wiz-{release}-windows-x64.zip");
    let archive = one(&candidate["assets"], "name", &archive_name)?;
    let archive_bytes = archive["bytes"]
        .as_u64()
        .filter(|bytes| *bytes > 0)
        .context("Missing candidate Windows archive size")?;
    let archive_sha = digest(archive, "sha256")?;
    let measured = &report["observation"];
    validate_pass_in_family(work, preflight, measured)?;
    Ok(Some(json!({
        "schema_version":1, "scope":"verified_packaged_cpu_reference_observation", "case_id":CASE,
        "release_qualified":false, "source_sha":origin.source, "candidate_sha256":candidate_sha,
        "candidate_run_id":origin.candidate_run, "candidate_manifest_artifact_id":origin.candidate_artifact,
        "bundle_run_id":origin.bundle_run, "bundle_run_attempt":origin.bundle_attempt, "bundle_job_id":bundle_job,
        "bundle_artifact_id":origin.bundle_artifact, "bundle_archive_sha256":origin.bundle_archive_sha256,
        "bundle_manifest_sha256":preflight["bundle_manifest_sha256"], "application_sha256":preflight["application_sha256"],
        "windows_package":{"name":archive_name,"bytes":archive_bytes,"sha256":archive_sha},
        "profile_sha256":preflight["profile_sha256"], "harness_sha256":preflight["harness_sha256"],
        "owner_case_inputs_sha256":preflight["owner_case_inputs_sha256"], "case_input_sha256":report["case_input_sha256"],
        "decode_fixtures_sha256":preflight["decode_fixtures_sha256"], "recorded_epoch_seconds":report["recorded_epoch_seconds"],
        "device_sha256":preflight["device_sha256"], "device_policy_sha256":preflight["device_policy_sha256"],
        "receipt_commit":origin.receipt_commit, "owner_preflight_receipt_sha256":preflight["owner_receipt_sha256"],
        "owner_preflight_report_sha256":preflight["owner_report_sha256"], "cpu_reference_report_sha256":expected,
        "import_run_id":decimal("GITHUB_RUN_ID")?, "import_run_attempt":decimal("GITHUB_RUN_ATTEMPT")?,
        "observation":measured,
    })))
}

pub(super) fn recording_window(refusal: Option<&ReviewedRefusal>, expected: &str) -> u64 {
    refusal
        .and_then(|verified| verified.cpu_recording_window(expected))
        .unwrap_or(STANDALONE_RECORDING_WINDOW_SECONDS)
}

pub(super) fn authenticated_recording_window(invocation: Option<Uuid>, legacy: u64) -> u64 {
    invocation.map_or(legacy, |_| AUTHENTICATED_CPU_RECORDING_WINDOW_SECONDS)
}

pub(super) fn self_check() -> Result<()> {
    cpu_policy_identity()?;
    let mut observed_clock =
        json!({"time_base":"1/1000","presentation_ticks":[0,42,83,125,167,208]});
    clock(&observed_clock)?;
    observed_clock["presentation_ticks"][2] = json!(84);
    ensure!(
        clock(&observed_clock).is_err(),
        "The CPU reference accepted a shifted clock"
    );
    let mut observed_closure = json!({"session_id":1,"child_spawned":true,"child_reaped":true,
        "outputs_joined":true,"namespace_cleaned":true,"coordinator_joined":true});
    closure(&observed_closure)?;
    observed_closure["coordinator_joined"] = json!(false);
    ensure!(
        closure(&observed_closure).is_err(),
        "The CPU reference accepted an unsettled owner"
    );
    let frame = json!({"squared_error":1,"max_sample_error":1,"samples":FRAME_BYTES});
    let mut pixels = json!({"frames":vec![frame;policy::FRAMES],
        "max_frame_mse":policy::MAX_FRAME_MSE,"max_sample_error":policy::MAX_SAMPLE_ERROR});
    fidelity(&pixels)?;
    pixels["frames"][0]["max_sample_error"] = json!(u64::from(policy::MAX_SAMPLE_ERROR) + 1);
    ensure!(
        fidelity(&pixels).is_err(),
        "The CPU reference accepted an out-of-bound sample"
    );
    Ok(())
}
