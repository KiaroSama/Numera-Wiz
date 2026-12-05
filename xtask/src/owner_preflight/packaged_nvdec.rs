//! Import one reviewed packaged first-frame decode observation on supplemental scope.

use super::{MIB, Origin, decimal, digest, fields, is_hex, one, read_file, sha256, text};
use crate::{
    owner_case_inputs::packaged_nvdec_binding,
    preflight_contract::{
        PACKAGED_NVDEC_CASES, PACKAGED_NVDEC_CLOCK, PACKAGED_NVDEC_SCOPE, PackagedNvdecCase,
    },
};
use anyhow::{Context, Result, bail, ensure};
use nw_domain::{
    commands::decode_json,
    preview::{RGBA_BYTES, nvdec},
};
use serde_json::{Value, json};
use std::{env, path::Path};

mod fixtures;

pub(super) fn self_check() -> Result<()> {
    fixtures::self_check()
}

const MAX_REPORT_BYTES: u64 = 16 * 1024;
const RECORD_LIMIT_SECONDS: u64 = 12 * 60;
const PASS: &str = "supported_and_passed";
const FAIL: &str = "supported_but_failed";
const NOT_RUN: &str = "not_run";
const GENERIC_FAILURE: &str =
    "Packaged preview, refusal, clock or native owner settlement did not match";
const ROUTE_FAILURE: &str = "The packaged owner could not admit the selected NVIDIA decode route";
const COMPONENT_NOT_PASSED: &str = "Independent component decode did not pass";

fn selection(input: &str) -> Result<(&'static PackagedNvdecCase, &str)> {
    let (fixture, expected) = input
        .split_once(':')
        .context("Expected a packaged NVDEC fixture and reviewed SHA-256")?;
    let case = PACKAGED_NVDEC_CASES
        .iter()
        .find(|case| case.fixture_id == fixture)
        .context("Unknown packaged NVDEC fixture")?;
    ensure!(
        is_hex(expected, 64),
        "Invalid reviewed NVDEC report SHA-256"
    );
    Ok((case, expected))
}

fn decode_report(bytes: &[u8], expected: &str) -> Result<Value> {
    ensure!(
        !bytes.is_empty() && bytes.len() as u64 <= MAX_REPORT_BYTES && sha256(bytes) == expected,
        "The packaged NVDEC report does not match its bounded reviewed bytes"
    );
    decode_json(bytes).context("Invalid packaged NVDEC observation JSON")
}

fn validate_observation(
    case: &PackagedNvdecCase,
    observation: &Value,
    component: &Value,
) -> Result<()> {
    let status = text(observation, "status", 64)?;
    let component_passed = match text(component, "status", 64)? {
        PASS => true,
        FAIL | NOT_RUN => false,
        _ => bail!("Unexpected preflight component decode status"),
    };
    if status == FAIL && observation["reason"] == GENERIC_FAILURE {
        return fields(observation, &["status", "reason"]);
    }

    let extra: &[&str] = match status {
        PASS => &["gpu"],
        FAIL => &["reason", "owner_required_error_code"],
        NOT_RUN => &["reason"],
        _ => bail!("Unexpected packaged NVDEC observation status"),
    };
    let mut expected = vec![
        "status",
        "cpu",
        "source_clock",
        "same_packaged_owner_session",
        "component_decode_passed",
        "scoped_required_error_code",
        "nonfirst_required_error_code",
    ];
    expected.extend_from_slice(extra);
    fields(observation, &expected)?;

    let cpu = &observation["cpu"];
    fields(cpu, &["bytes", "rgba_sha256", "legacy_wire"])?;
    let rgba = digest(cpu, "rgba_sha256")?;
    ensure!(
        cpu["bytes"] == RGBA_BYTES
            && cpu["legacy_wire"] == true
            && observation["source_clock"]
                == json!({
                    "stream_index":0,"frame_index":0,"time_base":"1/1000",
                    "decoded_timestamps":PACKAGED_NVDEC_CLOCK,"selected_timestamp":PACKAGED_NVDEC_CLOCK[0],
                })
            && observation["same_packaged_owner_session"] == true
            && observation["component_decode_passed"] == component_passed
            && observation["scoped_required_error_code"] == "PERMISSION_DENIED"
            && observation["nonfirst_required_error_code"] == "INVALID_RANGE",
        "The packaged NVDEC software control, clock or refusal observations differ"
    );
    if component_passed {
        let surface = case.profile.decoded_surface();
        ensure!(
            component["codec"] == case.profile.decoder()
                && component["bit_depth"] == surface.bit_depth()
                && (surface.bit_depth() != 10
                    || (case
                        .profile
                        .accepts_probe_profile(&component["stream"]["profile"])
                        && component["stream"]["pix_fmt"] == surface.planar_pixel_format()))
                && component["software_surface_rejected"] == true
                && digest(component, "native_preview_rgba_sha256")? == rgba,
            "The packaged CPU preview differs from the validated component observation"
        );
    }

    match status {
        PASS => validate_cuda(case, &observation["gpu"], rgba, component_passed),
        FAIL => {
            ensure!(
                component_passed
                    && observation["reason"] == ROUTE_FAILURE
                    && observation["owner_required_error_code"] == "GPU_ROUTE_UNAVAILABLE",
                "The recorded NVDEC route refusal does not match the producer"
            );
            Ok(())
        }
        NOT_RUN => {
            ensure!(
                !component_passed && observation["reason"] == COMPONENT_NOT_PASSED,
                "The recorded NVDEC prerequisite does not match the component outcome"
            );
            Ok(())
        }
        _ => bail!("Unexpected packaged NVDEC observation status"),
    }
}

fn validate_cuda(
    case: &PackagedNvdecCase,
    gpu: &Value,
    rgba: &str,
    component_passed: bool,
) -> Result<()> {
    fields(
        gpu,
        &[
            "bytes",
            "rgba_sha256",
            "profile",
            "decoded_surface",
            "device_snapshot_sha256",
            "native_closure",
        ],
    )?;
    digest(gpu, "device_snapshot_sha256")?;
    let closure: nvdec::NativeClosure = serde_json::from_value(gpu["native_closure"].clone())?;
    ensure!(
        component_passed
            && gpu["bytes"] == RGBA_BYTES
            && digest(gpu, "rgba_sha256")? == rgba
            && gpu["profile"] == serde_json::to_value(case.profile)?
            && gpu["decoded_surface"] == serde_json::to_value(case.profile.decoded_surface())?
            && closure.graph_sha256 == case.graph_sha256
            && closure.is_closed(),
        "The packaged NVDEC device route, pixels or native closure differ"
    );
    Ok(())
}

fn validate_report(
    case: &PackagedNvdecCase,
    report: &Value,
    preflight: &Value,
    owner: &Value,
    candidate: &Value,
    corpus: &Value,
    inputs: &Value,
) -> Result<()> {
    let mut keys = vec![
        "schema_version",
        "scope",
        "case_id",
        "identities",
        "fixture_id",
        "fixture_sha256",
        "component_decode_case_id",
        "component_decode_case_sha256",
        "ffmpeg_sha256",
        "ffprobe_sha256",
        "recorded_epoch_seconds",
        "observation",
        "qualifies_release",
    ];
    let product_case = report.get("product_case");
    if product_case.is_some() {
        keys.push("product_case");
    }
    fields(report, &keys)?;
    let version = text(candidate, "release_tag", 32)?
        .strip_prefix('v')
        .context("Missing verified release version")?;
    let package = format!("numera-wiz-{version}-windows-x64");
    let archive = one(&candidate["assets"], "name", &format!("{package}.zip"))?;
    let verification = one(
        &candidate["assets"],
        "name",
        &format!("{package}-verification.json"),
    )?;
    let expected = json!({
        "source_sha":preflight["source_sha"],
        "candidate_sha256":preflight["candidate_sha256"],
        "application_sha256":preflight["application_sha256"],
        "profile_sha256":preflight["profile_sha256"],
        "harness_sha256":preflight["harness_sha256"],
        "bundle_manifest_sha256":preflight["bundle_manifest_sha256"],
        "owner_preflight_receipt_sha256":preflight["owner_receipt_sha256"],
        "owner_preflight_report_sha256":preflight["owner_report_sha256"],
        "fixtures_sha256":preflight["decode_fixtures_sha256"],
        "device_sha256":preflight["device_sha256"],
        "device_policy_sha256":preflight["device_policy_sha256"],
        "package_sha256":digest(archive, "sha256")?,
        "package_verification_sha256":digest(verification, "sha256")?,
    });
    let epoch = preflight["recorded_epoch_seconds"]
        .as_u64()
        .context("Missing authenticated preflight recording time")?;
    let fixture = one(&corpus["fixtures"], "id", case.fixture_id)?;
    let component = one(&owner["cases"], "id", case.fixture_id)?;
    let fixture_sha = digest(&fixture["encoded"], "sha256")?;
    ensure!(
        report["schema_version"] == 1
            && report["scope"] == PACKAGED_NVDEC_SCOPE
            && report["case_id"] == case.case_id
            && report["qualifies_release"] == false
            && report["identities"] == expected
            && report["fixture_id"] == case.fixture_id
            && digest(report, "fixture_sha256")? == fixture_sha
            && digest(component, "fixture_sha256")? == fixture_sha
            && report["component_decode_case_id"] == case.fixture_id
            && digest(report, "component_decode_case_sha256")?
                == sha256(&serde_json::to_vec(component)?)
            && digest(report, "ffmpeg_sha256")? == digest(&owner["ffmpeg"], "sha256")?
            && digest(report, "ffprobe_sha256")? == digest(&owner["ffprobe"], "sha256")?
            && report["recorded_epoch_seconds"]
                .as_u64()
                .is_some_and(|observed| {
                    (epoch..=epoch.saturating_add(RECORD_LIMIT_SECONDS)).contains(&observed)
                }),
        "The packaged NVDEC report does not match the exact reviewed preflight family"
    );
    if let Some(product_case) = product_case {
        let expected = packaged_nvdec_binding(
            inputs,
            digest(preflight, "owner_case_inputs_sha256")?,
            case,
            fixture,
        )?;
        ensure!(
            expected.as_ref() == Some(product_case)
                && report["observation"]["reason"] != GENERIC_FAILURE,
            "The packaged NVDEC product identity differs from the prepared input"
        );
    }
    validate_observation(case, &report["observation"], component)
}

fn retained_json(path: &Path, limit: u64, expected: &str) -> Result<Value> {
    let bytes = read_file(path, limit)?;
    ensure!(
        sha256(&bytes) == expected,
        "Authenticated candidate, fixture or owner bytes changed during NVDEC import"
    );
    decode_json(&bytes).context("Invalid authenticated preflight JSON")
}

pub(super) fn optional_import(
    work: &Path,
    origin: &Origin,
    preflight: &Value,
    inputs: &Value,
) -> Result<Option<Value>> {
    let requested = env::var("OWNER_NVDEC_OBSERVATION").unwrap_or_default();
    if requested.is_empty() {
        return Ok(None);
    }
    let (case, expected) = selection(&requested)?;
    let bytes = read_file(&work.join("receipt").join(case.report), MAX_REPORT_BYTES)?;
    let report = decode_report(&bytes, expected)?;
    let corpus = retained_json(
        &work.join("bundle/fixtures/decode-fixtures.json"),
        128 * 1024,
        digest(preflight, "decode_fixtures_sha256")?,
    )?;
    let owner = retained_json(
        &work.join("receipt/owner-preflight.json"),
        256 * 1024,
        digest(preflight, "owner_report_sha256")?,
    )?;
    let candidate = retained_json(
        &work.join("candidate/candidate-manifest.json"),
        MIB,
        digest(preflight, "candidate_sha256")?,
    )?;
    validate_report(
        case, &report, preflight, &owner, &candidate, &corpus, inputs,
    )?;

    let mut receipt = json!({
        "schema_version":1, "scope":"verified_packaged_nvdec_observation", "release_qualified":false,
        "case_id":case.case_id, "fixture_id":case.fixture_id, "fixture_sha256":report["fixture_sha256"],
        "component_decode_case_sha256":report["component_decode_case_sha256"],
        "ffmpeg_sha256":report["ffmpeg_sha256"], "ffprobe_sha256":report["ffprobe_sha256"],
        "recorded_epoch_seconds":report["recorded_epoch_seconds"], "identities":report["identities"],
        "candidate_run_id":origin.candidate_run, "candidate_manifest_artifact_id":origin.candidate_artifact,
        "bundle_run_id":origin.bundle_run, "bundle_run_attempt":origin.bundle_attempt,
        "bundle_artifact_id":origin.bundle_artifact, "bundle_archive_sha256":origin.bundle_archive_sha256,
        "bundle_job_id":decimal("PREFLIGHT_BUNDLE_JOB_ID")?,
        "reviewed_report":{"commit":origin.receipt_commit,"name":case.report,"bytes":bytes.len(),"sha256":expected},
        "import_run_id":decimal("GITHUB_RUN_ID")?, "import_run_attempt":decimal("GITHUB_RUN_ATTEMPT")?,
        "observation":report["observation"],
    });
    if let Some(product_case) = report.get("product_case") {
        receipt["product_case"] = product_case.clone();
    }
    Ok(Some(receipt))
}
