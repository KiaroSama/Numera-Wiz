//! Import the fixed owner preflight as authenticated evidence without promotion credit.

use crate::{owner_case_inputs, preflight_contract as policy};
use anyhow::{Context, Result, ensure};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{
    env, fs,
    fs::{File, OpenOptions},
    io::{Read, Write},
    path::{Path, PathBuf},
};
use uuid::Uuid;

mod cpu_reference;
mod desktop_cpu_import;
mod desktop_cpu_observation_cases;
mod lifecycle;
mod nvdec_preparation;
mod observations;
mod packaged_nvdec;
mod report_version;
mod required_rejection;

const MIB: u64 = 1024 * 1024;
const REPOSITORY: &str = "KiaroSama/Numera-Wiz";

fn sha256(bytes: &[u8]) -> String {
    hex::encode(Sha256::digest(bytes))
}

fn read_file(path: &Path, limit: u64) -> Result<Vec<u8>> {
    ensure!(
        fs::symlink_metadata(path)?.is_file(),
        "Expected an ordinary evidence file"
    );
    let mut bytes = Vec::new();
    File::open(path)?.take(limit + 1).read_to_end(&mut bytes)?;
    ensure!(
        !bytes.is_empty() && bytes.len() as u64 <= limit,
        "An evidence file has an invalid byte count"
    );
    Ok(bytes)
}

fn read_json(path: &Path, limit: u64) -> Result<(Value, u64, String)> {
    let bytes = read_file(path, limit)?;
    let document = serde_json::from_slice(&bytes).context("Invalid evidence JSON")?;
    Ok((document, bytes.len() as u64, sha256(&bytes)))
}

fn fields(object: &Value, expected: &[&str]) -> Result<()> {
    ensure!(
        object.as_object().is_some_and(|object| {
            object.len() == expected.len()
                && expected.iter().all(|field| object.contains_key(*field))
        }),
        "Unexpected object fields in the fixed preflight contract"
    );
    Ok(())
}

fn text<'a>(object: &'a Value, field: &str, limit: usize) -> Result<&'a str> {
    object[field]
        .as_str()
        .filter(|text| !text.is_empty() && text.len() <= limit && text.trim() == *text)
        .filter(|text| !text.chars().any(char::is_control))
        .with_context(|| format!("Invalid preflight field {field}"))
}

fn is_hex(value: &str, len: usize) -> bool {
    value.len() == len
        && value
            .bytes()
            .all(|byte| matches!(byte, b'0'..=b'9' | b'a'..=b'f'))
        && value.bytes().any(|byte| byte != b'0')
}

fn digest<'a>(object: &'a Value, field: &str) -> Result<&'a str> {
    let value = text(object, field, 64)?;
    ensure!(is_hex(value, 64), "Invalid preflight SHA-256 in {field}");
    Ok(value)
}

fn decimal(variable: &str) -> Result<String> {
    let value = env::var(variable)?;
    ensure!(
        !value.is_empty()
            && !value.starts_with('0')
            && value.len() <= 20
            && value.bytes().all(|byte| byte.is_ascii_digit()),
        "Invalid GitHub evidence identifier in {variable}"
    );
    Ok(value)
}

fn env_hash(variable: &str, width: usize) -> Result<String> {
    let value = env::var(variable)?;
    ensure!(is_hex(&value, width), "Invalid evidence hash in {variable}");
    Ok(value)
}

struct Origin {
    source: String,
    candidate_run: String,
    candidate_artifact: String,
    bundle_run: String,
    bundle_attempt: u64,
    bundle_artifact: String,
    bundle_archive_sha256: String,
    package_profile_sha256: String,
    receipt_commit: String,
    receipt_sha256: String,
}

impl Origin {
    fn read() -> Result<Self> {
        ensure!(
            env::var("GITHUB_ACTIONS").as_deref() == Ok("true")
                && env::var("GITHUB_REPOSITORY").as_deref() == Ok(REPOSITORY)
                && env::var("GITHUB_REF").as_deref() == Ok("refs/heads/main")
                && env::var("GITHUB_ACTOR").as_deref() == Ok("KiaroSama")
                && env::var("GITHUB_TRIGGERING_ACTOR").as_deref() == Ok("KiaroSama"),
            "Owner preflight must use the protected exact-main import"
        );
        Ok(Self {
            source: env_hash("GITHUB_SHA", 40)?,
            candidate_run: decimal("CANDIDATE_RUN_ID")?,
            candidate_artifact: decimal("CANDIDATE_MANIFEST_ARTIFACT_ID")?,
            bundle_run: decimal("BUNDLE_RUN_ID")?,
            bundle_attempt: decimal("BUNDLE_RUN_ATTEMPT")?.parse()?,
            bundle_artifact: decimal("BUNDLE_ARTIFACT_ID")?,
            bundle_archive_sha256: env_hash("BUNDLE_ARTIFACT_SHA256", 64)?,
            package_profile_sha256: env_hash("CANDIDATE_PROFILE_SHA256", 64)?,
            receipt_commit: env_hash("OWNER_REPORT_COMMIT", 40)?,
            receipt_sha256: env_hash("OWNER_RECEIPT_SHA256", 64)?,
        })
    }
}

fn one<'a>(rows: &'a Value, field: &str, name: &str) -> Result<&'a Value> {
    let rows = rows
        .as_array()
        .filter(|rows| !rows.is_empty() && rows.len() <= 128)
        .context("Invalid verified artifact inventory")?;
    let mut matches = rows.iter().filter(|row| row[field] == name);
    let row = matches
        .next()
        .context("Missing verified artifact identity")?;
    ensure!(
        matches.next().is_none(),
        "Repeated verified artifact identity"
    );
    Ok(row)
}

fn exact_family(work: &Path, origin: &Origin) -> Result<(Value, Value, Option<Uuid>)> {
    let bytes = read_file(&work.join("candidate/candidate-manifest.json"), MIB)?;
    let candidate_sha = sha256(&bytes);
    let candidate_root = work.join("bundle");
    ensure!(
        read_file(&candidate_root.join("candidate-manifest.json"), MIB)? == bytes,
        "The bundle retained a different immutable candidate manifest"
    );
    let candidate: Value = serde_json::from_slice(&bytes)?;
    let target = &candidate["owner_target"];
    ensure!(
        candidate["schema_version"] == 1
            && candidate["source_sha"] == origin.source
            && target["platform"] == "windows-x64",
        "Immutable candidate source or target differs"
    );
    let (bundle, _, bundle_sha) = read_json(
        &candidate_root.join("owner-preflight-manifest.json"),
        16 * 1024,
    )?;
    ensure!(
        bundle["schema_version"] == 1
            && bundle["scope"] == policy::SCOPE
            && bundle["source_sha"] == origin.source
            && bundle["candidate_sha256"] == candidate_sha
            && bundle["candidate_run_id"] == origin.candidate_run
            && bundle["candidate_manifest_artifact_id"] == origin.candidate_artifact
            && bundle["bundle_run_id"] == origin.bundle_run
            && bundle["bundle_run_attempt"] == origin.bundle_attempt,
        "The protected bundle does not identify the selected candidate, run and attempt"
    );
    let harness = digest(&bundle, "harness_sha256")?;
    ensure!(
        sha256(&read_file(
            &candidate_root.join("numera-qualify.exe"),
            32 * MIB
        )?) == harness,
        "The verified preflight harness checksum differs"
    );
    let (source_policy, _, policy_sha) = read_json(
        &candidate_root.join("owner-preflight-policy.json"),
        16 * 1024,
    )?;
    ensure!(
        source_policy == policy::policy() && bundle["device_policy_sha256"] == policy_sha,
        "The bundle policy differs from the checked-out trusted preflight source"
    );

    let release_tag = text(&candidate, "release_tag", 32)?;
    let release = release_tag
        .strip_prefix('v')
        .context("Invalid candidate release tag")?;
    ensure!(
        release.split('.').count() == 3
            && release.split('.').all(|segment| {
                !segment.is_empty() && segment.bytes().all(|byte| byte.is_ascii_digit())
            }),
        "Invalid candidate release version"
    );
    let verification = format!("numera-wiz-{release}-windows-x64-verification.json");
    let package_asset = one(&candidate["assets"], "name", &verification)?;
    let (package, bytes, package_sha) =
        read_json(&candidate_root.join("portable-package.json"), MIB)?;
    ensure!(
        package_asset["bytes"] == bytes
            && package_asset["sha256"] == package_sha
            && package["source"] == origin.source
            && package["target"] == "x86_64-pc-windows-msvc"
            && digest(&package["executable"], "sha256")? == digest(target, "application_sha256")?,
        "The portable package identity differs from the immutable candidate"
    );
    let profile = digest(target, "profile_sha256")?;
    ensure!(
        origin.package_profile_sha256 == profile,
        "The candidate component profile differs"
    );

    let fixtures_root = candidate_root.join("fixtures");
    let (fixtures, _, fixture_sha) =
        read_json(&fixtures_root.join("decode-fixtures.json"), 128 * 1024)?;
    ensure!(
        fixtures["schema_version"] == 1
            && fixtures["candidate_sha256"] == candidate_sha
            && bundle["decode_fixtures_sha256"] == fixture_sha,
        "The fixture corpus does not belong to the immutable candidate"
    );
    observations::validate_fixtures(&fixtures_root, &fixtures)?;
    let case_inputs = owner_case_inputs::authenticate(&candidate_root, &candidate, &bundle)?;

    let reports = work.join("receipt");
    let (receipt, _, receipt_sha) =
        report_version::read(&reports.join("owner-preflight-receipt.json"), 16 * 1024)?;
    let (report, bytes, report_sha) =
        report_version::read(&reports.join("owner-preflight.json"), 256 * 1024)?;
    fields(&receipt["report"], &["name", "bytes", "sha256"])?;
    ensure!(
        receipt_sha == origin.receipt_sha256
            && receipt["scope"] == policy::SCOPE
            && receipt["candidate_sha256"] == candidate_sha
            && receipt["bundle_manifest_sha256"] == bundle_sha
            && receipt["report"]["name"] == "owner-preflight.json"
            && receipt["report"]["bytes"] == bytes
            && receipt["report"]["sha256"] == report_sha,
        "The reviewed receipt or its report bytes differ"
    );
    let invocation = report_version::matched_invocation(&receipt, &report)?;
    ensure!(
        case_inputs
            .get(owner_case_inputs::DESKTOP_CPU_INPUT)
            .is_none()
            || invocation.is_some(),
        "The prepared desktop baseline requires the matching v2 owner invocation"
    );
    ensure!(
        report["scope"] == policy::SCOPE
            && report["candidate_sha256"] == candidate_sha
            && report["bundle_manifest_sha256"] == bundle_sha
            && report["application_sha256"] == target["application_sha256"]
            && report["profile_sha256"] == profile
            && report["harness_sha256"] == harness
            && report["decode_fixtures_sha256"] == fixture_sha
            && report["device_policy_sha256"] == policy_sha,
        "Owner report identity differs from the authenticated candidate and bundle"
    );
    for tool in ["ffmpeg", "ffprobe"] {
        let path = format!("bin/{tool}.exe");
        let file = one(&package["component"]["files"], "path", &path)?;
        let bytes = file["bytes"]
            .as_u64()
            .filter(|bytes| *bytes > 0)
            .context("Missing packaged component size")?;
        let expected_bytes = bytes.to_string();
        fields(&report[tool], &["bytes", "sha256"])?;
        ensure!(
            report[tool]["bytes"].as_str() == Some(expected_bytes.as_str())
                && digest(&report[tool], "sha256")? == digest(file, "sha256")?,
            "Owner report does not bind the exact packaged component"
        );
    }
    let observations = observations::validate_report(&report, &fixtures)?;
    ensure!(
        receipt["all_observed_cases_passed"] == observations["all_observed_cases_passed"],
        "Owner receipt outcome differs from the retained report"
    );
    let observation = json!({
        "schema_version": 1, "scope": policy::SCOPE, "source_sha": origin.source,
        "candidate_sha256": candidate_sha,
        "application_sha256": target["application_sha256"],
        "profile_sha256": profile,
        "harness_sha256": harness,
        "decode_fixtures_sha256": fixture_sha, "device_policy_sha256": policy_sha,
        "owner_case_inputs_sha256":bundle["owner_case_inputs_sha256"],
        "cpu_reference_input_sha256":case_inputs["cpu_reference"]["input_sha256"],
        "supplemental_native_window_input_sha256":case_inputs["supplemental_native_window"]["input_sha256"],
        "device": report["device"], "device_sha256": report["device_sha256"],
        "recorded_epoch_seconds": report["recorded_epoch_seconds"], "elapsed_ms": report["elapsed_ms"],
        "candidate_run_id": origin.candidate_run, "candidate_manifest_artifact_id": origin.candidate_artifact,
        "bundle_run_id": origin.bundle_run, "bundle_run_attempt": origin.bundle_attempt,
        "bundle_artifact_id": origin.bundle_artifact, "bundle_archive_sha256": origin.bundle_archive_sha256,
        "bundle_manifest_sha256": bundle_sha, "receipt_commit": origin.receipt_commit,
        "owner_receipt_sha256": receipt_sha, "owner_report_sha256": report_sha,
        "all_observed_cases_passed": observations["all_observed_cases_passed"],
        "case_status": observations["case_status"], "native_cpu_compute": observations["native_cpu_compute"],
        "application_gpu_pending": policy::GPU_PENDING,
        "release_qualified": false,
    });
    Ok((observation, case_inputs, invocation))
}

pub(crate) fn import() -> Result<()> {
    let mut args = env::args_os().skip(2);
    let work = PathBuf::from(
        args.next()
            .context("Missing owner preflight staging directory")?,
    );
    ensure!(
        args.next().is_none(),
        "Expected one owner preflight staging directory"
    );
    let origin = Origin::read()?;
    let (observation, case_inputs, invocation) = exact_family(&work, &origin)?;
    let lifecycle = lifecycle::optional_import(&work, &origin, &observation)?;
    let required_rejection = required_rejection::optional_import(&work, &origin, &observation)?;
    let cpu_reference =
        cpu_reference::optional_import(&work, &origin, &observation, required_rejection.as_ref())?;
    let nvdec = packaged_nvdec::optional_import(&work, &origin, &observation, &case_inputs)?;
    let desktop_cpu = desktop_cpu_import::optional_import(
        &work,
        &origin,
        &observation,
        invocation,
        required_rejection.as_ref(),
    )?;
    let output = work.join("result");
    fs::create_dir(&output)?;
    write_observation(
        &output.join("owner-preflight-observation.json"),
        &observation,
    )?;
    if let Some(receipt) = lifecycle {
        write_observation(
            &output.join("owner-packaged-lifecycle-receipt.json"),
            &receipt,
        )?;
    }
    if let Some(receipt) = cpu_reference {
        write_observation(
            &output.join("owner-packaged-cpu-reference-receipt.json"),
            &receipt,
        )?;
    }
    if let Some(receipt) = desktop_cpu {
        write_observation(&output.join(desktop_cpu_import::RECEIPT), &receipt)?;
    }
    if let Some(receipt) = nvdec {
        write_observation(&output.join("owner-packaged-nvdec-receipt.json"), &receipt)?;
    }
    if let Some(receipt) = required_rejection {
        write_observation(
            &output.join("owner-packaged-gpu-required-rejection-receipt.json"),
            receipt.receipt(),
        )?;
    }
    Ok(())
}

fn write_observation(path: &Path, observation: &Value) -> Result<()> {
    let mut file = OpenOptions::new().create_new(true).write(true).open(path)?;
    serde_json::to_writer_pretty(&mut file, observation)?;
    file.write_all(b"\n")?;
    Ok(())
}

pub(crate) fn self_check() -> Result<()> {
    report_version::self_check()?;
    observations::self_check()?;
    cpu_reference::self_check()?;
    desktop_cpu_observation_cases::self_check()?;
    packaged_nvdec::self_check()?;
    required_rejection::self_check()?;
    nvdec_preparation::self_check()?;
    check_native_nvidia_closure()?;
    check_case_inputs()
}

fn check_native_nvidia_closure() -> Result<()> {
    use nw_domain::execution::NativeNvidiaClosure;

    let job = "18f99147-4ad7-4655-a850-8184172c0338";
    let plan = "a".repeat(64);
    let closed = NativeNvidiaClosure {
        job_id: job.into(),
        plan_sha256: plan.clone(),
        active_processes: 0,
        outputs_joined: true,
        coordinator_joined: true,
        reservation_released: true,
        native_cancellation: false,
    };
    let cancelled = NativeNvidiaClosure {
        native_cancellation: true,
        ..closed.clone()
    };
    ensure!(
        policy::require_native_nvidia_closure(Some(&closed), job, &plan, false)? == &closed
            && policy::require_native_nvidia_closure(Some(&cancelled), job, &plan, true)?
                == &cancelled,
        "Matching successful and cancelled native Job closures must be accepted"
    );
    let reject = |reason: &str,
                  closure: Option<&NativeNvidiaClosure>,
                  expected_cancellation|
     -> Result<()> {
        let error =
            policy::require_native_nvidia_closure(closure, job, &plan, expected_cancellation)
                .err()
                .with_context(|| format!("Accepted native Job closure with {reason}"))?;
        ensure!(
            error.code == "GPU_RESERVATION_UNCERTAIN",
            "The native Job closure with {reason} must be refused as uncertain"
        );
        Ok(())
    };
    reject("missing receipt", None, false)?;
    type InvalidClosureCase = (&'static str, fn(&mut NativeNvidiaClosure));
    let invalid: [InvalidClosureCase; 7] = [
        ("wrong job", |proof| {
            proof.job_id = "baace98f-383d-41e5-a4c9-3e53a36a44c2".into();
        }),
        ("wrong plan", |proof| proof.plan_sha256 = "b".repeat(64)),
        ("active process", |proof| proof.active_processes = 1),
        ("unjoined outputs", |proof| proof.outputs_joined = false),
        ("unjoined coordinator", |proof| {
            proof.coordinator_joined = false
        }),
        ("held reservation", |proof| {
            proof.reservation_released = false
        }),
        ("wrong cancellation disposition", |proof| {
            proof.native_cancellation = true
        }),
    ];
    for (reason, change) in invalid {
        let mut altered = closed.clone();
        change(&mut altered);
        reject(reason, Some(&altered), false)?;
    }
    reject("uncancelled lifecycle", Some(&closed), true)
}

fn check_case_inputs() -> Result<()> {
    let candidate = json!({"schema_version":1,"owner_target":{
        "platform":"windows-x64", "application_sha256":"a".repeat(64), "profile_sha256":"b".repeat(64)
    }});
    let corpus = json!({"schema_version":1,"candidate_sha256":"c".repeat(64),"fixtures":[{
        "id":"h264_8bit", "encoded":{"sha256":"d".repeat(64),"bytes":123},
        "cpu_reference_sha256":"e".repeat(64), "decoded_bytes":policy::FRAMES * policy::WIDTH * policy::HEIGHT * 3 / 2
    }]});
    let corpus_bytes = serde_json::to_vec_pretty(&corpus)?;
    let mut bundle = json!({"candidate_sha256":"c".repeat(64),"harness_sha256":"f".repeat(64),
        "decode_fixtures_sha256":sha256(&corpus_bytes), "device_policy_sha256":"9".repeat(64)
    });
    let plan = owner_case_inputs::build_legacy_preparation(&candidate, &bundle, &corpus)?;
    let plan_bytes = serde_json::to_vec_pretty(&plan)?;
    bundle["owner_case_inputs_sha256"] = json!(sha256(&plan_bytes));
    ensure!(
        owner_case_inputs::verify(&candidate, &bundle, &corpus_bytes, &plan_bytes)? == plan
            && plan["release_qualified"] == false
            && plan["cpu_reference"]["status"] == "owner_run_pending"
            && plan["supplemental_native_window"]["status"] == "owner_run_pending"
            && plan["unresolved_product_input_ids"]
                .as_array()
                .is_some_and(|ids| {
                    ids.iter()
                        .any(|id| id == "application_desktop_startup_cpu_baseline")
                        && ids.iter().all(|id| id != owner_case_inputs::CPU_CASE)
                }),
        "The partial owner plan cannot claim an observation or full native baseline"
    );
    let mut wrong_candidate = candidate.clone();
    wrong_candidate["owner_target"]["profile_sha256"] = json!("1".repeat(64));
    ensure!(
        owner_case_inputs::verify(&wrong_candidate, &bundle, &corpus_bytes, &plan_bytes).is_err()
            && owner_case_inputs::verify(&candidate, &bundle, b"null", &plan_bytes).is_err(),
        "A source-bound case plan must reject a different profile or prepared corpus"
    );
    check_required_gpu_case(&candidate, &bundle, &corpus_bytes, &plan)?;
    check_product_plan_preparation(&candidate, &bundle, &corpus_bytes, &plan)?;
    check_native_frame_input(&candidate, &bundle, &corpus_bytes, &plan)?;
    let mut tampered = plan;
    tampered["cpu_reference"]["input"]["recipe"]["encoder"] = json!("h264_nvenc");
    let bytes = serde_json::to_vec_pretty(&tampered)?;
    bundle["owner_case_inputs_sha256"] = json!(sha256(&bytes));
    ensure!(
        owner_case_inputs::verify(&candidate, &bundle, &corpus_bytes, &bytes).is_err(),
        "A replaced recipe cannot authenticate with a replacement digest"
    );
    Ok(())
}

fn check_product_plan_preparation(
    candidate: &Value,
    bundle: &Value,
    corpus: &[u8],
    plan: &Value,
) -> Result<()> {
    use owner_case_inputs::{CPU_CASE, GPU_REJECTION_CASE, GPU_REJECTION_INPUT};

    let product = &plan["product_plan_preparation"];
    let prepared = product["prepared_cases"]
        .as_array()
        .context("Prepared product cases")?;
    fields(
        &product["identities"],
        &[
            "application_sha256",
            "profile_sha256",
            "harness_sha256",
            "fixture_manifest_sha256",
            "settings_sha256",
            "device_policy_sha256",
        ],
    )?;
    let recipes = json!({
        (CPU_CASE):plan["cpu_reference"]["input"]["recipe"],
        (GPU_REJECTION_CASE):plan[GPU_REJECTION_INPUT]["input"]["recipe"],
    });
    ensure!(
        product["scope"] == "owner_gpu_product_qualification_preparation"
            && product["identities"]["settings_sha256"] == sha256(&serde_json::to_vec(&recipes)?)
            && product["identities"]["settings_sha256"] != plan["settings_sha256"]
            && prepared.len() == 2
            && plan["unresolved_product_input_ids"]
                .as_array()
                .is_some_and(|cases| cases.len() == 19),
        "Product preparation must bind the two actual recipes and keep all other inputs pending"
    );
    for (row, section) in prepared.iter().zip(["cpu_reference", GPU_REJECTION_INPUT]) {
        let case = &plan[section];
        let policy = &case["input"]["policy"];
        fields(
            row,
            &[
                "id",
                "required",
                "suite",
                "platform",
                "surface",
                "backend",
                "scope",
                "input_sha256",
            ],
        )?;
        ensure!(
            [
                "id", "required", "suite", "platform", "surface", "backend", "scope"
            ]
            .iter()
            .all(|field| row[*field] == policy[*field])
                && row["input_sha256"] == case["input_sha256"],
            "Prepared product rows must match the exact independent case policy and input"
        );
    }
    let mut changed_bundle = bundle.clone();
    let mut checked = plan.clone();
    checked["product_plan_preparation"]["identities"]["settings_sha256"] =
        plan["settings_sha256"].clone();
    let bytes = serde_json::to_vec(&checked)?;
    changed_bundle["owner_case_inputs_sha256"] = json!(sha256(&bytes));
    ensure!(
        owner_case_inputs::verify(candidate, &changed_bundle, corpus, &bytes).is_err(),
        "Legacy settings cannot stand in for the exact product recipe manifest"
    );
    checked = plan.clone();
    checked["product_plan_preparation"]["prepared_cases"][1] = prepared[0].clone();
    let bytes = serde_json::to_vec(&checked)?;
    changed_bundle["owner_case_inputs_sha256"] = json!(sha256(&bytes));
    ensure!(
        owner_case_inputs::verify(candidate, &changed_bundle, corpus, &bytes).is_err(),
        "Repeating one prepared case cannot replace another"
    );
    Ok(())
}

fn check_native_frame_input(
    candidate: &Value,
    bundle: &Value,
    corpus: &[u8],
    plan: &Value,
) -> Result<()> {
    use owner_case_inputs::{NATIVE_FRAME_CASE, NATIVE_FRAME_INPUT};

    let frame = &plan[NATIVE_FRAME_INPUT];
    let window = &plan["supplemental_native_window"];
    ensure!(
        frame["status"] == "owner_run_pending"
            && frame["id"] == NATIVE_FRAME_CASE
            && frame["input"]["window_case_input_sha256"] == window["input_sha256"]
            && frame["input"]["identities"] == window["input"]["identities"]
            && frame["input_sha256"] == sha256(&serde_json::to_vec(&frame["input"])?),
        "The renderer supplement must bind the prior window recipe without qualification credit"
    );
    let mut changed_bundle = bundle.clone();
    let mut changed = plan.clone();
    changed[NATIVE_FRAME_INPUT]["input"]["recipe"]["maximum_pixels"] = json!(u32::MAX);
    changed[NATIVE_FRAME_INPUT]["input_sha256"] = json!(sha256(&serde_json::to_vec(
        &changed[NATIVE_FRAME_INPUT]["input"],
    )?));
    let bytes = serde_json::to_vec(&changed)?;
    changed_bundle["owner_case_inputs_sha256"] = json!(sha256(&bytes));
    ensure!(
        owner_case_inputs::verify(candidate, &changed_bundle, corpus, &bytes).is_err(),
        "Widening the buffer limit cannot authenticate with replacement hashes"
    );
    let mut legacy = plan.clone();
    legacy
        .as_object_mut()
        .context("Expected existing owner plan")?
        .remove(NATIVE_FRAME_INPUT);
    let bytes = serde_json::to_vec(&legacy)?;
    changed_bundle["owner_case_inputs_sha256"] = json!(sha256(&bytes));
    ensure!(
        owner_case_inputs::verify(candidate, &changed_bundle, corpus, &bytes)? == legacy,
        "Previous prepared inputs remain valid without the renderer recipe"
    );
    Ok(())
}

fn check_required_gpu_case(
    candidate: &Value,
    bundle: &Value,
    corpus: &[u8],
    plan: &Value,
) -> Result<()> {
    use owner_case_inputs::{GPU_REJECTION_CASE, GPU_REJECTION_INPUT, GPU_REJECTION_REQUEST_ID};

    let case = &plan[GPU_REJECTION_INPUT];
    ensure!(
        case["status"] == "owner_run_pending"
            && case["input"]["policy"]["id"] == GPU_REJECTION_CASE
            && case["input"]["fixture"]["id"] == "h264_8bit"
            && case["input_sha256"] == sha256(&serde_json::to_vec(&case["input"])?)
            && plan["unresolved_product_input_ids"]
                .as_array()
                .is_some_and(|ids| ids.iter().all(|id| id != GPU_REJECTION_CASE)),
        "The strict GPU case needs one protected candidate input and no observed status"
    );
    let mut changed = plan.clone();
    changed[GPU_REJECTION_INPUT]["input"]["recipe"]["settings"]["compute"]["mode"] = json!("auto");
    let bytes = serde_json::to_vec(&changed)?;
    let mut changed_bundle = bundle.clone();
    changed_bundle["owner_case_inputs_sha256"] = json!(sha256(&bytes));
    ensure!(
        owner_case_inputs::verify(candidate, &changed_bundle, corpus, &bytes).is_err(),
        "Changing strict rejection to Auto cannot authenticate with replacement hashes"
    );

    let policy: Value = serde_json::from_slice(include_bytes!(
        "../../ci/qualification/owner-gpu-cases.json"
    ))?;
    let mut legacy = plan.clone();
    legacy
        .as_object_mut()
        .context("Expected previous owner plan")?
        .remove(owner_case_inputs::NATIVE_FRAME_INPUT);
    ensure!(
        legacy
            .as_object_mut()
            .context("The preflight input must be an object")?
            .remove("product_plan_preparation")
            .is_some(),
        "The fixture must remove the new preparation section"
    );
    let old_bytes = serde_json::to_vec(&legacy)?;
    changed_bundle["owner_case_inputs_sha256"] = json!(sha256(&old_bytes));
    ensure!(
        owner_case_inputs::verify(candidate, &changed_bundle, corpus, &old_bytes)? == legacy,
        "Previous preflight inputs with strict rejection retain their exact shape"
    );
    ensure!(
        legacy
            .as_object_mut()
            .context("The new preflight case input must be an object")?
            .remove(GPU_REJECTION_INPUT)
            .is_some(),
        "The fixture must remove the newly issued rejection input"
    );
    legacy["unresolved_product_input_ids"] = json!(
        policy["cases"]
            .as_array()
            .context("The existing product policy must enumerate cases")?
            .iter()
            .filter(|case| case["id"] != owner_case_inputs::CPU_CASE)
            .map(|case| &case["id"])
            .collect::<Vec<_>>()
    );
    let old_bytes = serde_json::to_vec(&legacy)?;
    changed_bundle["owner_case_inputs_sha256"] = json!(sha256(&old_bytes));
    ensure!(
        owner_case_inputs::verify(candidate, &changed_bundle, corpus, &old_bytes)? == legacy,
        "A legacy case input retains its original exact shape"
    );

    let refusal = json!({
        "request_id": GPU_REJECTION_REQUEST_ID, "ok": false, "receipt_id": null,
        "error":{"code":"GPU_ROUTE_UNAVAILABLE", "field":"settings.compute.device",
            "retryable":false, "message":"Fixture response for the strict refusal check"}
    });
    let validate = |value| -> Result<()> {
        let response = serde_json::from_value(value)?;
        owner_case_inputs::validate_gpu_rejection(&response)
    };
    validate(refusal.clone())?;
    for (key, replacement) in [
        ("request_id", json!("another-request")),
        ("receipt_id", json!("unexpected")),
        ("result", json!({"plan_id":"unexpected"})),
        ("ok", json!(true)),
        (
            "error",
            json!({"code":"GPU_ROUTE_UNAVAILABLE","field":"settings.compute.profile",
            "retryable":false,"message":"A different admission boundary"}),
        ),
    ] {
        let mut wrong = refusal.clone();
        wrong[key] = replacement;
        ensure!(
            validate(wrong).is_err(),
            "A different strict refusal passed"
        );
    }
    Ok(())
}
