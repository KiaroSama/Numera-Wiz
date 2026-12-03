//! Source-owned recipes and exact inputs prepared before the owner preflight runs.

use crate::preflight_contract::{FRAMES, HEIGHT, MAX_FRAME_MSE, MAX_SAMPLE_ERROR, WIDTH};
use anyhow::{Context, Result, ensure};
use nw_domain::commands::decode_json;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{fs, fs::File, io::Read, path::Path};

pub(crate) const FILE: &str = "owner-qualification-inputs.json";
pub(crate) const CPU_CASE: &str = "application_cpu_only_reference";
pub(crate) const CPU_TICKS: [u64; FRAMES] = [0, 42, 83, 125, 167, 208];
const NATIVE_SUPPLEMENT: &str = "application_windows_x64_native_window_startup_owned_closure";
const CASE_POLICY: &[u8] = include_bytes!("../../ci/qualification/owner-gpu-cases.json");

pub(crate) fn cpu_settings() -> Value {
    json!({"video_stream":0,"container":"matroska","crf":18,
        "preset":"balanced","audio":{"kind":"drop"},"compute":{"mode":"cpu_only"}})
}

pub(crate) fn sha256(bytes: &[u8]) -> String {
    hex::encode(Sha256::digest(bytes))
}

fn identity(value: &Value, key: &str) -> Result<()> {
    ensure!(
        value[key].as_str().is_some_and(|text| text.len() == 64
            && text
                .bytes()
                .all(|byte| matches!(byte, b'0'..=b'9' | b'a'..=b'f'))
            && text.bytes().any(|byte| byte != b'0')),
        "Invalid owner case identity {key}"
    );
    Ok(())
}

fn selected<'a>(rows: &'a [Value], id: &str) -> Result<&'a Value> {
    let mut matching = rows.iter().filter(|row| row["id"] == id);
    let entry = matching
        .next()
        .with_context(|| format!("Missing owner case input {id}"))?;
    ensure!(matching.next().is_none(), "Repeated owner case input {id}");
    Ok(entry)
}

fn cpu_case(policy: &Value) -> Result<&Value> {
    let cases = policy["cases"]
        .as_array()
        .context("Expected source-owned product cases")?;
    let cpu = selected(cases, CPU_CASE)?;
    ensure!(
        policy["schema_version"] == 1
            && policy["scope"] == "owner_gpu_product_qualification"
            && cpu["required"] == true
            && cpu["suite"] == "owner-gpu-qualification"
            && cpu["platform"] == "windows-x64"
            && cpu["surface"] == "cli"
            && cpu["backend"] == "software"
            && cpu["scope"] == "packaged_application",
        "The CPU input recipe does not match the source-owned product case"
    );
    identity(policy, "mandate_sha256")?;
    Ok(cpu)
}

pub(crate) fn cpu_policy_identity() -> Result<Value> {
    let policy = decode_json(CASE_POLICY)?;
    let case = cpu_case(&policy)?;
    Ok(json!({
        "case":case, "policy_sha256":sha256(CASE_POLICY),
        "case_sha256":sha256(&serde_json::to_vec(case)?), "mandate_sha256":policy["mandate_sha256"],
    }))
}

pub(crate) fn build(candidate: &Value, bundle: &Value, fixtures: &Value) -> Result<Value> {
    let target = &candidate["owner_target"];
    ensure!(
        candidate["schema_version"] == 1
            && target["platform"] == "windows-x64"
            && fixtures["schema_version"] == 1
            && fixtures["candidate_sha256"] == bundle["candidate_sha256"],
        "Owner cases require the exact Windows x64 candidate and prepared corpus"
    );
    for key in ["application_sha256", "profile_sha256"] {
        identity(target, key)?;
    }
    for key in [
        "candidate_sha256",
        "harness_sha256",
        "decode_fixtures_sha256",
        "device_policy_sha256",
    ] {
        identity(bundle, key)?;
    }

    let policy = decode_json(CASE_POLICY)?;
    let cpu = cpu_case(&policy)?;
    let cases = policy["cases"]
        .as_array()
        .context("Expected source-owned product cases")?;
    let fixture = selected(
        fixtures["fixtures"]
            .as_array()
            .context("Expected decode corpus inputs")?,
        "h264_8bit",
    )?;
    identity(&fixture["encoded"], "sha256")?;
    identity(fixture, "cpu_reference_sha256")?;
    ensure!(
        fixture["encoded"]["bytes"]
            .as_u64()
            .is_some_and(|bytes| bytes > 0)
            && fixture["decoded_bytes"] == FRAMES * WIDTH * HEIGHT * 3 / 2,
        "The CPU input requires measured encoded and decoded fixture byte counts"
    );
    let identities = json!({
        "candidate_sha256":bundle["candidate_sha256"],
        "application_sha256":target["application_sha256"], "profile_sha256":target["profile_sha256"],
        "harness_sha256":bundle["harness_sha256"], "fixture_manifest_sha256":bundle["decode_fixtures_sha256"],
        "device_policy_sha256":bundle["device_policy_sha256"], "product_case_policy_sha256":sha256(CASE_POLICY)
    });
    let recipes = json!({
        "cpu_reference":{
            "command":"media.encode", "settings":cpu_settings(), "encoder":"libx264", "decoder":"software",
            "expected_output_profile":"High", "presentation_ticks":CPU_TICKS, "time_base":"1/1000",
            "max_frame_mse":MAX_FRAME_MSE, "max_sample_error":MAX_SAMPLE_ERROR,
            "owner_must_close":true
        },
        "native_window":{
            "arguments":["--data-dir","<fresh-private-root>"], "media_inputs":[],
            "native_owner_ready_command":"assets.list", "native_owner_ready_outcome":"OK",
            "owned_visible_window_samples":2, "closure":"private_windows_job", "active_after_closure":0,
            "startup_limit_ms":30000, "sample_interval_ms":100, "closure_limit_ms":5000
        }
    });
    let settings_sha256 = sha256(&serde_json::to_vec(&recipes)?);
    let cpu_input = json!({"identities":identities,"policy":cpu,"recipe":recipes["cpu_reference"],"fixture":fixture});
    let native_input = json!({"identities":identities,"recipe":recipes["native_window"]});
    let unresolved = cases
        .iter()
        .filter(|case| case["id"] != CPU_CASE)
        .map(|case| &case["id"])
        .collect::<Vec<_>>();
    Ok(json!({
        "schema_version":1, "scope":"partial_owner_product_case_inputs",
        "candidate_sha256":bundle["candidate_sha256"], "settings_sha256":settings_sha256,
        "release_qualified":false,
        "cpu_reference":{
            "input":cpu_input, "input_sha256":sha256(&serde_json::to_vec(&cpu_input)?),
            "status":"owner_run_pending"
        },
        "supplemental_native_window":{
            "id":NATIVE_SUPPLEMENT, "input":native_input,
            "input_sha256":sha256(&serde_json::to_vec(&native_input)?), "status":"owner_run_pending"
        },
        "unresolved_product_input_ids":unresolved
    }))
}

fn read_file(path: &Path, maximum: u64) -> Result<Vec<u8>> {
    ensure!(
        fs::symlink_metadata(path)?.is_file(),
        "Expected ordinary case input data"
    );
    let mut bytes = Vec::new();
    File::open(path)?
        .take(maximum + 1)
        .read_to_end(&mut bytes)?;
    ensure!(
        !bytes.is_empty() && bytes.len() as u64 <= maximum,
        "Case input exceeds its byte limit"
    );
    Ok(bytes)
}

pub(crate) fn authenticate(root: &Path, candidate: &Value, bundle: &Value) -> Result<Value> {
    let input = read_file(&root.join(FILE), 16 * 1024)?;
    let fixtures = read_file(&root.join("fixtures/decode-fixtures.json"), 128 * 1024)?;
    verify(candidate, bundle, &fixtures, &input)
}

pub(crate) fn verify(
    candidate: &Value,
    bundle: &Value,
    fixtures: &[u8],
    input: &[u8],
) -> Result<Value> {
    ensure!(
        bundle["owner_case_inputs_sha256"] == sha256(input)
            && bundle["decode_fixtures_sha256"] == sha256(fixtures),
        "The protected case inputs or fixture corpus differ from the preflight manifest"
    );
    let document = decode_json(input)?;
    let expected = build(candidate, bundle, &decode_json(fixtures)?)?;
    ensure!(
        document == expected,
        "Protected case inputs differ from the expected recipe"
    );
    Ok(document)
}
