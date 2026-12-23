//! Validate the binding carried by the two reviewed preflight parent records.

use super::{fields, is_hex, read_file, sha256, text};
use anyhow::{Context, Result, bail, ensure};
use nw_domain::commands::decode_json;
use serde_json::Value;
use std::path::Path;
use uuid::{Uuid, Variant, Version};

const RECEIPT_FIELDS: &[&str] = &[
    "schema_version",
    "scope",
    "candidate_sha256",
    "bundle_manifest_sha256",
    "report",
    "all_observed_cases_passed",
];

const REPORT_FIELDS: &[&str] = &[
    "schema_version",
    "scope",
    "candidate_sha256",
    "bundle_manifest_sha256",
    "application_sha256",
    "profile_sha256",
    "harness_sha256",
    "decode_fixtures_sha256",
    "device",
    "device_sha256",
    "device_policy_sha256",
    "recorded_epoch_seconds",
    "elapsed_ms",
    "ffmpeg",
    "ffprobe",
    "cases",
    "native_cpu_compute",
];

fn decode(bytes: &[u8]) -> Result<Value> {
    let document: Value = serde_json::from_slice(bytes).context("Invalid owner preflight JSON")?;
    if document["schema_version"] == 2 {
        return decode_json(bytes).context("Invalid reviewed version 2 owner preflight JSON");
    }
    Ok(document)
}

pub(super) fn read(path: &Path, limit: u64) -> Result<(Value, u64, String)> {
    let bytes = read_file(path, limit)?;
    Ok((decode(&bytes)?, bytes.len() as u64, sha256(&bytes)))
}

fn invocation(document: &Value, legacy_fields: &[&str]) -> Result<Option<Uuid>> {
    match document["schema_version"].as_u64() {
        Some(1) => {
            fields(document, legacy_fields)?;
            Ok(None)
        }
        Some(2) => {
            let mut current_fields = legacy_fields.to_vec();
            current_fields.push("invocation_id");
            fields(document, &current_fields)?;
            let raw = text(document, "invocation_id", 32)?;
            let id = Uuid::parse_str(raw).context("Invalid owner preflight invocation ID")?;
            ensure!(
                id.get_version() == Some(Version::Random)
                    && id.get_variant() == Variant::RFC4122
                    && is_hex(raw, 32),
                "Expected a canonical version 4 owner preflight invocation ID"
            );
            Ok(Some(id))
        }
        _ => bail!("Unsupported owner preflight record version"),
    }
}

pub(super) fn matched_invocation(receipt: &Value, report: &Value) -> Result<Option<Uuid>> {
    let receipt_invocation = invocation(receipt, RECEIPT_FIELDS)?;
    let report_invocation = invocation(report, REPORT_FIELDS)?;
    ensure!(
        receipt_invocation == report_invocation,
        "The reviewed owner preflight report and receipt versions or invocations differ"
    );
    Ok(report_invocation)
}

pub(super) fn self_check() -> Result<()> {
    use serde_json::json;

    let fixture = |expected: &[&str]| {
        let mut document = Value::Object(serde_json::Map::new());
        for &field in expected {
            document[field] = Value::Null;
        }
        document["schema_version"] = json!(1);
        document
    };
    let legacy_receipt = fixture(RECEIPT_FIELDS);
    let legacy_report = fixture(REPORT_FIELDS);
    ensure!(
        matched_invocation(&legacy_receipt, &legacy_report)?.is_none(),
        "Legacy owner preflight input acquired authentication"
    );

    let id = Uuid::parse_str("2ffd6cf9ae2e4b729d52b6cfa487c1d5")?;
    let versioned = |mut document: Value| {
        document["schema_version"] = json!(2);
        document["invocation_id"] = json!(id.simple().to_string());
        document
    };
    let receipt = versioned(legacy_receipt.clone());
    let report = versioned(legacy_report.clone());
    let raw_report = serde_json::to_vec(&report)?;
    ensure!(
        matched_invocation(&receipt, &decode(&raw_report)?)? == Some(id)
            && matched_invocation(&legacy_receipt, &report).is_err()
            && matched_invocation(&receipt, &legacy_report).is_err(),
        "Owner preflight versions lost their exact invocation semantics"
    );

    for invalid in [
        "2ffd6cf9ae2e4b729d52b6cfa487c1d6",
        "2ffd6cf9ae2e4b725d52b6cfa487c1d5",
        "2ffd6cf9ae2e5b729d52b6cfa487c1d5",
        "2FFD6CF9AE2E4B729D52B6CFA487C1D5",
    ] {
        let mut wrong = report.clone();
        wrong["invocation_id"] = json!(invalid);
        ensure!(
            matched_invocation(&receipt, &wrong).is_err(),
            "The reviewed report accepted an invalid or different invocation ID"
        );
    }
    let mut wrong_legacy = legacy_report;
    wrong_legacy["invocation_id"] = Value::Null;
    let duplicate = format!(
        "{{\"invocation_id\":\"{}\",{}",
        id.simple(),
        &std::str::from_utf8(&raw_report)?[1..]
    );
    ensure!(
        matched_invocation(&legacy_receipt, &wrong_legacy).is_err()
            && decode(duplicate.as_bytes()).is_err(),
        "The reviewed preflight accepted an unexpected or repeated invocation field"
    );
    Ok(())
}
