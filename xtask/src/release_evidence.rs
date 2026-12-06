//! Validate the generated release evidence join from mandate section 8.
use anyhow::{Context, Result, bail, ensure};
use serde_json::Value;
use std::{
    collections::{BTreeMap, BTreeSet},
    fs::File,
    io::Read,
    path::Path,
};

#[cfg(target_os = "linux")]
mod assembly;
mod ledger;
mod partial_capability;
mod source_scope;
mod tests;

#[cfg(target_os = "linux")]
pub(crate) use assembly::run as assemble;
pub(crate) use ledger::write_qualification_ledger;
pub(crate) use partial_capability::verify as verify_partial_capability;
pub(crate) use source_scope::coverage::{
    write_baseline as write_candidate_coverage, write_observed,
};

const MAX_DOCUMENT_BYTES: u64 = 64 * 1024 * 1024;
const RUN_ORIGIN: &str = "https://github.com/KiaroSama/Numera-Wiz/actions/runs/";
const CASE_FIELDS: [&str; 8] = [
    "subject_id",
    "variant",
    "platform",
    "browser",
    "backend",
    "surface",
    "suite",
    "fixture",
];

type CaseKey<'a> = [&'a str; CASE_FIELDS.len()];
type EvidenceKey<'a> = (&'a str, &'a str, &'a str, &'a str);

struct Case<'a> {
    input_sha256: &'a str,
    row: &'a Value,
}

struct Completion<'a> {
    unavailable: bool,
    evidence: BTreeSet<EvidenceKey<'a>>,
}

pub(crate) fn self_check() -> Result<()> {
    tests::run()?;
    let root = Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .context("Workspace root")?;
    source_scope::self_check(root)?;
    #[cfg(target_os = "linux")]
    assembly::self_check()?;
    partial_capability::self_check(root)
}

pub(crate) fn write_source_obligations(root: &Path) -> Result<()> {
    let output = root.join("target/required-evidence-source-scope.json");
    std::fs::create_dir_all(root.join("target"))?;
    std::fs::write(
        output,
        serde_json::to_vec_pretty(&source_scope::report(root)?)?,
    )?;
    Ok(())
}

pub(crate) fn validate(root: &Path, tracked: &[Value]) -> Result<()> {
    let required = read_document(&root.join("target/required-evidence.json"))?;
    let tracked = tracked_with_source(root, &required, tracked.to_vec())?;
    let observed = read_document(&root.join("target/observed-evidence.json"))?;
    let qualification = read_document(&root.join("target/qualification-ledger.json"))?;
    validate_documents(&required, &observed, &tracked, &qualification)
}

fn tracked_with_source(
    root: &Path,
    required: &Value,
    mut tracked: Vec<Value>,
) -> Result<Vec<Value>> {
    tracked.extend(source_scope::validate(root, required)?);
    Ok(tracked)
}

fn read_document(path: &Path) -> Result<Value> {
    read_document_with_limit(path, MAX_DOCUMENT_BYTES)
}

fn read_document_with_limit(path: &Path, limit: u64) -> Result<Value> {
    let file = File::open(path).with_context(|| format!("Open {}", path.display()))?;
    let mut bytes = Vec::new();
    file.take(limit + 1)
        .read_to_end(&mut bytes)
        .with_context(|| format!("Read {}", path.display()))?;
    ensure!(
        bytes.len() as u64 <= limit,
        "Release evidence exceeds its size limit: {}",
        path.display()
    );
    serde_json::from_slice(&bytes).with_context(|| format!("Decode {}", path.display()))
}

fn field<'a>(object: &'a Value, name: &str) -> Result<&'a str> {
    object[name]
        .as_str()
        .filter(|value| !value.is_empty() && value.trim() == *value)
        .filter(|value| !value.chars().any(char::is_control))
        .with_context(|| format!("Release evidence requires nonempty {name}"))
}

fn digest<'a>(object: &'a Value, name: &str) -> Result<&'a str> {
    let value = field(object, name)?;
    ensure!(
        value.len() == 64
            && value
                .bytes()
                .all(|byte| matches!(byte, b'0'..=b'9' | b'a'..=b'f'))
            && value.bytes().any(|byte| byte != b'0'),
        "Release evidence requires a nonzero lowercase SHA-256 in {name}"
    );
    Ok(value)
}

fn run_url(object: &Value) -> Result<&str> {
    let url = field(object, "ci_run_url")?;
    let path = url
        .strip_prefix(RUN_ORIGIN)
        .context("Invalid release evidence CI origin")?;
    let positive_decimal = |part: &str| {
        !part.is_empty() && !part.starts_with('0') && part.bytes().all(|byte| byte.is_ascii_digit())
    };
    let mut parts = path.split('/');
    let run = parts.next().context("Missing release evidence CI run ID")?;
    ensure!(positive_decimal(run), "Invalid release evidence CI run ID");
    match (parts.next(), parts.next(), parts.next()) {
        (None, None, None) => (),
        (Some("job" | "artifacts"), Some(id), None) if positive_decimal(id) => (),
        _ => bail!("Invalid release evidence CI reference"),
    }
    Ok(url)
}

fn observed_proof<'a>(variant: &'a str, row: &'a Value) -> Result<EvidenceKey<'a>> {
    Ok((
        digest(row, "artifact_sha256")?,
        run_url(row)?,
        variant,
        field(row, "outcome")?,
    ))
}

fn read_case(row: &Value) -> Result<(CaseKey<'_>, Case<'_>)> {
    let mut key = [""; CASE_FIELDS.len()];
    for (index, field_name) in CASE_FIELDS.iter().enumerate() {
        key[index] = field(&row["key"], field_name)?;
    }
    let case = Case {
        input_sha256: digest(&row["key"], "input_sha256")?,
        row,
    };
    Ok((key, case))
}

fn cases(document: &Value) -> Result<BTreeMap<CaseKey<'_>, Case<'_>>> {
    ensure!(
        document["schema_version"].as_u64() == Some(1),
        "Unsupported release evidence schema"
    );
    let rows = document["cases"]
        .as_array()
        .filter(|rows| !rows.is_empty())
        .context("Release evidence requires at least one case")?;
    let mut cases = BTreeMap::new();
    for row in rows {
        let (key, case) = read_case(row)?;
        ensure!(
            cases.insert(key, case).is_none(),
            "Duplicate release evidence case: {}",
            key.join("/")
        );
    }
    Ok(cases)
}

fn tracked_index(rows: &[Value]) -> Result<BTreeMap<&str, &Value>> {
    let mut index = BTreeMap::new();
    for row in rows {
        let subject = field(row, "subject_id")?;
        field(row, "subject_kind")?;
        ensure!(
            index.insert(subject, row).is_none(),
            "Duplicate tracked completion subject: {subject}"
        );
    }
    ensure!(!index.is_empty(), "Tracked release subject list is empty");
    Ok(index)
}

fn completion_index<'a>(
    tracked: &BTreeMap<&str, &Value>,
    qualification: &'a Value,
) -> Result<BTreeMap<&'a str, Completion<'a>>> {
    ensure!(
        qualification["schema_version"].as_u64() == Some(1),
        "Unsupported release qualification ledger schema"
    );
    let rows = qualification["records"]
        .as_array()
        .context("Release qualification ledger requires records")?;
    let mut index = BTreeMap::new();
    for row in rows {
        let subject = field(row, "subject_id")?;
        let declared = tracked
            .get(subject)
            .with_context(|| format!("Qualification contains an untracked subject: {subject}"))?;
        ensure!(
            field(row, "subject_kind")? == field(declared, "subject_kind")?,
            "Qualification changed a tracked subject kind: {subject}"
        );
        let status = field(row, "status")?;
        if let Some(required) = declared["required_qualification_status"].as_str() {
            ensure!(
                status == required,
                "Qualification does not match the required source status for {subject}"
            );
        }
        let unavailable = match status {
            "qualified" => false,
            "unavailable" => true,
            _ => bail!("Completion record is pending: {subject}"),
        };
        let entries = row["evidence"]
            .as_array()
            .filter(|entries| !entries.is_empty())
            .with_context(|| format!("Completion record has no actual evidence: {subject}"))?;
        let evidence = entries
            .iter()
            .map(|entry| {
                Ok((
                    digest(entry, "artifact_sha256")?,
                    run_url(entry)?,
                    field(entry, "asserted_domain")?,
                    field(entry, "observed_outcome")?,
                ))
            })
            .collect::<Result<BTreeSet<_>>>()?;
        ensure!(
            evidence.len() == entries.len(),
            "Completion record repeats the same case evidence: {subject}"
        );
        ensure!(
            index
                .insert(
                    subject,
                    Completion {
                        unavailable,
                        evidence,
                    },
                )
                .is_none(),
            "Duplicate completion record: {subject}"
        );
    }
    for subject in tracked.keys() {
        ensure!(
            index.contains_key(subject),
            "Tracked subject is absent from the qualification ledger: {subject}"
        );
    }
    Ok(index)
}

fn boundary(disposition: &Value) -> Result<(&str, &str)> {
    let category = field(disposition, "category")?;
    ensure!(
        matches!(
            category,
            "unsupported_semantics" | "optional_component_unavailable" | "out_of_scope_target"
        ),
        "Release evidence requires a permitted unavailability category"
    );
    Ok((category, field(disposition, "boundary")?))
}

fn verify_outcome(
    required: &Value,
    observed: &Value,
    policy: &Value,
    unavailable: bool,
) -> Result<()> {
    let outcome = field(required, "required_outcome")?;
    ensure!(
        field(observed, "status")? == "pass" && field(observed, "outcome")? == outcome,
        "Required outcome was not observed"
    );
    match outcome {
        "pass" => ensure!(
            !unavailable
                && required.get("unavailability").is_none()
                && observed.get("unavailability").is_none(),
            "A working feature cannot use an unavailability disposition"
        ),
        "documented_unavailable" => {
            let expected = boundary(&required["unavailability"])?;
            ensure!(
                expected == boundary(&observed["unavailability"])?,
                "Observed unavailability differs from its required boundary"
            );
            let allowed = policy["permitted_unavailability"]
                .as_array()
                .context("Tracked subject has no permitted unavailability")?
                .iter()
                .map(boundary)
                .collect::<Result<BTreeSet<_>>>()?;
            ensure!(
                allowed.contains(&expected),
                "Required unavailability exceeds the tracked scope"
            );
        }
        _ => bail!("Unsupported required outcome"),
    }
    Ok(())
}

fn validate_case_pair<'a>(
    key: CaseKey<'a>,
    expected: &Case<'_>,
    actual: &Case<'a>,
    policy: &Value,
    unavailable: bool,
) -> Result<EvidenceKey<'a>> {
    ensure!(
        actual.input_sha256 == expected.input_sha256,
        "Stale release evidence input: {}",
        key.join("/")
    );
    ensure!(
        actual.row.get("source_obligations") == expected.row.get("source_obligations"),
        "Observed release evidence did not retain the exact source obligations: {}",
        key.join("/")
    );
    verify_outcome(expected.row, actual.row, policy, unavailable)
        .with_context(|| format!("Unqualified release evidence case: {}", key.join("/")))?;
    let proof = observed_proof(key[1], actual.row)?;
    field(actual.row, "runner_version")?;
    field(actual.row, "evidence_location")?;
    ensure!(
        actual.row["assertions"].as_array().is_some_and(|list| {
            !list.is_empty()
                && list.iter().all(|item| {
                    item.as_str().is_some_and(|text| {
                        !text.trim().is_empty() && !text.chars().any(char::is_control)
                    })
                })
        }),
        "Release evidence requires retained assertions: {}",
        key.join("/")
    );
    Ok(proof)
}

fn validate_documents(
    required: &Value,
    observed: &Value,
    tracked: &[Value],
    qualification: &Value,
) -> Result<()> {
    let candidate = digest(required, "candidate_sha256")?;
    ensure!(
        candidate == digest(observed, "candidate_sha256")?
            && candidate == digest(qualification, "candidate_sha256")?,
        "Required, observed and qualification evidence identify different release candidates"
    );
    let tracked = tracked_index(tracked)?;
    let completion = completion_index(&tracked, qualification)?;
    let required = cases(required)?;
    let mut observed = cases(observed)?;
    let mut used_evidence = BTreeMap::<&str, BTreeSet<EvidenceKey<'_>>>::new();
    for (key, expected) in required {
        let subject = key[0];
        let recorded = completion
            .get(subject)
            .with_context(|| format!("No completion record for required subject: {subject}"))?;
        let actual = observed
            .remove(&key)
            .with_context(|| format!("Missing release evidence case: {}", key.join("/")))?;
        let proof = validate_case_pair(
            key,
            &expected,
            &actual,
            tracked[subject],
            recorded.unavailable,
        )?;
        ensure!(
            recorded.evidence.contains(&proof),
            "The exact observed case proof is absent from the completion record: {subject}"
        );
        used_evidence.entry(subject).or_default().insert(proof);
    }
    ensure!(
        observed.is_empty(),
        "Unexpected observed release evidence case"
    );
    for (subject, recorded) in completion {
        let used = used_evidence.get(subject).with_context(|| {
            format!("Completion record is absent from required release evidence: {subject}")
        })?;
        ensure!(
            used == &recorded.evidence,
            "Completion record contains evidence outside the verified required cases: {subject}"
        );
        let working = used.iter().any(|&(_, _, _, outcome)| outcome == "pass");
        ensure!(
            recorded.unavailable != working,
            "Completion status differs from the verified outcomes: {subject}"
        );
    }
    Ok(())
}
