//! Verify that every owner case comes from the exact reviewed report.
use super::{OPEN_DIR, known_hash, read_pinned, require_private_directory, sha256};
use crate::{
    preflight_contract::{GPU, MAX_VRAM, MIN_BUILD, MIN_VRAM, OS_SKU},
    release_evidence::{Case, CaseKey, cases, digest, field},
};
use anyhow::{Context, Result, ensure};
use rustix::{
    fd::OwnedFd,
    fs::{self, Mode},
};
use serde_json::Value;
use std::{
    collections::{BTreeMap, BTreeSet},
    io::Read,
    path::Path,
};

const POLICY: &[u8] = include_bytes!("../../../../ci/qualification/owner-gpu-cases.json");
const CASE_COUNT: usize = 21;
const PLATFORM: &str = "windows-x64";
const SUITE: &str = "owner-gpu-qualification";
const SCOPE: &str = "owner_gpu_product_qualification";
const IDENTITIES: [&str; 6] = [
    "application_sha256",
    "device_policy_sha256",
    "fixture_manifest_sha256",
    "harness_sha256",
    "profile_sha256",
    "settings_sha256",
];
const POLICY_FIELDS: [&str; 7] = [
    "id", "required", "suite", "platform", "surface", "backend", "scope",
];

pub(super) struct Documents<'a> {
    pub(super) manifest: &'a Value,
    pub(super) required: &'a Value,
    pub(super) observed: &'a Value,
    pub(super) plan: &'a Value,
    pub(super) report: &'a Value,
}

pub(super) struct Review<'a> {
    pub(super) candidate_sha: &'a str,
    pub(super) run: &'a str,
    pub(super) location: &'a str,
    pub(super) sha256: &'a str,
}

fn case_index(document: &Value) -> Result<BTreeMap<&str, &Value>> {
    let cases = document["cases"]
        .as_array()
        .context("Missing owner cases")?;
    ensure!(
        cases.len() == CASE_COUNT,
        "Expected all {CASE_COUNT} owner qualification cases"
    );
    let mut index = BTreeMap::new();
    for case in cases {
        let id = field(case, "id")?;
        ensure!(
            id.len() <= 96
                && id
                    .bytes()
                    .next()
                    .is_some_and(|first| first.is_ascii_lowercase() || first.is_ascii_digit())
                && id.bytes().all(|byte| byte.is_ascii_lowercase()
                    || byte.is_ascii_digit()
                    || b"-._".contains(&byte))
                && index.insert(id, case).is_none(),
            "Invalid or repeated owner qualification case ID"
        );
    }
    Ok(index)
}

fn policy(root: &Path) -> Result<Value> {
    let policy: Value = serde_json::from_slice(POLICY)?;
    let mut mandate = Vec::new();
    let limit = 4 * 1024 * 1024;
    std::fs::File::open(root.join("docs/research-pack/Numera-Wiz-Implementation-Mandate-EN.md"))?
        .take(limit + 1)
        .read_to_end(&mut mandate)?;
    ensure!(
        mandate.len() as u64 <= limit
            && policy["schema_version"] == 1
            && policy["scope"] == SCOPE
            && digest(&policy, "mandate_sha256")? == sha256(&mandate),
        "Owner qualification policy differs from the pinned mandate"
    );
    Ok(policy)
}

type OwnerEvidence<'a> = BTreeMap<&'a str, (CaseKey<'a>, Case<'a>)>;

fn evidence_index(document: &Value) -> Result<OwnerEvidence<'_>> {
    let mut index = BTreeMap::new();
    for (key, case) in cases(document)? {
        let [_, _, _, _, _, _, suite, id] = key;
        if suite == SUITE {
            ensure!(
                index.insert(id, (key, case)).is_none(),
                "Duplicate owner evidence case"
            );
        }
    }
    ensure!(
        index.len() == CASE_COUNT,
        "Release evidence lacks the complete reviewed owner cases"
    );
    Ok(index)
}

fn check_documents(documents: &Documents<'_>, review: &Review<'_>) -> Result<()> {
    for document in [
        documents.required,
        documents.observed,
        documents.plan,
        documents.report,
    ] {
        ensure!(
            document["schema_version"] == 1
                && digest(document, "candidate_sha256")? == review.candidate_sha,
            "Owner qualification input has a different candidate or schema"
        );
    }
    let identities = &documents.plan["identities"];
    let identity_count = identities
        .as_object()
        .context("Missing owner plan identities")?
        .len();
    ensure!(
        documents.plan["scope"] == SCOPE
            && documents.report["scope"] == SCOPE
            && identity_count == IDENTITIES.len()
            && documents.report["identities"] == *identities,
        "Owner report identities or scope differ from the reviewed plan"
    );
    for name in IDENTITIES {
        digest(identities, name)?;
    }
    let target = &documents.manifest["owner_target"];
    for name in ["application_sha256", "profile_sha256"] {
        ensure!(
            digest(target, name)? == digest(identities, name)?,
            "Owner plan target differs from the candidate"
        );
    }
    verify_device(&documents.report["device"])?;
    Ok(())
}

fn bounded_text(value: &Value, limit: usize) -> bool {
    value.as_str().is_some_and(|text| {
        !text.is_empty() && text.chars().count() <= limit && !text.chars().any(char::is_control)
    })
}

fn verify_device(device: &Value) -> Result<()> {
    let os = field(device, "os")?;
    ensure!(
        os.len() <= 128
            && bounded_text(&device["cpu"], 512)
            && bounded_text(&device["driver"], 512)
            && device["ram_bytes"].as_u64().is_some_and(|bytes| bytes > 0)
            && device["os_sku"].as_u64() == Some(OS_SKU)
            && device["os_build"]
                .as_u64()
                .is_some_and(|build| build >= MIN_BUILD)
            && device["gpu"] == GPU
            && device["vram_mib"].as_u64() == Some(MAX_VRAM)
            && device["reported_vram_mib"]
                .as_u64()
                .is_some_and(|reported| (MIN_VRAM..=MAX_VRAM).contains(&reported)),
        "Owner report device differs from the required Windows RTX configuration"
    );
    Ok(())
}

fn verify_report_case(plan: &Value, report: &Value) -> Result<()> {
    let samples = &report["samples"];
    ensure!(
        report["status"] == "supported_and_passed"
            && digest(report, "input_sha256")? == digest(plan, "input_sha256")?
            && report["scope"] == plan["scope"]
            && report["assertions"].as_array().is_some_and(|assertions| {
                !assertions.is_empty()
                    && assertions.len() <= 64
                    && assertions.iter().all(|value| bounded_text(value, 512))
            })
            && ["elapsed_ms", "peak_rss_bytes", "peak_vram_bytes"]
                .into_iter()
                .all(|metric| samples[metric].as_u64().is_some()),
        "Owner report case does not contain the reviewed passing input and measured results"
    );
    digest(report, "command_plan_sha256")?;
    Ok(())
}

fn verify_observation(row: &Value, report: &Value, review: &Review<'_>) -> Result<()> {
    ensure!(
        row["status"] == "pass"
            && row["outcome"] == "pass"
            && digest(row, "artifact_sha256")? == review.sha256
            && field(row, "ci_run_url")? == review.run
            && field(row, "evidence_location")? == review.location
            && digest(row, "command_plan_sha256")? == digest(report, "command_plan_sha256")?
            && row["assertions"] == report["assertions"],
        "Owner observation differs from the exact reviewed report case"
    );
    Ok(())
}

fn verify_cases(policy: &Value, documents: &Documents<'_>, review: &Review<'_>) -> Result<()> {
    let expected = case_index(policy)?;
    let plans = case_index(documents.plan)?;
    let reports = case_index(documents.report)?;
    let required = evidence_index(documents.required)?;
    let observed = evidence_index(documents.observed)?;

    for (id, expected) in expected {
        let plan = plans
            .get(id)
            .context("Missing owner case in the reviewed plan")?;
        let report = reports
            .get(id)
            .context("Missing owner case in the reviewed report")?;
        ensure!(
            expected["required"] == true
                && expected["suite"] == SUITE
                && expected["platform"] == PLATFORM
                && expected["scope"] == "packaged_application"
                && POLICY_FIELDS
                    .into_iter()
                    .all(|field| plan[field] == expected[field]),
            "Owner plan case differs from the source-owned policy: {id}"
        );
        let input_sha = digest(plan, "input_sha256")?;
        let (required_key, expectation) = required
            .get(id)
            .context("Missing required owner evidence case")?;
        let (observed_key, observation) = observed
            .get(id)
            .context("Missing observed owner evidence case")?;
        ensure!(
            required_key == observed_key
                && required_key[2] == PLATFORM
                && required_key[4] == field(plan, "backend")?
                && required_key[5] == field(plan, "surface")?
                && expectation.input_sha256 == input_sha
                && observation.input_sha256 == input_sha
                && expectation.row["required_outcome"] == "pass",
            "Owner case axes differ between plan and evidence: {id}"
        );
        verify_report_case(plan, report).with_context(|| format!("Reviewed owner case {id}"))?;
        verify_observation(observation.row, report, review)
            .with_context(|| format!("Observed owner case {id}"))?;
    }
    Ok(())
}

fn safe_attachment(name: &str) -> bool {
    name.len() <= 96
        && name != "owner-qualification.json"
        && name
            .bytes()
            .next()
            .is_some_and(|first| first.is_ascii_alphanumeric())
        && name
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || b"-._".contains(&byte))
}

fn verify_attachments(directory: &OwnedFd, report: &Value) -> Result<()> {
    let list = report["attachments"]
        .as_array()
        .context("Missing reviewed attachment inventory")?;
    ensure!(list.len() <= 8, "Too many reviewed owner attachments");
    if list.is_empty() {
        return Ok(());
    }
    let attachments = fs::openat(directory, "attachments", OPEN_DIR, Mode::empty())?;
    require_private_directory(&attachments)?;
    let mut named = BTreeSet::new();
    for member in list {
        let attachment = field(member, "name")?;
        ensure!(
            safe_attachment(attachment) && named.insert(attachment),
            "Invalid or repeated reviewed owner attachment name"
        );
        read_pinned(
            &attachments,
            attachment,
            512 * 1024,
            digest(member, "sha256")?,
        )?;
    }
    Ok(())
}

pub(super) fn verify(
    root: &Path,
    directory: &OwnedFd,
    documents: Documents<'_>,
    review: Review<'_>,
) -> Result<()> {
    check_documents(&documents, &review)?;
    verify_cases(&policy(root)?, &documents, &review)?;
    verify_attachments(directory, documents.report)
}

pub(super) fn self_check() -> Result<()> {
    use serde_json::json;

    let policy: Value = serde_json::from_slice(POLICY)?;
    let mut incomplete = policy.clone();
    incomplete["cases"]
        .as_array_mut()
        .context("Pinned owner cases")?
        .pop();
    let empty_hosted_cases = json!({"schema_version":1,"cases":[],"release_qualified":false});
    let mismatched_review = Review {
        candidate_sha: "",
        run: "",
        location: "",
        sha256: "",
    };
    let incomplete_observation = json!({"status":"pass","outcome":"pass"});
    ensure!(
        verify_observation(&incomplete_observation, &Value::Null, &mismatched_review).is_err()
            && case_index(&policy)?.len() == CASE_COUNT
            && case_index(&incomplete).is_err()
            && evidence_index(&empty_hosted_cases).is_err()
            && [
                ".",
                "..",
                "../owner.json",
                "/owner.json",
                "owner-qualification.json"
            ]
            .into_iter()
            .all(|value| !safe_attachment(value))
            && !known_hash(&"0".repeat(64), 64),
        "The release owner input gate accepted incomplete, misplaced or ambiguous material"
    );
    Ok(())
}
