//! Prepare a complete owner plan from independently authenticated candidate inputs.

use super::preparation::{
    ManifestPins, PreparationIdentity, PreparedFamily, authenticate_preparation,
    component_profile_sha256,
};
use super::{
    MIB, REPOSITORY, decimal, digest, env_hash, fields, lifecycle, one, read_file, sha256, text,
};
use anyhow::{Context, Result, ensure};
use nw_domain::commands::decode_json;
use serde_json::{Value, json};
use std::{
    collections::{BTreeMap, BTreeSet},
    env, fs,
    io::ErrorKind,
    path::{Path, PathBuf},
};

const CASE_POLICY: &[u8] = include_bytes!("../../../ci/qualification/owner-gpu-cases.json");
const WORKFLOW: &str =
    "KiaroSama/Numera-Wiz/.github/workflows/owner-plan-preparation.yml@refs/heads/main";
const SCOPE: &str = "owner_gpu_product_qualification";
const PREPARATION_SCOPE: &str = "owner_gpu_product_qualification_preparation";
const PLAN_FILE: &str = "owner-qualification-plan.json";
const CASE_COUNT: usize = 21;
const CONTENDER_CASE: &str = "application_gpu_concurrency_and_cancel";
const IDENTITIES: &[&str] = &[
    "application_sha256",
    "device_policy_sha256",
    "fixture_manifest_sha256",
    "harness_sha256",
    "profile_sha256",
    "settings_sha256",
];

struct Inventory {
    missing: Vec<String>,
    complete_cases: Option<Vec<Value>>,
}

fn inspect_inventory(policy: &Value, document: &Value) -> Result<Inventory> {
    let required = policy["cases"].as_array().context("Required owner cases")?;
    ensure!(
        policy["schema_version"] == 1 && policy["scope"] == SCOPE && required.len() == CASE_COUNT,
        "Incorrect source-owned owner qualification policy"
    );
    let mut canonical = BTreeMap::new();
    for row in required {
        let id = text(row, "id", 96)?;
        ensure!(
            row["required"] == true
                && row["suite"] == "owner-gpu-qualification"
                && row["platform"] == "windows-x64"
                && row["scope"] == "packaged_application"
                && canonical.insert(id, row).is_none(),
            "Invalid or repeated source-owned owner case {id}"
        );
        text(row, "surface", 48)?;
        text(row, "backend", 48)?;
    }

    let preparation = &document["product_plan_preparation"];
    ensure!(
        document["release_qualified"] == false
            && preparation["schema_version"] == crate::owner_case_inputs::COMPACT_PRODUCT_SUMMARY
            && preparation["scope"] == PREPARATION_SCOPE
            && preparation["case_scope"] == "packaged_application"
            && preparation["case_status"] == "owner_run_pending"
            && preparation["case_policy_sha256"] == sha256(CASE_POLICY),
        "Expected the exact pending owner case preparation format"
    );
    let mut inputs = BTreeMap::new();
    let prepared = preparation["prepared_cases"]
        .as_array()
        .context("Prepared owner cases")?;
    for row in prepared {
        fields(row, &["id", "input_sha256"])?;
        let id = text(row, "id", 96)?;
        ensure!(
            canonical.contains_key(id) && inputs.insert(id, digest(row, "input_sha256")?).is_none(),
            "Unknown or repeated prepared owner case {id}"
        );
    }
    let missing = canonical
        .keys()
        .copied()
        .filter(|id| !inputs.contains_key(id))
        .collect::<BTreeSet<_>>();
    let reported = document["unresolved_product_input_ids"]
        .as_array()
        .context("Reported missing owner cases")?;
    let reported_set = reported
        .iter()
        .map(|id| id.as_str().context("Invalid missing case ID"))
        .collect::<Result<BTreeSet<_>>>()?;
    ensure!(
        reported_set.len() == reported.len() && reported_set == missing,
        "The reported missing owner cases differ from the authenticated inputs"
    );
    let complete_cases = missing.is_empty().then(|| {
        required.iter().map(|case| {
            let id = case["id"].as_str().expect("Verified source-owned case ID");
            json!({
                "id":id, "required":case["required"], "suite":case["suite"],
                "platform":case["platform"], "surface":case["surface"], "backend":case["backend"],
                "scope":case["scope"], "input_sha256":inputs[id],
            })
        }).collect()
    });
    Ok(Inventory {
        missing: missing.into_iter().map(str::to_owned).collect(),
        complete_cases,
    })
}

fn verify_qualification_inputs(work: &Path, family: &PreparedFamily) -> Result<()> {
    let target = &family.candidate["owner_target"];
    let profile = digest(target, "profile_sha256")?;
    let component = &family.package["component"];
    ensure!(
        component_profile_sha256(component)? == profile,
        "The actual portable component profile differs"
    );

    let identities = &family.case_inputs["product_plan_preparation"]["identities"];
    fields(identities, IDENTITIES)?;
    for name in IDENTITIES {
        digest(identities, name)?;
    }
    ensure!(
        family.case_inputs["candidate_sha256"] == family.candidate_sha
            && identities["application_sha256"] == target["application_sha256"]
            && identities["profile_sha256"] == target["profile_sha256"]
            && identities["harness_sha256"] == family.bundle["harness_sha256"]
            && identities["fixture_manifest_sha256"] == family.bundle["decode_fixtures_sha256"]
            && identities["device_policy_sha256"] == family.bundle["device_policy_sha256"],
        "The prepared owner plan identities differ from authenticated bytes"
    );
    if let Some(caption) = family
        .fixtures
        .get(crate::owner_case_inputs::caption_parity::CORPUS_FIELD)
    {
        for (path, key) in [
            ("bin/ffmpeg.exe", "ffmpeg_sha256"),
            ("bin/ffprobe.exe", "ffprobe_sha256"),
            ("fonts/DejaVuSans.ttf", "font_sha256"),
        ] {
            let expected = one(&component["files"], "path", path)?;
            ensure!(
                digest(caption, key)? == digest(expected, "sha256")?,
                "Caption preparation did not measure the authenticated package component {path}"
            );
        }
    }
    // authenticate_preparation already rebuilt all case recipes and their settings hash.
    if family.case_inputs["product_plan_preparation"]["prepared_cases"]
        .as_array()
        .context("Prepared owner cases")?
        .iter()
        .any(|row| row["id"] == CONTENDER_CASE)
    {
        let ffmpeg = one(&component["files"], "path", "bin/ffmpeg.exe")?;
        let ffprobe = one(&component["files"], "path", "bin/ffprobe.exe")?;
        let owner = json!({
            "source_sha":family.candidate["source_sha"], "candidate_sha256":family.candidate_sha,
            "application_sha256":target["application_sha256"], "profile_sha256":profile,
        });
        let (manifest, _) = lifecycle::contender(
            work,
            &owner,
            &json!(digest(ffmpeg, "sha256")?),
            &json!(digest(ffprobe, "sha256")?),
        )?;
        ensure!(
            manifest == digest(&family.bundle, "application_fixtures_sha256")?,
            "The contender manifest differs from the authenticated bundle"
        );
    }
    Ok(())
}

fn require_absent(path: &Path) -> Result<()> {
    match fs::symlink_metadata(path) {
        Ok(_) => anyhow::bail!("The owner qualification plan path already exists"),
        Err(error) if error.kind() == ErrorKind::NotFound => Ok(()),
        Err(error) => Err(error.into()),
    }
}

pub(crate) fn prepare_qualification_plan() -> Result<()> {
    ensure!(
        env::var("GITHUB_ACTIONS").as_deref() == Ok("true")
            && env::var("GITHUB_REPOSITORY").as_deref() == Ok(REPOSITORY)
            && env::var("GITHUB_REF").as_deref() == Ok("refs/heads/main")
            && env::var("GITHUB_EVENT_NAME").as_deref() == Ok("workflow_dispatch")
            && env::var("GITHUB_WORKFLOW_REF").as_deref() == Ok(WORKFLOW)
            && env::var("GITHUB_ACTOR").as_deref() == Ok("KiaroSama")
            && env::var("GITHUB_TRIGGERING_ACTOR").as_deref() == Ok("KiaroSama"),
        "The owner qualification plan belongs to the protected exact-main owner-plan workflow"
    );
    let mut args = env::args_os().skip(2);
    let work = PathBuf::from(
        args.next()
            .context("Missing owner plan staging directory")?,
    );
    ensure!(
        args.next().is_none(),
        "Expected one owner plan staging directory"
    );
    let destination = work.join(PLAN_FILE);
    require_absent(&destination)?;

    let family = authenticate_preparation(
        &work,
        &PreparationIdentity {
            source: &env_hash("GITHUB_SHA", 40)?,
            candidate_run: &decimal("CANDIDATE_RUN_ID")?,
            candidate_artifact: &decimal("CANDIDATE_MANIFEST_ARTIFACT_ID")?,
            bundle_run: &decimal("BUNDLE_RUN_ID")?,
            bundle_attempt: decimal("BUNDLE_RUN_ATTEMPT")?.parse()?,
            package_profile_sha256: &env_hash("CANDIDATE_PROFILE_SHA256", 64)?,
        },
        Some(ManifestPins {
            candidate: &env_hash("CANDIDATE_MANIFEST_SHA256", 64)?,
            bundle: &env_hash("PREFLIGHT_BUNDLE_MANIFEST_SHA256", 64)?,
        }),
    )?;
    verify_qualification_inputs(&work, &family)?;
    let policy = decode_json(CASE_POLICY)?;
    let root = Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .context("Workspace root")?;
    let mandate = read_file(
        &root.join("docs/research-pack/Numera-Wiz-Implementation-Mandate-EN.md"),
        4 * MIB,
    )?;
    ensure!(
        digest(&policy, "mandate_sha256")? == sha256(&mandate),
        "The case policy differs from the pinned mandate"
    );
    let inventory = inspect_inventory(&policy, &family.case_inputs)?;
    let plan_written = if let Some(cases) = inventory.complete_cases {
        let plan = json!({
            "schema_version":1, "candidate_sha256":family.candidate_sha, "scope":SCOPE,
            "identities":family.case_inputs["product_plan_preparation"]["identities"], "cases":cases,
        });
        nw_platform::security::write_private(&destination, &serde_json::to_vec(&plan)?, false)?;
        true
    } else {
        false
    };
    println!(
        "{}",
        json!({
            "schema_version":1, "scope":PREPARATION_SCOPE, "candidate_sha256":family.candidate_sha,
            "prepared_case_count":CASE_COUNT - inventory.missing.len(),
            "missing_case_ids":inventory.missing, "plan_written":plan_written,
        })
    );
    Ok(())
}

pub(super) fn self_check() -> Result<()> {
    let component = json!({"z":[{"z":1,"a":"فارسی\n‽"}],"a":2});
    ensure!(
        component_profile_sha256(&component)?
            == "c08c4765fb3d70a50aaf4860d470e0232ed1b6ff54cffde792178efc3a06ca48"
            && component_profile_sha256(&json!([])).is_err(),
        "The component fingerprint differs from the protected jq profile"
    );
    // These are inventory controls only. Fixture and recipe bytes are checked by the preflight self-checks.
    let missing = [
        "application_auto_gpu_to_cpu",
        "application_auto_prefers_qualified_gpu",
        "application_cpu_subtitles_nvenc_parity",
        "application_gpu_failure_policy",
        "application_gpu_filter_render",
        "application_gpu_reconfiguration_retention",
        "application_gpu_resources",
    ];
    let policy = decode_json(CASE_POLICY)?;
    let prepared = policy["cases"]
        .as_array()
        .context("Required owner cases")?
        .iter()
        .filter_map(|row| row["id"].as_str())
        .filter(|id| !missing.contains(id))
        .map(|id| json!({"id":id, "input_sha256":sha256(id.as_bytes())}))
        .collect::<Vec<_>>();
    ensure!(
        prepared.len() == 14,
        "The current preparation control must contain 14 cases"
    );
    let document = json!({
        "release_qualified":false, "unresolved_product_input_ids":missing,
        "product_plan_preparation":{
            "schema_version":crate::owner_case_inputs::COMPACT_PRODUCT_SUMMARY,
            "scope":PREPARATION_SCOPE, "case_scope":"packaged_application", "case_status":"owner_run_pending",
            "case_policy_sha256":sha256(CASE_POLICY), "prepared_cases":prepared,
        },
    });
    let status = inspect_inventory(&policy, &document)?;
    ensure!(
        status.complete_cases.is_none() && status.missing.iter().map(String::as_str).eq(missing),
        "The current 14-case preparation cannot yield a final plan"
    );
    for (pointer, replacement) in [
        (
            "/product_plan_preparation/prepared_cases/1",
            prepared[0].clone(),
        ),
        (
            "/product_plan_preparation/prepared_cases/1/id",
            json!("unreviewed_case"),
        ),
        (
            "/product_plan_preparation/prepared_cases/1/input_sha256",
            json!("0".repeat(64)),
        ),
        (
            "/product_plan_preparation/case_status",
            json!("supported_and_passed"),
        ),
        ("/unresolved_product_input_ids", json!([])),
    ] {
        let mut modified = document.clone();
        *modified
            .pointer_mut(pointer)
            .context("Missing case inventory control")? = replacement;
        ensure!(
            inspect_inventory(&policy, &modified).is_err(),
            "Changed preparation must be refused: {pointer}"
        );
    }

    let canonical = policy["cases"].as_array().context("Required owner cases")?;
    let submitted = canonical
        .iter()
        .map(|row| {
            let id = text(row, "id", 96)?;
            Ok(json!({"id":id, "input_sha256":sha256(id.as_bytes())}))
        })
        .collect::<Result<Vec<_>>>()?;
    let mut complete = document;
    complete["product_plan_preparation"]["prepared_cases"] = json!(submitted);
    complete["unresolved_product_input_ids"] = json!([]);
    let inspected = inspect_inventory(&policy, &complete)?;
    let cases = inspected
        .complete_cases
        .context("Complete case inventory did not yield the canonical plan")?;
    ensure!(
        inspected.missing.is_empty()
            && cases.len() == CASE_COUNT
            && cases.iter().zip(canonical).all(|(actual, expected)| {
                let id = actual["id"].as_str().unwrap_or_default();
                [
                    "id", "required", "suite", "platform", "surface", "backend", "scope",
                ]
                .into_iter()
                .all(|field| actual[field] == expected[field])
                    && actual["input_sha256"] == sha256(id.as_bytes())
                    && actual.get("source_obligations").is_none()
            }),
        "Complete case inventory did not preserve the canonical plan axes and inputs"
    );
    Ok(())
}
