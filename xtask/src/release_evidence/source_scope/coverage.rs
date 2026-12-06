//! Link authenticated fixture observations to pinned source obligations without release credit.

use super::{Scope, load, obligation_report, route_matches};
use crate::release_evidence::{CASE_FIELDS, CaseKey, RUN_ORIGIN, cases, digest, field, run_url};
use anyhow::{Context, Result, ensure};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{
    collections::BTreeSet,
    env, fs,
    fs::File,
    io::Read,
    path::{Path, PathBuf},
};

const MAX_MANIFEST_BYTES: u64 = 1024 * 1024;
const REPOSITORY: &str = "KiaroSama/Numera-Wiz";

fn sha256(bytes: &[u8]) -> String {
    hex::encode(Sha256::digest(bytes))
}

fn positive_decimal(value: &str) -> bool {
    !value.is_empty()
        && !value.starts_with('0')
        && value.len() <= 20
        && value.bytes().all(|byte| byte.is_ascii_digit())
}

pub(in crate::release_evidence) struct Candidate {
    pub(in crate::release_evidence) manifest_sha256: String,
    source_sha: String,
    ci_run: String,
    ci_attempt: u64,
}

impl Candidate {
    pub(in crate::release_evidence) fn read(path: &Path) -> Result<Self> {
        ensure!(
            env::var("GITHUB_ACTIONS").as_deref() == Ok("true")
                && env::var("GITHUB_REPOSITORY").as_deref() == Ok(REPOSITORY)
                && env::var("GITHUB_REF").as_deref() == Ok("refs/heads/main"),
            "Candidate coverage requires the trusted main workflow"
        );
        let mut bytes = Vec::new();
        File::open(path)
            .with_context(|| format!("Open candidate manifest {}", path.display()))?
            .take(MAX_MANIFEST_BYTES + 1)
            .read_to_end(&mut bytes)?;
        ensure!(
            bytes.len() as u64 <= MAX_MANIFEST_BYTES,
            "Candidate manifest exceeds its size limit"
        );
        let manifest: Value =
            serde_json::from_slice(&bytes).context("Decode candidate manifest")?;
        Self::from_manifest(&manifest, sha256(&bytes))
    }

    pub(in crate::release_evidence) fn from_manifest(
        manifest: &Value,
        manifest_sha256: String,
    ) -> Result<Self> {
        let source = field(manifest, "source_sha")?;
        let ci_run = field(manifest, "rust_ci_run_id")?;
        let ci_attempt = manifest["rust_ci_attempt"]
            .as_u64()
            .filter(|attempt| *attempt > 0 && *attempt <= 9_999_999_999)
            .context("Candidate requires a positive Rust CI attempt number")?;
        ensure!(
            manifest["schema_version"] == 1
                && source == env::var("GITHUB_SHA")?
                && source.len() == 40
                && source
                    .bytes()
                    .all(|byte| matches!(byte, b'0'..=b'9' | b'a'..=b'f'))
                && source.bytes().any(|byte| byte != b'0')
                && positive_decimal(ci_run),
            "Candidate coverage does not identify this exact source and its CI run"
        );
        Ok(Self {
            manifest_sha256,
            source_sha: source.into(),
            ci_run: ci_run.into(),
            ci_attempt,
        })
    }
}

fn linked_id(key: CaseKey<'_>) -> Option<&'static str> {
    let [
        subject,
        variant,
        platform,
        browser,
        backend,
        surface,
        suite,
        fixture,
    ] = key;
    if (platform, browser, suite) != ("linux-x64", "none", "hosted-editor-fixtures-v1") {
        return None;
    }
    match (subject, variant, backend, surface, fixture) {
        (
            "CD27",
            "analysis.scenes.plan/source-pts",
            "ci-cpu-fixture-component",
            "engine-fixture",
            "ffv1-black-white-four-fps",
        )
        | (
            "CD27",
            "analysis.scenes.plan/owner-edits",
            "ci-browser-preview-component",
            "owner-fixture",
            "ffv1-black-white-black-program-offset",
        ) => Some("C:filmcraft:clip.sceneEditDetection"),
        (
            "CD28",
            "analysis.scopes.request/decoded-pixels",
            "ci-cpu-fixture-component",
            "engine-fixture",
            "three-band-rgba-monitor",
        ) => Some("C:filmcraft:scopes.read"),
        (
            "CD18",
            "assets.metadata.update/project-log",
            "ci-browser-preview-component",
            "owner-fixture",
            "utf8-asset-log-undo",
        ) => Some("C:filmcraft:metadata.set"),
        _ => None,
    }
}

fn report(scope: &Scope, candidate: &Candidate, observations: Option<&Value>) -> Result<Value> {
    let inventory = obligation_report(scope);
    let source_manifest_sha256 = sha256(&serde_json::to_vec_pretty(&inventory)?);
    let mut links = Vec::new();
    let mut linked = BTreeSet::new();
    let mut observation_report_sha256 = None;
    if let Some(observations) = observations {
        ensure!(
            digest(observations, "candidate_sha256")? == candidate.manifest_sha256
                && observations["source_sha"] == candidate.source_sha
                && observations["coverage"] == "partial_hosted_fixtures"
                && observations["release_qualified"] == false,
            "Hosted observations identify a different candidate, source or evidence class"
        );
        observation_report_sha256 = Some(sha256(&serde_json::to_vec_pretty(observations)?));
        let run = format!("{RUN_ORIGIN}{}", candidate.ci_run);
        for (case_key, case) in cases(observations)? {
            let id =
                linked_id(case_key).context("No exact source route for the observed fixture")?;
            let rule = scope
                .get(id)
                .context("Observed fixture refers to a missing source ID")?;
            let [subject, variant, _, _, _, surface, _, _] = case_key;
            ensure!(
                route_matches(rule, subject, variant)
                    && !rule.surfaces.is_empty()
                    && !rule.surfaces.contains(&surface)
                    && !rule.must_assert_unavailable(),
                "Observed fixture has a different pinned route or qualification boundary: {id}"
            );
            let row = case.row;
            let evidence_location = field(row, "evidence_location")?;
            let job_url = run_url(row)?;
            ensure!(
                row["status"] == "pass"
                    && row["outcome"] == "pass"
                    && row.get("input_identity").is_some_and(Value::is_object)
                    && sha256(&serde_json::to_vec(&row["input_identity"])?) == case.input_sha256
                    && job_url
                        .strip_prefix(&format!("{run}/job/"))
                        .is_some_and(positive_decimal)
                    && evidence_location
                        .strip_prefix(&format!("{run}/artifacts/"))
                        .is_some_and(positive_decimal),
                "Observed fixture differs from its authenticated input or run: {id}"
            );
            linked.insert(id);
            links.push(json!({
                "source_obligation_id": id, "canonical_variant": rule.variant,
                "required_surfaces": rule.surfaces, "observed_case": row["key"],
                "artifact_sha256": digest(row, "artifact_sha256")?,
                "retained_receipt_sha256": digest(row, "retained_receipt_sha256")?,
                "ci_run_url": job_url, "evidence_location": evidence_location,
                "status": "fixture_observed_surface_unqualified",
            }));
        }
    }
    Ok(json!({
        "schema_version": 1,
        "candidate_sha256": candidate.manifest_sha256, "source_sha": candidate.source_sha,
        "rust_ci_run_id": candidate.ci_run, "rust_ci_attempt": candidate.ci_attempt,
        "release_qualified": false,
        "source_inventory": {
            "revision": inventory["revision"], "manifest_sha256": source_manifest_sha256,
            "source_sha256": inventory["source_sha256"],
        },
        "counts": {
            "source_obligations": scope.len(), "unresolved": scope.len(),
            "observations": links.len(), "observed_source_ids": linked.len(),
        },
        "unresolved_obligation_ids": scope.keys().collect::<Vec<_>>(),
        "hosted_fixture_observations_sha256": observation_report_sha256,
        "fixture_observations": links,
    }))
}

fn write(root: &Path, work: &Path, observations: Option<&Value>) -> Result<()> {
    let candidate = Candidate::read(&work.join("candidate/candidate-manifest.json"))?;
    let scope = load(root)?;
    let report = report(&scope, &candidate, observations)?;
    let output = work.join("result");
    fs::create_dir_all(&output)?;
    let pending = output.join("unresolved-source-coverage.pending");
    fs::write(&pending, serde_json::to_vec_pretty(&report)?)?;
    fs::rename(pending, output.join("unresolved-source-coverage.json"))?;
    Ok(())
}

pub(crate) fn write_baseline(root: &Path) -> Result<()> {
    let mut args = env::args_os().skip(2);
    let work = PathBuf::from(
        args.next()
            .context("Missing candidate coverage staging directory")?,
    );
    ensure!(
        args.next().is_none(),
        "Provide one candidate coverage staging directory"
    );
    write(root, &work, None)
}

pub(crate) fn write_observed(root: &Path, work: &Path, report: &Value) -> Result<()> {
    write(root, work, Some(report))
}

pub(super) fn self_check(root: &Path) -> Result<()> {
    let scope = load(root)?;
    let candidate = Candidate {
        manifest_sha256: "1".repeat(64),
        source_sha: "2".repeat(40),
        ci_run: "315".into(),
        ci_attempt: 1,
    };
    let baseline = report(&scope, &candidate, None)?;
    let ids = baseline["unresolved_obligation_ids"]
        .as_array()
        .context("Unresolved source IDs")?;
    ensure!(
        ids.len() == scope.len()
            && ids
                .iter()
                .zip(scope.keys())
                .all(|(id, expected)| id.as_str() == Some(expected.as_str()))
            && baseline["counts"]["observations"] == 0
            && baseline["release_qualified"] == false,
        "Partial baseline changed a pinned source obligation"
    );
    let key = [
        "CD18",
        "assets.metadata.update/project-log",
        "linux-x64",
        "none",
        "ci-browser-preview-component",
        "owner-fixture",
        "hosted-editor-fixtures-v1",
        "utf8-asset-log-undo",
    ];
    ensure!(
        linked_id(key) == Some("C:filmcraft:metadata.set"),
        "Asset log fixture link changed"
    );
    let mut wrong = key;
    wrong[0] = "CD20";
    ensure!(
        linked_id(wrong).is_none(),
        "Shared variant relabeled as another source obligation"
    );
    wrong = key;
    wrong[5] = "browser-gui";
    ensure!(
        linked_id(wrong).is_none(),
        "Owner fixture relabeled as an adapter"
    );

    let mut observation_key = CASE_FIELDS
        .into_iter()
        .zip(key)
        .map(|(field, value)| (field.to_owned(), json!(value)))
        .collect::<serde_json::Map<String, Value>>();
    let fixture_input = json!({"fixture": "hosted validation self-check"});
    observation_key.insert(
        "input_sha256".into(),
        json!(sha256(&serde_json::to_vec(&fixture_input)?)),
    );
    let mut observed = json!({
        "schema_version": 1, "candidate_sha256": candidate.manifest_sha256,
        "source_sha": candidate.source_sha, "coverage": "partial_hosted_fixtures",
        "release_qualified": false, "cases": [{
            "key": observation_key, "status": "pass", "outcome": "pass",
            "input_identity": fixture_input,
            "artifact_sha256": "3".repeat(64), "retained_receipt_sha256": "4".repeat(64),
            "ci_run_url": format!("{RUN_ORIGIN}315/job/86"),
            "evidence_location": format!("{RUN_ORIGIN}315/artifacts/334"),
        }],
    });
    let partial = report(&scope, &candidate, Some(&observed))?;
    ensure!(
        partial["unresolved_obligation_ids"] == baseline["unresolved_obligation_ids"]
            && partial["fixture_observations"][0]["source_obligation_id"]
                == "C:filmcraft:metadata.set"
            && partial["release_qualified"] == false,
        "A partial source observation received release credit"
    );
    observed["cases"][0]["input_identity"]["fixture"] = json!("changed");
    ensure!(
        report(&scope, &candidate, Some(&observed)).is_err(),
        "A stale fixture input hash passed the candidate report"
    );
    Ok(())
}
