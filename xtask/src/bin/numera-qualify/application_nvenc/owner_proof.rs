//! Bind supplemental packaged NVIDIA evidence to the actual owner and private receipts.
use super::Route;
use crate::{
    application_lifecycle::owner::Owner,
    compute::string,
    overlap::closure_receipt,
    preflight_contract::{self as policy, require_native_nvidia_closure},
    windows::{hash_bytes, hash_file, read_document},
};
use anyhow::{Context, Result, ensure};
use nw_domain::{
    artifacts::ArtifactManifest,
    commands::decode_json,
    execution::NativeNvidiaClosure,
    records::JobState,
    views::{JobView, PlanReview},
};
use nw_platform::{process::ClosedSession, security};
use serde_json::Value;
use std::path::Path;

pub(crate) struct Parent {
    pub(crate) invocation: String,
    pub(crate) device_sha256: String,
}

pub(crate) fn verified_document(path: &Path, expected: &Value, limit: usize) -> Result<Value> {
    let bytes = read_document(path)?;
    ensure!(
        !bytes.is_empty() && bytes.len() <= limit && expected == &hash_bytes(&bytes),
        "Owner observer read a changed or oversized authenticated document"
    );
    Ok(decode_json(&bytes)?)
}

pub(crate) fn verify_parent(route: &Route<'_>, bundle: &Value, family: &Value) -> Result<Parent> {
    let receipt_path = route.output.join("owner-preflight-receipt.json");
    let report_path = route.output.join("owner-preflight.json");
    security::verify_private_file(&receipt_path, 16 * 1024)?;
    security::verify_private_file(&report_path, 256 * 1024)?;
    let receipt = verified_document(
        &receipt_path,
        &family["owner_preflight_receipt_sha256"],
        16 * 1024,
    )?;
    let report = verified_document(
        &report_path,
        &family["owner_preflight_report_sha256"],
        256 * 1024,
    )?;
    let invocation = string(&receipt, "invocation_id")?;
    let parsed = uuid::Uuid::parse_str(invocation)?;
    ensure!(
        parsed.get_version() == Some(uuid::Version::Random)
            && parsed.get_variant() == uuid::Variant::RFC4122
            && parsed.simple().to_string() == invocation,
        "Owner observation needs the exact protected v2 invocation"
    );
    let device_sha256 = hash_bytes(&serde_json::to_vec(&report["device"])?);
    ensure!(
        receipt["schema_version"] == 2
            && report["schema_version"] == 2
            && receipt["scope"] == policy::SCOPE
            && report["scope"] == policy::SCOPE
            && receipt["report"]["name"] == "owner-preflight.json"
            && receipt["report"]["sha256"] == family["owner_preflight_report_sha256"]
            && receipt["report"]["bytes"] == report_path.metadata()?.len()
            && receipt["candidate_sha256"] == family["candidate_sha256"]
            && receipt["bundle_manifest_sha256"] == family["bundle_manifest_sha256"]
            && report["invocation_id"] == invocation
            && report["candidate_sha256"] == family["candidate_sha256"]
            && report["bundle_manifest_sha256"] == family["bundle_manifest_sha256"]
            && report["application_sha256"] == family["application_sha256"]
            && report["profile_sha256"] == family["profile_sha256"]
            && report["harness_sha256"] == family["harness_sha256"]
            && report["decode_fixtures_sha256"] == bundle["decode_fixtures_sha256"]
            && report["device_policy_sha256"] == bundle["device_policy_sha256"]
            && report["device_sha256"] == device_sha256
            && report["device"]["driver"] == route.device.driver
            && report["device"]["reported_vram_mib"] == route.device.memory_mib
            && report["ffmpeg"]["sha256"] == route.ffmpeg_sha256
            && report["ffprobe"]["sha256"] == route.ffprobe_sha256,
        "Supplemental owner proof differs from the protected parent and device"
    );
    Ok(Parent {
        invocation: invocation.into(),
        device_sha256,
    })
}

pub(crate) fn owned_payload<'a>(actual: &'a [String], work: &Path) -> Option<&'a Path> {
    let payload = Path::new(actual.last()?);
    let staging = payload.parent()?;
    let name = staging
        .file_name()?
        .to_str()?
        .strip_prefix(".numera-job-")?;
    (staging.parent() == Some(work)
        && payload
            .file_name()
            .is_some_and(|name| name == "payload.mkv")
        && uuid::Uuid::parse_str(name).is_ok())
    .then_some(payload)
}

pub(crate) struct Approval {
    pub(crate) job_id: String,
    pub(crate) receipt_id: String,
    pub(crate) response_sha256: String,
}

pub(crate) async fn submit(
    owner: &Owner<'_>,
    review: &PlanReview,
    scope: &str,
    key: &str,
) -> Result<Approval> {
    let command = [
        "jobs",
        "submit",
        "--plan",
        &review.id,
        "--plan-hash",
        &review.hash,
        "--replay-scope",
        scope,
        "--idempotency-key",
        key,
    ];
    let (first, response_sha256) = owner.call_response(&command, 30).await?;
    let id = string(
        first
            .result
            .as_ref()
            .context("Missing accepted NVIDIA job")?,
        "job_id",
    )?;
    nw_domain::projects::validate_id(id)?;
    let receipt = first
        .receipt_id
        .context("Missing NVIDIA approval receipt")?;
    nw_domain::projects::validate_id(&receipt)?;
    let (replay, _) = owner.call_response(&command, 30).await?;
    ensure!(
        first.ok
            && replay.ok
            && replay.receipt_id.as_deref() == Some(receipt.as_str())
            && replay.result == first.result,
        "NVIDIA approval replay differs from the originally accepted job or receipt"
    );
    Ok(Approval {
        job_id: id.into(),
        receipt_id: receipt,
        response_sha256,
    })
}

pub(super) fn settled_probe_stages<'a>(
    review: &PlanReview,
    encode: &[String],
    checks: &'a [Vec<String>],
) -> Result<&'a [Vec<String>]> {
    let owned_payload = review
        .output_path
        .as_deref()
        .map(Path::new)
        .filter(|output| output.is_absolute())
        .and_then(Path::parent)
        .and_then(|parent| owned_payload(encode, parent))
        .and_then(Path::to_str);
    nw_domain::file_times::strip_verified_metadata_stage(
        checks,
        review.file_times.as_ref(),
        owned_payload,
    )
    .context("Recorded file-time stage differs from the reviewed policy or native staging payload")
}

pub(crate) fn settled_stage<'a>(
    route: &Route<'_>,
    state: &Path,
    review: &PlanReview,
    job: &'a JobView,
    id: &str,
) -> Result<(&'a [String], &'a NativeNvidiaClosure)> {
    let closure =
        require_native_nvidia_closure(job.native_nvidia_closure.as_ref(), id, &review.hash, false)?;
    let (stage, verifies) = job
        .prepared_stages
        .as_deref()
        .and_then(<[_]>::split_first)
        .context("Missing exact native NVIDIA stages")?;
    let verifies = settled_probe_stages(review, stage, verifies)?;
    ensure!(
        job.id == id
            && job.state == JobState::Succeeded
            && job.error.is_none()
            && job.plan.id == review.id
            && job.plan.hash == review.hash
            && job.plan.nvidia_binding.as_ref() == Some(&route.device)
            && job
                .verification
                .as_ref()
                .is_some_and(|value| !value.is_empty())
            && !verifies.is_empty()
            && verifies
                .iter()
                .all(|arguments| arguments.first().is_some_and(|program| {
                    let program = Path::new(program);
                    program.starts_with(state.join("embedded-media"))
                        && program
                            .file_name()
                            .is_some_and(|name| name == "ffprobe.exe")
                        && hash_file(program)
                            .is_ok_and(|(_, digest)| digest == route.ffprobe_sha256)
                })),
        "Finished NVIDIA work lacks its reviewed native execution and verification stages"
    );
    Ok((stage, closure))
}

pub(crate) async fn artifact(
    owner: &Owner<'_>,
    id: &str,
    review: &PlanReview,
    job: &JobView,
    output: &Path,
    limit: u64,
) -> Result<(u64, String)> {
    let artifact = format!("job-{id}");
    let (document, _) = owner
        .call_query(&["artifacts", "manifest", "--artifact-id", &artifact], 15)
        .await?;
    let manifest: ArtifactManifest = serde_json::from_value(
        document
            .result
            .context("Missing verified NVIDIA artifact manifest")?,
    )?;
    ensure!(
        output.metadata()?.len() <= limit,
        "NVIDIA output exceeds its fixed byte limit"
    );
    let (bytes, digest) = hash_file(output)?;
    ensure!(
        bytes <= limit
            && job.artifact.as_ref().is_some_and(|entry| {
                entry.sha256 == digest && entry.bytes.parse::<u64>().ok() == Some(bytes)
            })
            && manifest.job_id == id
            && manifest.plan_id == review.id
            && manifest.artifact_id == artifact
            && manifest.sha256 == digest
            && manifest.encoded_byte_count.parse::<u64>()? == bytes
            && manifest.availability == "retained_published_object",
        "Published NVIDIA output differs from its durable artifact identity"
    );
    Ok((bytes, digest))
}

pub(crate) fn owner_closed(closed: &ClosedSession) -> Result<Value> {
    ensure!(
        closed.child_spawned()
            && closed.child_reaped()
            && closed.outputs_joined()
            && closed.namespace_cleaned()
            && closed.coordinator_joined(),
        "The physical NVIDIA application owner did not settle"
    );
    Ok(closure_receipt(closed))
}
