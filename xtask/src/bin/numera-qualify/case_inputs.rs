//! Prepare candidate input identities and bind owner observations to them.

use crate::{owner_case_inputs, preflight_contract, proof_files};
use anyhow::{Context, Result, ensure};
use nw_domain::commands::decode_json;
use serde_json::{Value, json};
use std::{env, path::Path};

pub(super) fn prepare(fixtures: &Path, candidate: &Value, expected: &str) -> Result<()> {
    let root = fixtures
        .parent()
        .context("Missing preflight bundle directory")?;
    let policy = proof_files::read_document(&root.join("owner-preflight-policy.json"))?;
    ensure!(
        decode_json(&policy)? == preflight_contract::policy(),
        "Candidate preflight policy differs from trusted source"
    );
    let manifest = proof_files::read_document(&fixtures.join("decode-fixtures.json"))?;
    let bundle = json!({
        "candidate_sha256":expected,
        "harness_sha256":proof_files::hash_file(&env::current_exe()?)?.1,
        "device_policy_sha256":proof_files::hash_bytes(&policy),
        "decode_fixtures_sha256":proof_files::hash_bytes(&manifest)
    });
    let plan = owner_case_inputs::build(candidate, &bundle, &decode_json(&manifest)?)?;
    proof_files::write_report(&root.join(owner_case_inputs::FILE), &plan)
}

pub(super) fn bind(mut report: Value, bundle: &Value, plan: &Value, case: &str) -> Value {
    report["owner_case_inputs_sha256"] = bundle["owner_case_inputs_sha256"].clone();
    report["case_input_sha256"] = plan[case]["input_sha256"].clone();
    report
}
