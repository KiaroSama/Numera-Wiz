//! Independently derive release coverage from the pinned revision 7 source contracts.
use anyhow::{Context, Result, ensure};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    path::Path,
};

mod checks;
pub(crate) mod coverage;

const ANNEX_A: (&str, &str) = (
    "handoff/12-annex-a-complete-ffmwiz-behavior.md",
    "86712f36140999edf618aed313c8d8f8d151cea2abfa6ed0667a7be9febcaffa",
);
const EFFECTS: (&str, &str) = (
    "research_v7/donor-effects-coverage-v7.csv",
    "b7553895b2d715ad3beae6bc2f694257f1b94cbb97da0a33df4b29a04060360c",
);
const COMMANDS: (&str, &str) = (
    "research_v7/donor-commands-coverage-v7.csv",
    "8a232aec464c54a78e9a1aca4a68122b701e8ed798d3a6dc81dc67846483e44e",
);
const MUXCLS: (&str, &str) = (
    "research_v7/muxcls-coverage.csv",
    "ccca66b4dd3cf9b8621621330c148d516ced4d5b5f241b6aa91da9762783e118",
);
const SCENARIOS: (&str, &str) = (
    "research_v7/acceptance-scenario-index.csv",
    "a9c2df8b041f1c774b7ff502fe0be8d3ea11fafea68b148e50422466dfe4d632",
);
const SOURCES: [(&str, &str); 5] = [ANNEX_A, EFFECTS, COMMANDS, MUXCLS, SCENARIOS];
const SURFACES: &[&str] = &["native-gui", "browser-gui", "cli", "stdio-mcp", "http-mcp"];
const DESKTOP_TARGETS: &[&str] = &["linux-x64", "linux-arm64", "windows-x64", "windows-arm64"];

#[derive(Clone)]
enum EffectOutcome {
    Pass,
    Unavailable(String),
}

#[derive(Clone)]
enum RequiredSourceProof {
    CommandBindings(Vec<String>),
    CleanupParity,
}

impl RequiredSourceProof {
    fn describe(&self) -> Value {
        match self {
            Self::CommandBindings(bindings) => json!({
                "kind":"observed_command_bindings", "canonical_assignments":bindings,
            }),
            Self::CleanupParity => json!({
                "kind":"observed_cleanup_surface_parity",
                "matching":["normalized_intent","immutable_source_snapshot","immutable_target_snapshot",
                    "equivalent_principals_and_grants","normalized_semantic_plan"],
                "plan_checks":["selectors_and_defaults","stream_maps","warnings","command_inspection","events","expected_outcomes"],
                "direct_http_ports":["default","nondefault"],
                "machine_modes_headless":true,
                "compare_generated_plan_or_job_ids":false,
                "verify_same_scope_retry_receipt":true,
                "verify_reconnect_and_cancellation_continuity":true,
            }),
        }
    }

    fn missing_observation(&self) -> &'static str {
        match self {
            Self::CommandBindings(_) => "authenticated command-parameter execution",
            Self::CleanupParity => {
                "authenticated normalized cleanup parity across all surfaces and both HTTP ports"
            }
        }
    }
}

#[derive(Clone)]
struct Obligation {
    subjects: Vec<String>,
    variant: String,
    surfaces: &'static [&'static str],
    platforms: &'static [&'static str],
    effect_outcome: Option<EffectOutcome>,
    command_parameters: Option<String>,
    required_proof: Option<RequiredSourceProof>,
}

impl Obligation {
    fn route(subject: &str, variant: &str) -> Self {
        Self {
            subjects: vec![subject.to_owned()],
            variant: variant.to_owned(),
            surfaces: &[],
            platforms: &[],
            effect_outcome: None,
            command_parameters: None,
            required_proof: None,
        }
    }

    fn must_assert_unavailable(&self) -> bool {
        matches!(
            self.effect_outcome.as_ref(),
            Some(EffectOutcome::Unavailable(_))
        )
    }
}

type Scope = BTreeMap<String, Obligation>;

fn read_pinned(pack: &Path, (relative, expected): (&str, &str)) -> Result<String> {
    let data = fs::read(pack.join(relative)).with_context(|| format!("Read {relative}"))?;
    ensure!(
        hex::encode(Sha256::digest(&data)) == expected,
        "Revision 7 source digest changed: {relative}"
    );
    String::from_utf8(data).with_context(|| format!("Invalid UTF-8 in {relative}"))
}

fn append(scope: &mut Scope, id: String, rule: Obligation) -> Result<()> {
    ensure!(
        !rule.subjects.is_empty() && !rule.variant.is_empty(),
        "Incomplete source route: {id}"
    );
    ensure!(
        scope.insert(id.clone(), rule).is_none(),
        "Duplicate revision 7 obligation: {id}"
    );
    Ok(())
}

fn split(value: &str) -> impl Iterator<Item = &str> {
    value
        .split(';')
        .map(str::trim)
        .filter(|item| !item.is_empty())
}

fn csv_rows(text: &str) -> Result<Vec<Vec<String>>> {
    let mut lines = Vec::new();
    let mut row = Vec::new();
    let mut field = String::new();
    let mut input = text.chars().peekable();
    let (mut quoted, mut closed) = (false, false);
    while let Some(character) = input.next() {
        if quoted {
            if character != '"' {
                field.push(character);
            } else if input.next_if_eq(&'"').is_some() {
                field.push('"');
            } else {
                quoted = false;
                closed = true;
            }
            continue;
        }
        match character {
            '"' if field.is_empty() && !closed => quoted = true,
            '\r' if input.peek() == Some(&'\n') => (),
            ',' | '\n' => {
                row.push(std::mem::take(&mut field));
                if character == '\n' {
                    lines.push(std::mem::take(&mut row));
                }
                closed = false;
            }
            '"' => anyhow::bail!("Invalid quote in a pinned CSV row"),
            character => {
                ensure!(!closed, "Unexpected data after a quoted CSV field");
                field.push(character);
            }
        }
    }
    ensure!(!quoted, "Pinned CSV ends inside a quoted field");
    if !row.is_empty() || !field.is_empty() || closed {
        row.push(field);
        lines.push(row);
    }
    Ok(lines)
}

fn visit_csv<const N: usize>(
    text: &str,
    columns: [&str; N],
    rows_expected: usize,
    mut row: impl FnMut([&str; N]) -> Result<()>,
) -> Result<()> {
    let rows = csv_rows(text)?;
    ensure!(
        rows.len() == rows_expected + 1,
        "Pinned CSV row count changed"
    );
    let headers = &rows[0];
    let mut indices = [0; N];
    for (slot, field) in indices.iter_mut().zip(columns) {
        *slot = headers
            .iter()
            .position(|item| item == field)
            .with_context(|| format!("Pinned CSV is missing {field}"))?;
    }
    for source in &rows[1..] {
        ensure!(
            headers.len() == source.len(),
            "Pinned CSV row width changed"
        );
        row(indices.map(|slot| source[slot].as_str()))?;
    }
    Ok(())
}

fn annex_a(scope: &mut Scope, text: &str) -> Result<()> {
    let (profile, rest) = text
        .split_once("#### All forty distributed configuration keys")
        .context("Missing FFmWiz configuration table")?;
    ensure!(!profile.is_empty(), "Missing FFmWiz context");
    let (config, _) = rest
        .split_once("#### Runtime defaults that are not configuration keys")
        .context("Missing FFmWiz configuration table end")?;
    let keys = config
        .lines()
        .filter_map(|line| line.strip_prefix("| `"))
        .filter_map(|line| line.split_once("`, ").map(|(key, _)| key));
    let mut key_count = 0;
    for key in keys {
        append(
            scope,
            format!("A:config:{key}"),
            Obligation::route("F02", "F02-A"),
        )?;
        key_count += 1;
    }
    ensure!(
        key_count == 40,
        "FFmWiz key inventory must include every source key"
    );

    let (workflow, rest) = text
        .split_once("### Mandatory migration corrections")
        .context("Missing FFmWiz migration corrections")?;
    let mut acceptance_count = 0;
    for (index, _) in workflow.match_indices("**F") {
        let Some(case) = workflow.get(index + 2..index + 7) else {
            continue;
        };
        let [b'F', a, b, b'-', suffix] = case.as_bytes() else {
            continue;
        };
        let tail = &workflow[index + 7..];
        if a.is_ascii_digit()
            && b.is_ascii_digit()
            && suffix.is_ascii_uppercase()
            && (tail.starts_with("**") || tail.starts_with(":**"))
        {
            append(
                scope,
                format!("A:{case}"),
                Obligation::route(&case[..3], case),
            )?;
            acceptance_count += 1;
        }
    }
    ensure!(
        acceptance_count == 73,
        "FFmWiz acceptance inventory changed"
    );

    let correction_ids = rest
        .lines()
        .filter_map(|line| line.strip_prefix("| D"))
        .filter_map(|line| line.split_once(" |").map(|(id, _)| id));
    let mut correction_count = 0;
    for id in correction_ids {
        ensure!(
            id.len() == 2 && id.bytes().all(|byte| byte.is_ascii_digit()),
            "Invalid FFmWiz migration correction ID"
        );
        let case = format!("D{id}");
        append(
            scope,
            format!("A:correction:{case}"),
            Obligation::route("WP07", &case),
        )?;
        correction_count += 1;
    }
    ensure!(
        correction_count == 22,
        "FFmWiz migration correction inventory changed"
    );
    Ok(())
}

fn load(root: &Path) -> Result<Scope> {
    let pack = root.join("docs/research-pack");
    let mut scope = BTreeMap::new();
    annex_a(&mut scope, &read_pinned(&pack, ANNEX_A)?)?;
    visit_csv(
        &read_pinned(&pack, EFFECTS)?,
        [
            "source_donor",
            "source_id",
            "canonical_capability_id",
            "additional_conditional_target_ids",
            "design_disposition",
            "target_semantics",
        ],
        610,
        |[donor, source, primary, conditional, disposition, semantics]| {
            let outcome = if disposition == "unsupported" {
                ensure!(
                    !semantics.is_empty()
                        && semantics.trim() == semantics
                        && !semantics.chars().any(char::is_control),
                    "Invalid pinned unavailable effect boundary: {donor}/{source}"
                );
                EffectOutcome::Unavailable(semantics.into())
            } else {
                EffectOutcome::Pass
            };
            for canonical in std::iter::once(primary).chain(split(conditional)) {
                let mut rule = Obligation::route(canonical, canonical);
                rule.surfaces = SURFACES;
                rule.effect_outcome = Some(outcome.clone());
                append(&mut scope, format!("B:{donor}:{source}:{canonical}"), rule)?;
            }
            Ok(())
        },
    )?;
    visit_csv(
        &read_pinned(&pack, COMMANDS)?,
        [
            "source_donor",
            "source_id",
            "domain_id",
            "target_operation_id",
            "canonical_parameters",
            "surface_contract",
        ],
        942,
        |[donor, source, domain, targets, parameters, surface]| {
            let variant = split(targets).collect::<Vec<_>>().join(";");
            let mut rule = Obligation::route(domain, &variant);
            rule.command_parameters = Some(parameters.into());
            let assignments = split(parameters)
                .filter(|parameter| parameter.contains('='))
                .map(str::to_owned)
                .collect::<Vec<_>>();
            if !assignments.is_empty() {
                rule.required_proof = Some(RequiredSourceProof::CommandBindings(assignments));
            }
            rule.surfaces = if surface.starts_with("P:") || surface.starts_with("S:") {
                SURFACES
            } else {
                ensure!(
                    surface.starts_with("Internal clock/consumed"),
                    "Unknown source command surface contract"
                );
                &["internal"]
            };
            append(
                &mut scope,
                format!("C:{}:{source}", donor.to_ascii_lowercase()),
                rule,
            )
        },
    )?;
    visit_csv(
        &read_pinned(&pack, MUXCLS)?,
        ["coverage_id", "acceptance_journeys"],
        52,
        |[id, journeys]| {
            for journey in split(journeys) {
                let mut rule = Obligation::route("F08", journey);
                if journey == "MX7-J11" {
                    rule.surfaces = SURFACES;
                    rule.required_proof = Some(RequiredSourceProof::CleanupParity);
                }
                if journey == "MX7-J12" {
                    rule.platforms = DESKTOP_TARGETS;
                }
                append(&mut scope, format!("D:{id}:{journey}"), rule)?;
            }
            Ok(())
        },
    )?;
    visit_csv(
        &read_pinned(&pack, SCENARIOS)?,
        [
            "scenario_id",
            "requirement_ids",
            "ffmwiz_family_ids",
            "command_domain_ids",
            "work_package_ids",
        ],
        63,
        |[id, reqs, workflows, domains, packages]| {
            let subjects = [reqs, workflows, domains, packages]
                .into_iter()
                .flat_map(split)
                .map(str::to_owned)
                .collect::<BTreeSet<_>>();
            let rule = Obligation {
                subjects: subjects.into_iter().collect(),
                ..Obligation::route("", id)
            };
            append(&mut scope, format!("scenario:{id}"), rule)
        },
    )?;
    ensure!(
        scope.len() == 1861,
        "Revision 7 source obligation count changed"
    );
    Ok(scope)
}

fn obligation_report(scope: &Scope) -> Value {
    let pins = SOURCES.into_iter().collect::<BTreeMap<_, _>>();
    let obligations = scope.iter().map(|(id, route)| {
        let mut row = json!({
            "id": id, "eligible_subject_ids": route.subjects, "canonical_variant": route.variant,
            "surfaces": route.surfaces, "platforms": route.platforms,
            "must_assert_unavailable": route.must_assert_unavailable(),
        });
        if let Some(parameters) = &route.command_parameters {
            row["canonical_parameters"] = json!(parameters);
        }
        if let Some(proof) = &route.required_proof {
            row["required_source_proof"] = proof.describe();
        }
        row
    }).collect::<Vec<_>>();
    json!({"schema_version": 1, "revision": "7.0", "source_sha256": pins, "obligations": obligations})
}

pub(super) fn report(root: &Path) -> Result<Value> {
    Ok(obligation_report(&load(root)?))
}

#[derive(Default)]
struct Claims<'a> {
    surfaces: BTreeSet<&'a str>,
    platforms: BTreeSet<&'a str>,
}

fn route_matches(rule: &Obligation, subject: &str, variant: &str) -> bool {
    rule.subjects.iter().any(|allowed| allowed == subject)
        && (variant == rule.variant
            || variant
                .strip_prefix(rule.variant.as_str())
                .is_some_and(|suffix| suffix.starts_with('/') && suffix.len() > 1))
}

#[derive(Default)]
struct EffectSubject<'a> {
    requires_pass: bool,
    boundaries: BTreeSet<&'a str>,
}

fn effect_subjects(scope: &Scope) -> Vec<Value> {
    let mut subjects = BTreeMap::<&str, EffectSubject<'_>>::new();
    for route in scope.values() {
        let Some(outcome) = &route.effect_outcome else {
            continue;
        };
        let subject = subjects.entry(&route.subjects[0]).or_default();
        match outcome {
            EffectOutcome::Pass => subject.requires_pass = true,
            EffectOutcome::Unavailable(boundary) => {
                subject.boundaries.insert(boundary);
            }
        }
    }
    subjects
        .into_iter()
        .map(|(id, subject)| {
            let permitted = subject
                .boundaries
                .into_iter()
                .map(|boundary| json!({"category": "unsupported_semantics", "boundary": boundary}))
                .collect::<Vec<_>>();
            json!({
                "subject_id": id, "subject_kind": "capability", "permitted_unavailability": permitted,
                "required_qualification_status": if subject.requires_pass { "qualified" } else { "unavailable" },
            })
        })
        .collect()
}

struct CaseClaims<'a> {
    surface: &'a str,
    platform: &'a str,
    obligations: BTreeSet<&'a str>,
}

fn case_claims<'a>(scope: &Scope, case: &'a Value) -> Result<Option<CaseClaims<'a>>> {
    let Some(ids) = case.get("source_obligations") else {
        return Ok(None);
    };
    let ids = ids
        .as_array()
        .context("source_obligations must be an array")?;
    let key = &case["key"];
    let subject = super::field(key, "subject_id")?;
    let semantic = super::field(key, "variant")?;
    let surface = super::field(key, "surface")?;
    let platform = super::field(key, "platform")?;
    let mut seen = BTreeSet::new();
    for id in ids {
        let id = id.as_str().context("A source obligation ID must be text")?;
        ensure!(
            seen.insert(id),
            "A case repeats the same source obligation: {id}"
        );
        let rule = scope
            .get(id)
            .with_context(|| format!("Unknown revision 7 source obligation: {id}"))?;
        ensure!(
            route_matches(rule, subject, semantic),
            "Evidence case uses a different canonical route for source obligation: {id}"
        );
        if let Some(proof) = &rule.required_proof {
            anyhow::bail!(
                "Source obligation needs {}. Generic case evidence cannot close {id}",
                proof.missing_observation()
            );
        }
        match &rule.effect_outcome {
            Some(EffectOutcome::Pass) => ensure!(
                case["required_outcome"] == "pass" && case.get("unavailability").is_none(),
                "Source obligation requires a working effect: {id}"
            ),
            Some(EffectOutcome::Unavailable(boundary)) => ensure!(
                case["required_outcome"] == "documented_unavailable"
                    && case["unavailability"]["category"] == "unsupported_semantics"
                    && case["unavailability"]["boundary"] == boundary.as_str(),
                "Source obligation requires its exact documented unavailable boundary: {id}"
            ),
            None => (),
        }
    }
    Ok(Some(CaseClaims {
        surface,
        platform,
        obligations: seen,
    }))
}

pub(super) fn validate_case_claims<'a>(
    root: &Path,
    cases: impl IntoIterator<Item = &'a Value>,
) -> Result<()> {
    let scope = load(root)?;
    for case in cases {
        case_claims(&scope, case)?;
    }
    Ok(())
}

fn verify_claims(scope: &Scope, required: &Value) -> Result<()> {
    let cases = required["cases"]
        .as_array()
        .context("Required evidence cases")?;
    let mut claimed: BTreeMap<&str, Claims<'_>> = BTreeMap::new();
    for case in cases {
        let Some(claims) = case_claims(scope, case)? else {
            continue;
        };
        for id in claims.obligations {
            let item = claimed.entry(id).or_default();
            item.surfaces.insert(claims.surface);
            item.platforms.insert(claims.platform);
        }
    }
    for (id, rule) in scope {
        let item = claimed.get(id.as_str()).with_context(|| {
            format!("Required evidence omits revision 7 source obligation: {id}")
        })?;
        for surface in rule.surfaces {
            ensure!(
                item.surfaces.contains(surface),
                "Required evidence omits {surface} for revision 7 source obligation: {id}"
            );
        }
        for platform in rule.platforms {
            ensure!(
                item.platforms.contains(platform),
                "Required evidence omits {platform} for revision 7 source obligation: {id}"
            );
        }
    }
    Ok(())
}

pub(super) fn validate(root: &Path, required: &Value) -> Result<Vec<Value>> {
    let scope = load(root)?;
    verify_claims(&scope, required)?;
    Ok(effect_subjects(&scope))
}

pub(super) fn self_check(root: &Path) -> Result<()> {
    checks::run(root)?;
    coverage::self_check(root)
}
