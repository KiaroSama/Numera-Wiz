//! Hosted conformance checks against deliberately synthetic evidence.
use super::validate_documents;
use anyhow::{Context, Result, ensure};
use serde_json::{Value, json};

const RUN: &str = "https://github.com/KiaroSama/Numera-Wiz/actions/runs/42";

fn fixture() -> (Value, Value, Vec<Value>, Value) {
    let candidate = "a".repeat(64);
    let input = "b".repeat(64);
    let artifact = "c".repeat(64);
    let linux = json!({
        "subject_id": "R19", "variant": "chapter-inline-document", "platform": "linux-x64",
        "backend": "standard-cpu", "browser": "none", "surface": "cli", "suite": "portable",
        "fixture": "chaptered-matroska", "input_sha256": input,
    });
    let mut windows = linux.clone();
    windows["platform"] = json!("windows-arm64");
    windows["surface"] = json!("browser-gui");
    windows["browser"] = json!("chromium");
    let required = json!({
        "schema_version": 1, "candidate_sha256": candidate,
        "cases": [
            {"key": linux, "required_outcome": "pass"},
            {"key": windows, "required_outcome": "pass"},
        ],
    });
    let observed = |key| {
        json!({
            "key": key, "outcome": "pass", "status": "pass", "artifact_sha256": artifact,
            "runner_version": "fixture-runner-v1", "ci_run_url": RUN,
            "assertions": ["reopened document bytes matched the canonical digest"],
            "evidence_location": "run-artifact:fixture-result.json",
        })
    };
    let results = json!({
        "schema_version": 1, "candidate_sha256": candidate,
        "cases": [observed(&linux), observed(&windows)],
    });
    let tracked = vec![json!({
        "subject_id": "R19", "subject_kind": "requirement", "status": "planned", "evidence": [],
    })];
    let qualification = json!({
        "schema_version": 1, "candidate_sha256": candidate, "records": [{
            "subject_id": "R19", "subject_kind": "requirement", "status": "qualified",
            "evidence": [{
                "artifact_sha256": artifact, "ci_run_url": RUN,
                "asserted_domain": "chapter-inline-document",
                "observed_outcome": "pass",
            }],
        }],
    });
    (required, results, tracked, qualification)
}

pub(super) fn run() -> Result<()> {
    matching_required_cases_and_retained_artifacts_are_accepted()?;
    omitted_or_substituted_dimensions_do_not_satisfy_required_cases()?;
    stale_inputs_mismatched_candidate_and_unlinked_artifacts_are_rejected()?;
    incomplete_or_unsupported_runtime_status_never_qualifies()?;
    permitted_unavailability_requires_an_exact_boundary_assertion()?;
    duplicate_empty_and_unrecorded_evidence_are_rejected()?;
    source_obligations_must_survive_the_observed_case()?;
    runtime_qualification_cannot_change_source_inventory()
}

fn matching_required_cases_and_retained_artifacts_are_accepted() -> Result<()> {
    let (required, mut results, tracked, ledger) = fixture();
    let original = super::ledger::derive(&required, &results, &tracked)?;
    cases_mut(&mut results)?.swap(0, 1);
    validate_documents(&required, &results, &tracked, &ledger)
        .context("Exact out-of-order evidence must qualify")?;
    let reversed = super::ledger::derive(&required, &results, &tracked)?;
    ensure!(
        original == reversed
            && original["records"][0]["evidence"]
                == json!([{
                    "artifact_sha256": "c".repeat(64), "ci_run_url": RUN,
                    "asserted_domain": "chapter-inline-document", "observed_outcome": "pass",
                }]),
        "The ledger must retain each paired proof once and be independent of case order"
    );
    cases_mut(&mut results)?.pop();
    ensure!(
        super::ledger::derive(&required, &results, &tracked).is_err(),
        "A partial case set cannot produce a ledger"
    );
    Ok(())
}

fn cases_mut(document: &mut Value) -> Result<&mut Vec<Value>> {
    document["cases"]
        .as_array_mut()
        .context("Synthetic evidence case array")
}

fn omitted_or_substituted_dimensions_do_not_satisfy_required_cases() -> Result<()> {
    let (required, results, tracked, ledger) = fixture();
    let mut missing = results.clone();
    cases_mut(&mut missing)?.pop();
    ensure!(
        validate_documents(&required, &missing, &tracked, &ledger).is_err(),
        "A missing platform result cannot qualify"
    );

    for field in [
        "surface", "fixture", "platform", "browser", "suite", "backend", "variant",
    ] {
        let mut different = results.clone();
        different["cases"][1]["key"][field] = json!("substitute");
        ensure!(
            validate_documents(&required, &different, &tracked, &ledger).is_err(),
            "A substituted case dimension cannot qualify: {field}"
        );
    }
    Ok(())
}

fn stale_inputs_mismatched_candidate_and_unlinked_artifacts_are_rejected() -> Result<()> {
    let (required, results, tracked, ledger) = fixture();
    let replacement = json!("d".repeat(64));
    let mut stale = results.clone();
    stale["cases"][1]["key"]["input_sha256"] = replacement.clone();
    ensure!(
        validate_documents(&required, &stale, &tracked, &ledger).is_err(),
        "A stale input digest cannot qualify"
    );
    ensure!(
        super::ledger::derive(&required, &stale, &tracked).is_err(),
        "A stale input cannot produce a ledger"
    );

    let mut different_candidate = results.clone();
    different_candidate["candidate_sha256"] = replacement.clone();
    ensure!(
        validate_documents(&required, &different_candidate, &tracked, &ledger).is_err(),
        "Different candidates cannot share the same promotion evidence"
    );

    let mut different_artifact = results.clone();
    different_artifact["cases"][1]["artifact_sha256"] = replacement;
    ensure!(
        validate_documents(&required, &different_artifact, &tracked, &ledger).is_err(),
        "An unrecorded artifact cannot qualify"
    );

    let mut different_run = results;
    different_run["cases"][1]["ci_run_url"] =
        json!("https://github.com/KiaroSama/Numera-Wiz/actions/runs/43");
    ensure!(
        validate_documents(&required, &different_run, &tracked, &ledger).is_err(),
        "An unrecorded CI run cannot qualify"
    );
    Ok(())
}

fn incomplete_or_unsupported_runtime_status_never_qualifies() -> Result<()> {
    let (required, results, tracked, ledger) = fixture();
    for status in [
        "fail",
        "skip",
        "skipped",
        "pending",
        "cancelled",
        "unsupported",
    ] {
        let mut incomplete = results.clone();
        incomplete["cases"][1]["status"] = json!(status);
        ensure!(
            validate_documents(&required, &incomplete, &tracked, &ledger).is_err(),
            "A nonpassing case cannot qualify: {status}"
        );
    }
    Ok(())
}

fn permitted_unavailability_requires_an_exact_boundary_assertion() -> Result<()> {
    let (mut required, mut results, mut tracked, mut ledger) = fixture();
    let disposition = json!({
        "category": "unsupported_semantics",
        "boundary": "Annex B excludes general 3D scene rendering",
    });
    cases_mut(&mut required)?.remove(0);
    cases_mut(&mut results)?.remove(0);
    required["cases"][0]["required_outcome"] = json!("documented_unavailable");
    required["cases"][0]["unavailability"] = disposition.clone();
    results["cases"][0]["outcome"] = json!("documented_unavailable");
    results["cases"][0]["unavailability"] = disposition;
    ledger["records"][0]["status"] = json!("unavailable");
    ledger["records"][0]["evidence"][0]["observed_outcome"] = json!("documented_unavailable");
    ensure!(
        validate_documents(&required, &results, &tracked, &ledger).is_err(),
        "Qualification runtime cannot create a source permission"
    );
    tracked[0]["permitted_unavailability"] = json!([required["cases"][0]["unavailability"]]);
    validate_documents(&required, &results, &tracked, &ledger)
        .context("A passing documented boundary assertion must qualify")?;
    let mut wrong_status = ledger.clone();
    wrong_status["records"][0]["status"] = json!("qualified");
    ensure!(
        validate_documents(&required, &results, &tracked, &wrong_status).is_err(),
        "An exact documented refusal cannot qualify an implemented action"
    );
    let derived = super::ledger::derive(&required, &results, &tracked)?;
    ensure!(
        derived["records"][0]["status"] == "unavailable",
        "A subject with only a permitted and observed refusal remains unavailable"
    );

    let mut invalid = results.clone();
    invalid["cases"][0]["unavailability"]["boundary"] = json!("any rendering");
    ensure!(
        validate_documents(&required, &invalid, &tracked, &ledger).is_err(),
        "A different unavailable boundary cannot qualify"
    );

    let mut unsupported = results.clone();
    unsupported["cases"][0]["status"] = json!("unsupported");
    ensure!(
        validate_documents(&required, &unsupported, &tracked, &ledger).is_err(),
        "An unsupported status is not a passing boundary assertion"
    );
    ensure!(
        super::ledger::derive(&required, &unsupported, &tracked).is_err(),
        "An unsupported runtime status cannot produce a ledger"
    );

    required["cases"][0]["unavailability"]["category"] = json!("not_implemented");
    results["cases"][0]["unavailability"]["category"] = json!("not_implemented");
    ensure!(
        validate_documents(&required, &results, &tracked, &ledger).is_err(),
        "Missing implementation is not permitted unavailability"
    );
    Ok(())
}

fn duplicate_empty_and_unrecorded_evidence_are_rejected() -> Result<()> {
    let (required, results, tracked, ledger) = fixture();
    for (field, wrong) in [
        ("asserted_domain", "different-chapter-scenario"),
        ("observed_outcome", "documented_unavailable"),
    ] {
        let mut mislabeled = ledger.clone();
        mislabeled["records"][0]["evidence"][0][field] = json!(wrong);
        ensure!(
            validate_documents(&required, &results, &tracked, &mislabeled).is_err(),
            "An exact artifact and run cannot excuse a different {field}"
        );
    }
    for variant in ["chapter-inline-document", "different-chapter-scenario"] {
        let mut extra = ledger.clone();
        let mut proof = extra["records"][0]["evidence"][0].clone();
        proof["asserted_domain"] = json!(variant);
        extra["records"][0]["evidence"]
            .as_array_mut()
            .unwrap()
            .push(proof);
        ensure!(
            validate_documents(&required, &results, &tracked, &extra).is_err(),
            "Redundant and unrelated proof tuples do not belong in the ledger"
        );
    }
    let mut duplicate = results.clone();
    cases_mut(&mut duplicate)?.push(results["cases"][0].clone());
    ensure!(
        validate_documents(&required, &duplicate, &tracked, &ledger).is_err(),
        "A duplicated case cannot masquerade as independent evidence"
    );

    let mut empty = results.clone();
    empty["cases"][1]["assertions"] = json!([]);
    ensure!(
        validate_documents(&required, &empty, &tracked, &ledger).is_err(),
        "A status without observed assertions cannot qualify"
    );

    let mut no_requirements = required.clone();
    no_requirements["cases"] = json!([]);
    ensure!(
        validate_documents(&no_requirements, &results, &tracked, &ledger).is_err(),
        "An empty required evidence manifest cannot qualify"
    );

    let mut missing_subject = tracked.clone();
    missing_subject.push(json!({
        "subject_id": "R18", "subject_kind": "requirement", "status": "planned",
    }));
    ensure!(
        validate_documents(&required, &results, &missing_subject, &ledger).is_err(),
        "Every tracked completion subject must have a qualification record"
    );

    let mut unqualified = ledger;
    unqualified["records"][0]["status"] = json!("implemented_unqualified");
    ensure!(
        validate_documents(&required, &results, &tracked, &unqualified).is_err(),
        "A pending completion subject cannot qualify"
    );
    Ok(())
}

fn runtime_qualification_cannot_change_source_inventory() -> Result<()> {
    let (required, results, tracked, qualification) = fixture();
    let mut different_candidate = qualification.clone();
    different_candidate["candidate_sha256"] = json!("d".repeat(64));
    ensure!(
        validate_documents(&required, &results, &tracked, &different_candidate).is_err(),
        "Dynamic qualification evidence cannot refer to a different candidate"
    );

    let mut different_kind = qualification.clone();
    different_kind["records"][0]["subject_kind"] = json!("platform");
    ensure!(
        validate_documents(&required, &results, &tracked, &different_kind).is_err(),
        "Dynamic qualification cannot change the tracked subject kind"
    );

    let mut extra = qualification.clone();
    let mut unexpected = extra["records"][0].clone();
    unexpected["subject_id"] = json!("untracked");
    extra["records"]
        .as_array_mut()
        .context("Synthetic qualification records")?
        .push(unexpected);
    ensure!(
        validate_documents(&required, &results, &tracked, &extra).is_err(),
        "Dynamic qualification cannot introduce an untracked completion subject"
    );
    Ok(())
}

fn source_obligations_must_survive_the_observed_case() -> Result<()> {
    let (mut required, mut observed, tracked, qualification) = fixture();
    required["cases"][0]["source_obligations"] = json!(["A:F13-A"]);
    ensure!(
        validate_documents(&required, &observed, &tracked, &qualification).is_err(),
        "Observed evidence cannot erase a scheduled source obligation"
    );
    observed["cases"][0]["source_obligations"] = json!(["A:F13-A"]);
    validate_documents(&required, &observed, &tracked, &qualification)
        .context("Observed evidence retained the exact source obligation")
}
