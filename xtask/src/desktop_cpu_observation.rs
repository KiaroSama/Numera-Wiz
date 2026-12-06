//! Exact leaf binding for the derived, completion-neutral desktop CPU observation.
use anyhow::{Context, Result, ensure};
use serde_json::{Map, Value, json};
use sha2::{Digest, Sha256};
use uuid::{Uuid, Version};

pub(crate) const REPORT: &str = "owner-application-desktop-cpu-baseline-observation.json";
pub(crate) const WINDOW_REPORT: &str = "owner-application-native-window-observation.json";
pub(crate) const CPU_REPORT: &str = "owner-application-cpu-reference-observation.json";
pub(crate) const MAX_BYTES: usize = 16 * 1024;

const LEAF_FAMILY: &[&str] = &[
    "source_sha",
    "candidate_sha256",
    "application_sha256",
    "profile_sha256",
    "harness_sha256",
    "bundle_manifest_sha256",
    "owner_preflight_receipt_sha256",
    "owner_preflight_report_sha256",
    "owner_case_inputs_sha256",
];
const PREFLIGHT_FAMILY: &[&str] = &[
    "decode_fixtures_sha256",
    "device_policy_sha256",
    "device_sha256",
];

pub(crate) struct Leaf<'a> {
    pub(crate) original: &'a Value,
    pub(crate) bytes: &'a [u8],
    pub(crate) input_sha256: &'a Value,
}

pub(crate) fn both_passed(window: &Value, cpu: &Value) -> bool {
    [window, cpu]
        .into_iter()
        .all(|leaf| leaf["observation"]["status"] == "supported_and_passed")
}

fn digest(value: &Value, width: usize) -> Option<&str> {
    value.as_str().filter(|text| {
        text.len() == width
            && text
                .bytes()
                .all(|byte| matches!(byte, b'0'..=b'9' | b'a'..=b'f'))
            && text.bytes().any(|byte| byte != b'0')
    })
}

fn member(leaf: Leaf<'_>, family: &Value, name: &str, scope: &str, case: &str) -> Result<Value> {
    let report = leaf.original;
    ensure!(
        report["schema_version"] == 1
            && report["scope"] == scope
            && report["case_id"] == case
            && report["qualifies_release"] == false
            && digest(leaf.input_sha256, 64).is_some()
            && &report["case_input_sha256"] == leaf.input_sha256
            && LEAF_FAMILY
                .iter()
                .all(|field| report[*field] == family[*field]),
        "The exact desktop and CPU leaf identity differs from the owner invocation"
    );
    ensure!(
        !leaf.bytes.is_empty() && leaf.bytes.len() <= MAX_BYTES,
        "Desktop or CPU leaf observation exceeds its byte limit"
    );
    let mut expected = serde_json::to_vec_pretty(report)?;
    expected.push(b'\n');
    ensure!(
        leaf.bytes == expected.as_slice(),
        "Desktop or CPU leaf bytes changed after recording"
    );
    Ok(json!({
        "name": name,
        "case_id": case,
        "input_sha256": leaf.input_sha256,
        "bytes": leaf.bytes.len(),
        "sha256": hex::encode(Sha256::digest(leaf.bytes)),
    }))
}

pub(crate) fn encode(
    invocation_id: Uuid,
    family: &Value,
    window: Leaf<'_>,
    cpu: Leaf<'_>,
) -> Result<Vec<u8>> {
    ensure!(
        invocation_id.get_version() == Some(Version::Random)
            && both_passed(window.original, cpu.original),
        "The paired observation requires one invocation and two passing leaves"
    );
    let identity = LEAF_FAMILY
        .iter()
        .chain(PREFLIGHT_FAMILY)
        .map(|&field| {
            let width = if field == "source_sha" { 40 } else { 64 };
            let value = digest(&family[field], width)
                .with_context(|| format!("Invalid desktop CPU identity {field}"))?;
            Ok((field.to_owned(), Value::from(value)))
        })
        .collect::<Result<Map<_, _>>>()?;
    let window = member(
        window,
        family,
        WINDOW_REPORT,
        "packaged_windows_x64_native_window_observation",
        "application_windows_x64_native_window_startup_owned_closure",
    )?;
    let cpu = member(
        cpu,
        family,
        CPU_REPORT,
        "packaged_windows_x64_cpu_reference_observation",
        "application_cpu_only_reference",
    )?;
    let mut bytes = serde_json::to_vec_pretty(&json!({
        "schema_version": 1,
        "scope": "packaged_windows_x64_desktop_cpu_leaf_observations",
        "case_id": "application_desktop_startup_cpu_baseline",
        "qualifies_release": false,
        "invocation_id": invocation_id.simple().to_string(),
        "identity": identity,
        "members": {"native_window": window, "cpu_reference": cpu},
    }))?;
    bytes.push(b'\n');
    ensure!(
        bytes.len() <= MAX_BYTES,
        "Desktop CPU paired observation exceeds its byte limit"
    );
    Ok(bytes)
}
