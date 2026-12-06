//! Check already authenticated F14 fragments with the shared release rules.
use super::{digest, field, read_case, read_document_with_limit, source_scope, validate_case_pair};
use anyhow::{Context, Result, ensure};
use serde_json::{Value, json};
use std::{collections::BTreeSet, env, fs, path::Path};

const SCOPE: &str = "partial_candidate_case_assembly";

const WORKFLOW_REF: &str = "KiaroSama/Numera-Wiz/.github/workflows/candidate.yml@refs/heads/main";
const MAX_REPORT_BYTES: u64 = 8 * 1024 * 1024;

pub(crate) fn verify(root: &Path) -> Result<()> {
    ensure!(
        env::var("GITHUB_ACTIONS").as_deref() == Ok("true")
            && env::var("GITHUB_WORKFLOW_REF").as_deref() == Ok(WORKFLOW_REF)
            && env::var("GITHUB_EVENT_NAME").as_deref() == Ok("workflow_dispatch"),
        "Partial capability verification belongs to the main candidate workflow"
    );
    let source = env::var("GITHUB_SHA").context("Missing exact candidate source")?;
    let mut args = env::args_os().skip(2);
    let report_path = args
        .next()
        .context("Missing authenticated partial report")?;
    ensure!(
        args.next().is_none(),
        "Provide one authenticated partial report"
    );
    let path = Path::new(&report_path);
    ensure!(
        fs::symlink_metadata(path)?.file_type().is_file(),
        "The authenticated partial report must be a regular file"
    );
    let report = read_document_with_limit(path, MAX_REPORT_BYTES)?;
    validate_report(root, &report, &source, &crate::tracked_completion(root)?)
}

fn validate_report(root: &Path, report: &Value, source: &str, tracked: &[Value]) -> Result<()> {
    ensure!(
        report["schema_version"].as_u64() == Some(1)
            && field(report, "scope")? == SCOPE
            && field(report, "source_sha")? == source
            && report["release_qualified"].as_bool() == Some(false)
            && report["promotion_eligible"].as_bool() == Some(false)
            && report["source_inventory"]["resolved_for_release"].as_u64() == Some(0),
        "Wrong authenticated partial candidate report scope"
    );
    digest(report, "candidate_sha256")?;
    let pairs = report["typed_case_pairs"]["protected_capability"]
        .as_array()
        .filter(|pairs| pairs.len() == 2)
        .context("Expected the two authenticated F14 case pairs")?;
    let policy = tracked
        .iter()
        .find(|row| row["subject_id"] == "F14")
        .context("Missing tracked F14 policy")?;
    let requirements = pairs.iter().map(|pair| &pair["requirement"]);
    source_scope::validate_case_claims(root, requirements)?;
    let mut variants = BTreeSet::new();
    for pair in pairs {
        let (key, expected) = read_case(&pair["requirement"])?;
        let (observed_key, actual) = read_case(&pair["observation"])?;
        let [subject, variant, platform, browser, _, surface, suite, _] = key;
        ensure!(
            key == observed_key
                && subject == "F14"
                && matches!(variant, "F14-C" | "F14-D")
                && variants.insert(variant)
                && platform == "linux-x64"
                && browser == "none"
                && surface == "cli"
                && suite == "hosted-owner-capability-cache-v1"
                && expected.row["source_obligations"] == json!([format!("A:{variant}")]),
            "Unexpected authenticated F14 case identity"
        );
        ensure!(
            expected.row["required_outcome"] == "pass",
            "F14 observations require a pass"
        );
        validate_case_pair(key, &expected, &actual, policy, false)?;
    }
    ensure!(
        report["source_inventory"]["typed_claim_ids_present"] == json!(["A:F14-C", "A:F14-D"]),
        "Authenticated F14 case claims disagree with the partial source inventory"
    );
    Ok(())
}

pub(super) fn self_check(root: &Path) -> Result<()> {
    let source = "1111111111111111111111111111111111111111";
    let tracked = crate::tracked_completion(root)?;
    let pair = |variant: &str, fixture: &str| {
        let mut required = json!({
            "key": {
                "subject_id": "F14", "variant": variant, "platform": "linux-x64", "browser": "none",
                "backend": "ci-cpu-fixture-component", "surface": "cli",
                "suite": "hosted-owner-capability-cache-v1", "fixture": fixture,
                "input_sha256": "a".repeat(64),
            },
            "source_obligations": [format!("A:{variant}")],
        });
        let mut observed = required.clone();
        required["required_outcome"] = json!("pass");
        observed.as_object_mut().expect("case object").extend(
            json!({
                "status": "pass", "outcome": "pass", "runner_version": "test-runner",
                "artifact_sha256": "b".repeat(64),
                "ci_run_url": format!("{}1/job/2", super::RUN_ORIGIN),
                "evidence_location": format!("{}1/artifacts/3", super::RUN_ORIGIN),
                "assertions": ["Validator fixture"],
            })
            .as_object()
            .expect("observation object")
            .clone(),
        );
        json!({"requirement": required, "observation": observed})
    };
    let report = json!({
        "schema_version": 1, "scope": SCOPE, "source_sha": source,
        "candidate_sha256": "c".repeat(64), "release_qualified": false, "promotion_eligible": false,
        "source_inventory": {"resolved_for_release": 0, "typed_claim_ids_present": ["A:F14-C", "A:F14-D"]},
        "typed_case_pairs": {"protected_capability": [
            pair("F14-C", "component-cache-namespace-isolation"),
            pair("F14-D", "forced-component-refresh-cpu-mpeg4-review"),
        ]},
    });
    validate_report(root, &report, source, &tracked)?;
    let pair_path = "/typed_case_pairs/protected_capability/0";
    for (relative, value) in [
        ("/observation/key/input_sha256", json!("d".repeat(64))),
        ("/observation/key/platform", json!("windows-x64")),
        ("/observation/status", json!("failed")),
        ("/observation/assertions", json!([])),
        ("/observation/ci_run_url", json!("https://example.org/1")),
        ("/observation/source_obligations", json!(["A:F14-D"])),
        (
            "/requirement/source_obligations",
            json!(["A:F14-C", "A:F14-C"]),
        ),
    ] {
        let mut invalid = report.clone();
        *invalid
            .pointer_mut(&format!("{pair_path}{relative}"))
            .expect("fixture path") = value;
        ensure!(
            validate_report(root, &invalid, source, &tracked).is_err(),
            "Partial capability verifier accepted changed {relative}"
        );
    }
    let mut crossed = report.clone();
    let changed = crossed.pointer_mut(pair_path).expect("fixture path");
    changed["requirement"]["source_obligations"] = json!(["A:F14-D"]);
    changed["observation"]["source_obligations"] = json!(["A:F14-D"]);
    ensure!(validate_report(root, &crossed, source, &tracked).is_err());
    let mut unknown = report.clone();
    let changed = unknown.pointer_mut(pair_path).expect("fixture path");
    changed["requirement"]["source_obligations"] = json!(["A:unknown-case"]);
    changed["observation"]["source_obligations"] = json!(["A:unknown-case"]);
    ensure!(validate_report(root, &unknown, source, &tracked).is_err());
    let mut incomplete = report.clone();
    incomplete["typed_case_pairs"]["protected_capability"] = json!([]);
    ensure!(validate_report(root, &incomplete, source, &tracked).is_err());
    let mut promoted = report.clone();
    promoted["source_inventory"]["resolved_for_release"] = json!(2);
    ensure!(validate_report(root, &promoted, source, &tracked).is_err());
    ensure!(validate_report(root, &report, "another-source", &tracked).is_err());
    let required: Vec<_> = report["typed_case_pairs"]["protected_capability"]
        .as_array()
        .expect("fixture pairs")
        .iter()
        .map(|pair| &pair["requirement"])
        .collect();
    ensure!(source_scope::validate(root, &json!({"cases": required})).is_err());
    Ok(())
}
