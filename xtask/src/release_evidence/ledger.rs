//! Derive a complete qualification ledger from independently validated case observations.
use super::{
    cases, digest, field, read_document_with_limit, run_url, tracked_index, validate_documents,
};
use anyhow::{Context, Result, ensure};
use serde_json::{Value, json};
use std::{
    collections::{BTreeMap, BTreeSet},
    env,
    path::Path,
};

const MAX_HOSTED_MEMBER_BYTES: u64 = 8 * 1024 * 1024;
const WORKFLOW_REF: &str = "KiaroSama/Numera-Wiz/.github/workflows/candidate.yml@refs/heads/main";

type EvidenceKey<'a> = (&'a str, &'a str, &'a str, &'a str);

#[derive(Default)]
struct ObservedSubject<'a> {
    working: bool,
    evidence: BTreeSet<EvidenceKey<'a>>,
}

pub(super) fn derive(required: &Value, observed: &Value, tracked: &[Value]) -> Result<Value> {
    let candidate = digest(required, "candidate_sha256")?;
    let tracked_subjects = tracked_index(tracked)?;
    let mut subjects = BTreeMap::<&str, ObservedSubject<'_>>::new();
    for ([subject, variant, ..], observation) in cases(observed)? {
        let outcome = field(observation.row, "outcome")?;
        let record = subjects.entry(subject).or_default();
        record.working |= outcome == "pass";
        record.evidence.insert((
            digest(observation.row, "artifact_sha256")?,
            run_url(observation.row)?,
            variant,
            outcome,
        ));
    }

    let records = subjects
        .into_iter()
        .map(|(subject, record)| -> Result<Value> {
            let tracked_subject = tracked_subjects.get(subject).with_context(|| {
                format!("Observed release evidence has an untracked subject: {subject}")
            })?;
            let status = if record.working {
                "qualified"
            } else {
                "unavailable"
            };
            let evidence = record
                .evidence
                .into_iter()
                .map(|(artifact, run, variant, outcome)| {
                    json!({
                        "artifact_sha256": artifact, "ci_run_url": run,
                        "asserted_domain": variant, "observed_outcome": outcome,
                    })
                })
                .collect::<Vec<_>>();
            Ok(json!({
                "subject_id": subject, "subject_kind": field(tracked_subject, "subject_kind")?,
                "status": status, "evidence": evidence,
            }))
        })
        .collect::<Result<Vec<_>>>()?;
    let ledger = json!({"schema_version": 1, "candidate_sha256": candidate, "records": records});
    validate_documents(required, observed, tracked, &ledger)?;
    Ok(ledger)
}

pub(crate) fn write_qualification_ledger(root: &Path) -> Result<()> {
    ensure!(
        env::var("GITHUB_WORKFLOW_REF").as_deref() == Ok(WORKFLOW_REF)
            && env::var("GITHUB_EVENT_NAME").as_deref() == Ok("workflow_dispatch"),
        "The qualification ledger belongs to the main candidate workflow"
    );
    let mut args = env::args_os().skip(2);
    let directory = args.next().context("Missing evidence directory")?;
    ensure!(args.next().is_none(), "Provide one evidence directory");
    let directory = Path::new(&directory);
    let candidate =
        super::source_scope::coverage::Candidate::read(&directory.join("candidate-manifest.json"))?;
    let read = |name| read_document_with_limit(&directory.join(name), MAX_HOSTED_MEMBER_BYTES);
    let required = read("required-evidence.json")?;
    ensure!(
        digest(&required, "candidate_sha256")? == candidate.manifest_sha256,
        "Required evidence does not identify the verified candidate manifest"
    );
    let observed = read("observed-evidence.json")?;
    let mut tracked = crate::tracked_completion(root)?;
    tracked.extend(super::source_scope::validate(root, &required)?);
    let ledger = derive(&required, &observed, &tracked)?;
    write_once(directory, &serde_json::to_vec(&ledger)?)
}

fn write_once(directory: &Path, bytes: &[u8]) -> Result<()> {
    ensure!(
        bytes.len() as u64 <= MAX_HOSTED_MEMBER_BYTES,
        "The qualification ledger exceeds its hosted evidence member limit"
    );
    nw_platform::security::write_private(
        &directory.join("qualification-ledger.json"),
        bytes,
        false,
    )?;
    Ok(())
}
