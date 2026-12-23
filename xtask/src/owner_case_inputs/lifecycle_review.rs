//! Bind the candidate's two sources to the existing NVIDIA lifecycle case.

use super::{
    COMPACT_PRODUCT_SUMMARY, PreparedEncode, identity, packaged_nvdec, packaged_nvenc,
    product_case, sha256,
};
use anyhow::{Context, Result, ensure};
use nw_domain::preview::nvdec::Profile;
use serde_json::{Value, json};

pub(crate) const CORPUS_FIELD: &str = "packaged_nvenc_lifecycle_preparation";
pub(super) const CASE: &str = "application_gpu_concurrency_and_cancel";
const BACKEND: &str = "nvidia-cuda";

pub(crate) fn corpus_record(contender_manifest_sha256: &str) -> Result<Value> {
    let record = json!({"schema_version":1,"contender_manifest_sha256":contender_manifest_sha256});
    identity(&record, "contender_manifest_sha256")?;
    Ok(record)
}

pub(super) fn prepare(
    policy: &Value,
    bundle: &Value,
    fixtures: &Value,
    cpu_input: &Value,
    summary_version: u64,
) -> Result<Option<PreparedEncode>> {
    let Some(record) = fixtures.get(CORPUS_FIELD) else {
        return Ok(None);
    };
    let long_digest = bundle["application_fixtures_sha256"]
        .as_str()
        .context("Missing protected lifecycle fixture manifest digest")?;
    ensure!(
        summary_version == COMPACT_PRODUCT_SUMMARY && record == &corpus_record(long_digest)?,
        "The lifecycle input differs from the versioned protected contender"
    );
    let short = &cpu_input["fixture"];
    ensure!(
        short["id"] == "h264_8bit",
        "Missing the fixed short lifecycle source"
    );
    packaged_nvdec::validate_fixture(Profile::H264Matroska, short)?;
    let policy = product_case(policy, CASE, BACKEND)?;
    let recipe = json!({
        "scope":"packaged_application_nvenc_lifecycle_observation",
        "encode":packaged_nvenc::recipe(),
        "long_source":{"fixture_manifest_sha256":long_digest,"packet_count":4800},
        "short_source":{"fixture_id":"h264_8bit","encoded_sha256":short["encoded"]["sha256"]},
        "expected":{
            "distinct_owned_roots":true,"restricted_device_selection_refused":true,
            "active_progress_brackets_contention":true,
            "contention":{"state":"failed","error_code":"GPU_DEVICE_BUSY","retryable":true,"published":false},
            "cancellation":{"state":"cancelled","error_code":"CANCELLED","published":false,"native_closure_required":true},
            "busy_replay_preserved":true,"retry_requires_new_job_and_receipt":true,
            "retry_output_verified":true,"success_replay_preserved":true,"both_owner_job_trees_closed":true,
        }
    });
    let input = json!({
        "schema_version":1,"scope":"prepared_packaged_nvenc_lifecycle_owner_case",
        "identities_sha256":sha256(&serde_json::to_vec(&cpu_input["identities"])?),
        "policy_sha256":sha256(&serde_json::to_vec(policy)?),
        "short_fixture_record_sha256":sha256(&serde_json::to_vec(short)?),
        "recipe_sha256":sha256(&serde_json::to_vec(&recipe)?),
    });
    let binding =
        json!({"input_sha256":sha256(&serde_json::to_vec(&input)?),"status":"owner_run_pending"});
    Ok(Some(PreparedEncode {
        case: CASE,
        backend: BACKEND,
        binding,
        recipe,
    }))
}
