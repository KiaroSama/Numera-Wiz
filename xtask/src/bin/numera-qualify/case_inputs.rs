//! Prepare candidate input identities and bind owner observations to them.

use crate::{
    decode, owner_case_inputs, preflight_contract, proof_files,
    proof_files::{hash_bytes, hash_file, read_document},
    windows::{Candidate, candidate},
};
use anyhow::{Context, Result, ensure};
use nw_domain::commands::decode_json;
use serde_json::{Value, json};
use std::{
    env,
    fs::OpenOptions,
    io::Write,
    path::{Path, PathBuf},
};

pub(super) struct PreparedBundle {
    pub(super) bundle: Value,
    pub(super) candidate: Candidate,
    pub(super) fixtures_root: PathBuf,
    pub(super) fixtures: Vec<Value>,
    pub(super) device_policy_sha256: String,
    pub(super) inputs: Value,
}

pub(super) fn open(
    manifest: &Path,
    expected_digest: &str,
    application: &Path,
) -> Result<PreparedBundle> {
    let bundle_root = manifest
        .parent()
        .context("Missing owner bundle directory")?;
    let bundle_bytes = read_document(manifest)?;
    ensure!(
        hash_bytes(&bundle_bytes) == expected_digest,
        "Owner bundle manifest checksum mismatch"
    );
    let bundle: Value = serde_json::from_slice(&bundle_bytes)?;
    ensure!(
        bundle["schema_version"] == 1 && bundle["scope"] == preflight_contract::SCOPE,
        "Unexpected owner bundle manifest"
    );
    let expected = bundle["candidate_sha256"]
        .as_str()
        .context("Missing candidate manifest digest")?;
    let candidate = candidate(
        &bundle_root.join("candidate-manifest.json"),
        expected,
        &application.canonicalize()?,
    )?;
    let (_, harness) = hash_file(&env::current_exe()?)?;
    ensure!(
        bundle["harness_sha256"] == harness
            && bundle["source_sha"] == candidate.manifest["source_sha"],
        "Owner harness identity does not match the candidate"
    );
    let fixtures_root = bundle_root.join("fixtures").canonicalize()?;
    let fixtures_digest = bundle["decode_fixtures_sha256"]
        .as_str()
        .context("Missing decode fixture manifest digest")?;
    let fixtures = decode::load_fixtures(&fixtures_root, expected, fixtures_digest)?;
    let policy_bytes = read_document(&bundle_root.join("owner-preflight-policy.json"))?;
    let device_policy_sha256 = hash_bytes(&policy_bytes);
    ensure!(
        bundle["device_policy_sha256"] == device_policy_sha256
            && serde_json::from_slice::<Value>(&policy_bytes)? == preflight_contract::policy(),
        "Owner preflight policy differs from the compiled source"
    );
    let inputs = owner_case_inputs::authenticate(bundle_root, &candidate.manifest, &bundle)?;
    Ok(PreparedBundle {
        bundle,
        candidate,
        fixtures_root,
        fixtures,
        device_policy_sha256,
        inputs,
    })
}

pub(super) fn prepare(
    fixtures: &Path,
    candidate: &Value,
    expected: &str,
    contender_manifest: Option<&str>,
) -> Result<()> {
    let root = fixtures
        .parent()
        .context("Missing preflight bundle directory")?;
    let policy = proof_files::read_document(&root.join("owner-preflight-policy.json"))?;
    ensure!(
        decode_json(&policy)? == preflight_contract::policy(),
        "Candidate preflight policy differs from trusted source"
    );
    let manifest = proof_files::read_document(&fixtures.join("decode-fixtures.json"))?;
    let mut bundle = json!({
        "candidate_sha256":expected,
        "harness_sha256":proof_files::hash_file(&env::current_exe()?)?.1,
        "device_policy_sha256":proof_files::hash_bytes(&policy),
        "decode_fixtures_sha256":proof_files::hash_bytes(&manifest)
    });
    if let Some(contender_manifest) = contender_manifest {
        bundle["application_fixtures_sha256"] = json!(contender_manifest);
    }
    let plan = owner_case_inputs::build(candidate, &bundle, &decode_json(&manifest)?)?;
    let bytes = owner_case_inputs::encode(&plan)?;
    let mut file = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(root.join(owner_case_inputs::FILE))?;
    file.write_all(&bytes)?;
    file.sync_all()?;
    Ok(())
}

pub(super) fn bind(mut report: Value, bundle: &Value, plan: &Value, case: &str) -> Value {
    report["owner_case_inputs_sha256"] = bundle["owner_case_inputs_sha256"].clone();
    report["case_input_sha256"] = plan[case]["input_sha256"].clone();
    report
}
