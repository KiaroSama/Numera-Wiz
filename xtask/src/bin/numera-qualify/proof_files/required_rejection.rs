//! Retain private, completion-neutral evidence for the prepared strict GPU refusal.
use super::hash_bytes;
use crate::{
    desktop_cpu_observation::{CPU_REPORT, MAX_BYTES},
    owner_case_inputs::GPU_REJECTION_INPUT,
    preflight_contract::{
        SCOPE,
        owner_observation::{MAX_REPORT_BYTES, REFUSAL_REPORT, digest, refusal_readiness},
    },
};
use anyhow::{Context, Result, ensure};
use nw_domain::commands::decode_json;
use nw_platform::{
    files::{DirectoryStamp, SourceStamp},
    security::write_private,
};
use serde_json::{Value, json};
use std::{ffi::OsStr, io::Read};
use uuid::Uuid;

const SUMMARY: &str = "owner-required-gpu-evidence-readiness.json";
const PREFLIGHT_REPORT: &str = "owner-preflight.json";
const PREFLIGHT_RECEIPT: &str = "owner-preflight-receipt.json";
const MAX_SUMMARY_BYTES: usize = 8 * 1024;

struct HeldReport {
    name: &'static str,
    stamp: SourceStamp,
    document: Value,
    bytes: usize,
    sha256: String,
}

impl HeldReport {
    fn read(root: &DirectoryStamp, name: &'static str, limit: u64) -> Result<Self> {
        let stamp = root.open_child_source(OsStr::new(name))?;
        let mut bytes = Vec::new();
        stamp
            .try_clone_file()?
            .take(limit + 1)
            .read_to_end(&mut bytes)?;
        ensure!(
            !bytes.is_empty() && bytes.len() as u64 <= limit,
            "Required owner observation is empty or oversized: {name}"
        );
        stamp.revalidate()?;
        Ok(Self {
            name,
            stamp,
            bytes: bytes.len(),
            sha256: hash_bytes(&bytes),
            document: decode_json(&bytes)?,
        })
    }

    fn descriptor(&self) -> Value {
        json!({"name": self.name, "bytes": self.bytes, "sha256": self.sha256})
    }

    fn verify_original(&self, original: &Value) -> Result<()> {
        let mut bytes = serde_json::to_vec_pretty(original)?;
        bytes.push(b'\n');
        ensure!(
            self.document == *original
                && self.bytes == bytes.len()
                && self.sha256 == hash_bytes(&bytes),
            "Required owner observation changed after recording: {}",
            self.name
        );
        Ok(())
    }
}

pub(super) fn record(
    root: &DirectoryStamp,
    invocation: Uuid,
    family: &Value,
    (bundle, inputs): (&Value, &Value),
    device_sha256: &str,
    (refusal, cpu): (Option<&Value>, &Value),
) -> Result<()> {
    let Some(planned) = inputs.get(GPU_REJECTION_INPUT) else {
        ensure!(
            refusal.is_none(),
            "An unprepared refusal produced owner evidence"
        );
        return Ok(());
    };
    let refusal_original = refusal.context("The prepared owner refusal was not recorded")?;
    let base = HeldReport::read(root, PREFLIGHT_REPORT, 256 * 1024)?;
    let receipt = HeldReport::read(root, PREFLIGHT_RECEIPT, 16 * 1024)?;
    let refusal = HeldReport::read(root, REFUSAL_REPORT, MAX_REPORT_BYTES)?;
    let original_cpu = HeldReport::read(root, CPU_REPORT, MAX_BYTES as u64)?;
    refusal.verify_original(refusal_original)?;
    original_cpu.verify_original(cpu)?;

    let invocation_id = invocation.simple().to_string();
    let preflight = &base.document;
    let recorded = &receipt.document;
    ensure!(
        base.sha256 == digest(family, "owner_preflight_report_sha256")?
            && receipt.sha256 == digest(family, "owner_preflight_receipt_sha256")?
            && preflight["schema_version"] == 2
            && preflight["scope"] == SCOPE
            && recorded["schema_version"] == 2
            && recorded["scope"] == SCOPE
            && preflight["invocation_id"] == invocation_id
            && recorded["invocation_id"] == invocation_id
            && recorded["candidate_sha256"] == family["candidate_sha256"]
            && recorded["bundle_manifest_sha256"] == family["bundle_manifest_sha256"]
            && recorded["report"] == base.descriptor()
            && preflight["device_sha256"] == device_sha256
            && [
                "candidate_sha256",
                "bundle_manifest_sha256",
                "application_sha256",
                "profile_sha256",
                "harness_sha256"
            ]
            .into_iter()
            .all(|name| preflight[name] == family[name])
            && ["decode_fixtures_sha256", "device_policy_sha256"]
                .into_iter()
                .all(|name| preflight[name] == bundle[name]),
        "Required owner observation does not share the original v2 preflight invocation"
    );
    let mut binding = family.clone();
    binding["device_sha256"] = json!(device_sha256);
    for name in [
        "decode_fixtures_sha256",
        "device_policy_sha256",
        "owner_case_inputs_sha256",
    ] {
        binding[name] = bundle[name].clone();
    }
    binding["recorded_epoch_seconds"] = preflight["recorded_epoch_seconds"].clone();
    binding["owner_receipt_sha256"] = json!(receipt.sha256);
    binding["owner_report_sha256"] = json!(base.sha256);
    binding["cpu_reference_input_sha256"] = inputs["cpu_reference"]["input_sha256"].clone();
    let readiness =
        refusal_readiness(&refusal.document, &original_cpu.document, &binding, planned)?;

    let mut bytes = serde_json::to_vec_pretty(&json!({
        "schema_version": 1,
        "scope": "packaged_required_gpu_evidence_readiness",
        "candidate_sha256": family["candidate_sha256"],
        "source_sha": family["source_sha"],
        "bundle_manifest_sha256": family["bundle_manifest_sha256"],
        "owner_case_inputs_sha256": bundle["owner_case_inputs_sha256"],
        "invocation_id": invocation_id,
        "device_sha256": device_sha256,
        "owner_qualification_plan_bound": false,
        "release_qualified": false,
        "case": readiness,
        "members": [base.descriptor(), receipt.descriptor(), refusal.descriptor(), original_cpu.descriptor()],
    }))?;
    bytes.push(b'\n');
    ensure!(
        bytes.len() <= MAX_SUMMARY_BYTES,
        "The owner refusal readiness manifest exceeds its byte limit"
    );
    for member in [&base, &receipt, &refusal, &original_cpu] {
        member.stamp.revalidate()?;
    }
    root.revalidate()?;
    write_private(&root.path().join(SUMMARY), &bytes, false)?;
    Ok(())
}
