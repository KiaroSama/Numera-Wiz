//! Import a reviewed desktop and CPU manifest as supplemental owner evidence.
use super::{
    Origin, cpu_reference, decimal, env_hash, fields, required_rejection::ReviewedRefusal, sha256,
    text,
};
use crate::desktop_cpu_observation::{self as paired, Leaf};
use anyhow::{Context, Result, ensure};
use nw_domain::commands::decode_json;
use nw_platform::{
    files::{DirectoryStamp, SourceStamp},
    security,
};
use serde_json::{Value, json};
use std::{env, ffi::OsStr, fs, io::Read, path::Path};
use uuid::Uuid;

pub(super) const RECEIPT: &str = "owner-packaged-desktop-cpu-observation-receipt.json";
const REVIEWED_DIGEST: &str = "OWNER_DESKTOP_CPU_OBSERVATION_SHA256";
const AUTHENTICATED_CPU_RECORDING_WINDOW_SECONDS: u64 = 12 * 60;

struct PrivateMember {
    stamp: SourceStamp,
    bytes: Vec<u8>,
}

impl PrivateMember {
    fn read(directory: &DirectoryStamp, name: &str) -> Result<Self> {
        security::verify_private_file(&directory.path().join(name), paired::MAX_BYTES as u64)?;
        let stamp = directory.open_child_source(OsStr::new(name))?;
        let mut bytes = Vec::new();
        stamp
            .try_clone_file()?
            .take(paired::MAX_BYTES as u64 + 1)
            .read_to_end(&mut bytes)?;
        ensure!(
            !bytes.is_empty() && bytes.len() <= paired::MAX_BYTES,
            "Reviewed desktop observation member exceeds its byte limit"
        );
        stamp.revalidate()?;
        Ok(Self { stamp, bytes })
    }
}

pub(super) struct VerifiedPair {
    manifest: Value,
    window: Value,
    cpu: Value,
}

fn validate_window(report: &Value) -> Result<()> {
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
            "qualifies_release",
            "observation",
        ],
    )?;
    let window = &report["observation"];
    let mut expected = vec![
        "status",
        "same_owned_visible_top_level_window_twice",
        "initial_owner_command",
        "initial_owner_command_code",
        "primary_signaled",
        "active_processes",
        "owned_visible_window_absent_after_closure",
        "closure_method",
        "graceful_shutdown_exercised",
        "startup_ms",
        "closure_ms",
    ];
    let startup = window["startup_ms"]
        .as_u64()
        .filter(|value| (100..=30_000).contains(value))
        .context("No bounded native desktop startup was observed")?;
    if let Some(owner) = window.get("ready_owner_job") {
        expected.push("ready_owner_job");
        fields(
            owner,
            &[
                "active_processes_in_ready_window",
                "total_processes_through_closure",
                "observed_ms",
            ],
        )?;
        ensure!(
            owner["active_processes_in_ready_window"] == 2
                && owner["total_processes_through_closure"] == 2
                && owner["observed_ms"]
                    .as_u64()
                    .is_some_and(|ms| (startup..30_000).contains(&ms)),
            "The optional owned GUI and owner Job sample differs from the bounded observation"
        );
    }
    fields(window, &expected)?;
    ensure!(
        window["status"] == "supported_and_passed"
            && window["same_owned_visible_top_level_window_twice"] == true
            && window["initial_owner_command"] == "assets.list"
            && window["initial_owner_command_code"] == "OK"
            && window["primary_signaled"] == true
            && window["active_processes"] == 0
            && window["owned_visible_window_absent_after_closure"] == true
            && window["closure_method"] == "private_windows_job"
            && window["graceful_shutdown_exercised"] == false
            && window["closure_ms"].as_u64().is_some_and(|ms| ms <= 5_000),
        "The reviewed native desktop observation does not prove its bounded owned Window and Job closure"
    );
    Ok(())
}

pub(super) fn verify_pair(
    [manifest_bytes, window_bytes, cpu_bytes]: [&[u8]; 3],
    expected: &str,
    preflight: &Value,
    preflight_invocation: Option<Uuid>,
    legacy_cpu_recording_window: u64,
) -> Result<VerifiedPair> {
    ensure!(
        [manifest_bytes, window_bytes, cpu_bytes]
            .into_iter()
            .all(|bytes| !bytes.is_empty() && bytes.len() <= paired::MAX_BYTES)
            && sha256(manifest_bytes) == expected,
        "The reviewed paired manifest digest or member size differs"
    );
    let manifest = decode_json(manifest_bytes).context("Invalid reviewed desktop manifest")?;
    let invocation = Uuid::parse_str(text(&manifest, "invocation_id", 32)?)?;
    ensure!(
        preflight_invocation.is_none_or(|expected| expected == invocation),
        "The reviewed desktop manifest belongs to another preflight invocation"
    );
    let window = decode_json(window_bytes).context("Invalid reviewed native Window JSON")?;
    let cpu = decode_json(cpu_bytes).context("Invalid reviewed CPU reference JSON")?;
    let mut family = preflight.clone();
    family["owner_preflight_receipt_sha256"] = preflight["owner_receipt_sha256"].clone();
    family["owner_preflight_report_sha256"] = preflight["owner_report_sha256"].clone();
    let exact = paired::encode(
        invocation,
        &family,
        Leaf {
            original: &window,
            bytes: window_bytes,
            input_sha256: &preflight["supplemental_native_window_input_sha256"],
        },
        Leaf {
            original: &cpu,
            bytes: cpu_bytes,
            input_sha256: &preflight["cpu_reference_input_sha256"],
        },
    )?;
    ensure!(
        manifest_bytes == exact.as_slice(),
        "The reviewed desktop manifest does not identify these exact preflight and leaf bytes"
    );
    validate_window(&window)?;
    // The harness writes the CPU report after the required GPU refusal check.
    let recording_window = preflight_invocation.map_or(legacy_cpu_recording_window, |_| {
        AUTHENTICATED_CPU_RECORDING_WINDOW_SECONDS
    });
    cpu_reference::validate_reviewed_report(&cpu, preflight, recording_window)?;
    Ok(VerifiedPair {
        manifest,
        window,
        cpu,
    })
}

pub(super) fn optional_import(
    work: &Path,
    origin: &Origin,
    preflight: &Value,
    preflight_invocation: Option<Uuid>,
    refusal: Option<&ReviewedRefusal>,
) -> Result<Option<Value>> {
    if env::var(REVIEWED_DIGEST).unwrap_or_default().is_empty() {
        return Ok(None);
    }
    let expected = env_hash(REVIEWED_DIGEST, 64)?;
    let reports = work.join("receipt");
    ensure!(
        fs::symlink_metadata(&reports)?.is_dir(),
        "Expected an ordinary private receipt directory"
    );
    let directory = DirectoryStamp::capture_resolved(&security::private_directory(&reports)?)?;
    let manifest = PrivateMember::read(&directory, paired::REPORT)?;
    let window = PrivateMember::read(&directory, paired::WINDOW_REPORT)?;
    let cpu = PrivateMember::read(&directory, paired::CPU_REPORT)?;
    let manifest_object = manifest.stamp.object_identity()?;
    let window_object = window.stamp.object_identity()?;
    let cpu_object = cpu.stamp.object_identity()?;
    ensure!(
        manifest_object != window_object
            && manifest_object != cpu_object
            && window_object != cpu_object,
        "Expected three distinct reviewed desktop observation files"
    );

    let cpu_sha = sha256(&cpu.bytes);
    if !env::var("OWNER_CPU_REFERENCE_SHA256")
        .unwrap_or_default()
        .is_empty()
    {
        ensure!(
            env_hash("OWNER_CPU_REFERENCE_SHA256", 64)? == cpu_sha,
            "The independently reviewed CPU reference digest differs from the desktop pair"
        );
    }
    if let Some(refusal) = refusal {
        ensure!(
            refusal.receipt()["reviewed_cpu_reference"]["sha256"] == cpu_sha,
            "The GPU refusal and desktop pair name different reviewed CPU references"
        );
    }
    let pair = verify_pair(
        [&manifest.bytes, &window.bytes, &cpu.bytes],
        &expected,
        preflight,
        preflight_invocation,
        cpu_reference::recording_window(refusal, &cpu_sha),
    )?;
    cpu_reference::validate_pass_in_family(work, preflight, &pair.cpu["observation"])?;
    for source in [&manifest.stamp, &window.stamp, &cpu.stamp] {
        source.revalidate()?;
    }
    directory.revalidate()?;

    let mut receipt = json!({
        "schema_version": 1,
        "scope": "verified_packaged_windows_x64_desktop_cpu_leaf_observations",
        "derived_for_case_id": pair.manifest["case_id"],
        "release_qualified": false,
        "reported_invocation_id": pair.manifest["invocation_id"],
        "identity": pair.manifest["identity"],
        "reviewed_manifest": {"name": paired::REPORT, "bytes": manifest.bytes.len(), "sha256": expected},
        "members": pair.manifest["members"],
        "observations": {"native_window": pair.window["observation"], "cpu_reference": pair.cpu["observation"]},
        "receipt_commit": origin.receipt_commit,
        "candidate_run_id": origin.candidate_run,
        "candidate_manifest_artifact_id": origin.candidate_artifact,
        "bundle_run_id": origin.bundle_run,
        "bundle_run_attempt": origin.bundle_attempt,
        "bundle_artifact_id": origin.bundle_artifact,
        "bundle_archive_sha256": origin.bundle_archive_sha256,
        "import_run_id": decimal("GITHUB_RUN_ID")?,
        "import_run_attempt": decimal("GITHUB_RUN_ATTEMPT")?,
    });
    if let Some(invocation) = preflight_invocation {
        receipt["schema_version"] = json!(2);
        receipt["authenticated_invocation_id"] = json!(invocation.simple().to_string());
    }
    Ok(Some(receipt))
}
