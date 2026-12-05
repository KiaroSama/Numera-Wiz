//! Source-owned recipes and exact inputs prepared before the owner preflight runs.

use crate::preflight_contract::{
    FRAMES, HEIGHT, MAX_FRAME_MSE, MAX_SAMPLE_ERROR, PACKAGED_NVDEC_CASES, PackagedNvdecCase, WIDTH,
};
use anyhow::{Context, Result, ensure};
use nw_domain::{
    avc_export::{Encode, NvencProfile},
    commands::{Response, decode_json},
};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{collections::BTreeMap, fs, fs::File, io::Read, path::Path};

#[path = "owner_case_inputs/lifecycle_review.rs"]
pub(crate) mod lifecycle_review;
#[path = "owner_case_inputs/packaged_nvdec.rs"]
mod packaged_nvdec;
pub(crate) use packaged_nvdec::binding as packaged_nvdec_binding;
#[path = "owner_case_inputs/av1_review.rs"]
pub(crate) mod av1_review;
#[path = "owner_case_inputs/hevc_main10_review.rs"]
pub(crate) mod hevc_main10_review;
#[path = "owner_case_inputs/hevc_main8_review.rs"]
pub(crate) mod hevc_main8_review;
#[path = "owner_case_inputs/packaged_nvenc.rs"]
pub(crate) mod packaged_nvenc;

pub(crate) const FILE: &str = "owner-qualification-inputs.json";
pub(crate) const MAX_INPUT_BYTES: usize = 16 * 1024;
pub(crate) const PRODUCT_SUMMARY_EPOCH: &str = "product_plan_preparation_version";
pub(crate) const COMPACT_PRODUCT_SUMMARY: u64 = 2;
const MAX_FIXTURE_MANIFEST_BYTES: usize = 128 * 1024;
pub(crate) const DESKTOP_CPU_CASE: &str = "application_desktop_startup_cpu_baseline";
pub(crate) const DESKTOP_CPU_INPUT: &str = "desktop_startup_cpu_baseline";
pub(crate) const CPU_CASE: &str = "application_cpu_only_reference";
pub(crate) const GPU_REJECTION_CASE: &str = "application_gpu_required_rejection";
pub(crate) const GPU_REJECTION_INPUT: &str = "gpu_required_rejection";
pub(crate) const GPU_REJECTION_REQUEST_ID: &str = "owner-gpu-required-rejection-v1";
pub(crate) const GPU_REJECTION_DEVICE: &str = "GPU-8932f937-d72c-4106-c12f-20bd9faed9f6";
const GPU_REJECTION_CODE: &str = "GPU_ROUTE_UNAVAILABLE";
const GPU_REJECTION_FIELD: &str = "settings.compute.device";
pub(crate) const CPU_TICKS: [u64; FRAMES] = [0, 42, 83, 125, 167, 208];
const NATIVE_SUPPLEMENT: &str = "application_windows_x64_native_window_startup_owned_closure";
pub(crate) const NATIVE_FRAME_INPUT: &str = "supplemental_native_renderer_readback";
pub(crate) const NATIVE_FRAME_CASE: &str = "application_windows_x64_native_renderer_readback";
pub(crate) const NVDEC_INPUTS: &str = "packaged_nvdec_inputs";
pub(crate) const NVDEC_RECIPE_VERSION: &str = "packaged_nvdec_recipe_version";
const CASE_POLICY: &[u8] = include_bytes!("../../ci/qualification/owner-gpu-cases.json");

enum Preparation {
    Legacy,
    ExpandedNvdec,
    CompactNvdec,
    CompactWithNvenc,
    DesktopCpuV1,
}

struct PreparedEncode {
    case: &'static str,
    backend: &'static str,
    binding: Value,
    recipe: Value,
}

impl PreparedEncode {
    fn new(
        case: &'static str,
        version: u64,
        scope: &str,
        supplemental: &Value,
        recipe: Value,
    ) -> Result<Self> {
        let input = json!({
            "schema_version":version,
            "scope":scope,
            "checked_case_input_sha256":supplemental["input_sha256"],
            "recipe_sha256":sha256(&serde_json::to_vec(&recipe)?),
        });
        Ok(Self {
            case,
            backend: "nvidia-nvenc",
            binding: json!({
                "input_sha256":sha256(&serde_json::to_vec(&input)?),
                "status":"owner_run_pending",
            }),
            recipe,
        })
    }
}

fn validate_encode_profile(recipe: &Value, expected: NvencProfile) -> Result<()> {
    // The syntax-test device is here only to validate typed settings. The
    // owner run must supply the actual verified device.
    let mut settings = recipe["settings"].clone();
    settings["compute"]["device"] = json!(GPU_REJECTION_DEVICE);
    let settings: Encode = serde_json::from_value(settings)?;
    settings.validate()?;
    ensure!(
        settings.nvenc_profile() == Some(expected),
        "The encode recipe must select the fixed typed NVENC profile"
    );
    Ok(())
}

pub(crate) fn cpu_settings() -> Value {
    json!({"video_stream":0,"container":"matroska","crf":18,
        "preset":"balanced","audio":{"kind":"drop"},"compute":{"mode":"cpu_only"}})
}

pub(crate) fn sha256(bytes: &[u8]) -> String {
    hex::encode(Sha256::digest(bytes))
}

fn identity(value: &Value, key: &str) -> Result<()> {
    ensure!(
        value[key].as_str().is_some_and(|text| text.len() == 64
            && text
                .bytes()
                .all(|byte| matches!(byte, b'0'..=b'9' | b'a'..=b'f'))
            && text.bytes().any(|byte| byte != b'0')),
        "Invalid owner case identity {key}"
    );
    Ok(())
}

fn selected<'a>(rows: &'a [Value], id: &str) -> Result<&'a Value> {
    let mut matching = rows.iter().filter(|row| row["id"] == id);
    let entry = matching
        .next()
        .with_context(|| format!("Missing owner case input {id}"))?;
    ensure!(matching.next().is_none(), "Repeated owner case input {id}");
    Ok(entry)
}

fn product_summary_version(fixtures: &Value) -> Result<u64> {
    match fixtures.get(PRODUCT_SUMMARY_EPOCH) {
        None => Ok(1),
        Some(version) if version.as_u64() == Some(COMPACT_PRODUCT_SUMMARY) => {
            Ok(COMPACT_PRODUCT_SUMMARY)
        }
        Some(_) => anyhow::bail!("Unknown prepared owner product summary version"),
    }
}

fn prepared_product_row<'a>(inputs: &'a Value, case: &str) -> Result<(&'a Value, &'a Value)> {
    let preparation = &inputs["product_plan_preparation"];
    let rows = preparation["prepared_cases"]
        .as_array()
        .context("Missing prepared product case inventory")?;
    let row = selected(rows, case)?;
    let scope = match preparation
        .get("schema_version")
        .map_or(Some(1), Value::as_u64)
    {
        Some(1) => &row["scope"],
        Some(COMPACT_PRODUCT_SUMMARY) => {
            ensure!(
                preparation["case_status"] == "owner_run_pending",
                "The compact owner product inventory must be pending"
            );
            &preparation["case_scope"]
        }
        Some(_) | None => anyhow::bail!("Unknown prepared owner product summary version"),
    };
    ensure!(
        scope == "packaged_application",
        "The prepared owner product scope differs"
    );
    Ok((row, scope))
}

fn product_case<'a>(policy: &'a Value, case_id: &str, backend: &str) -> Result<&'a Value> {
    product_case_for_surface(policy, case_id, "cli", backend)
}

fn product_case_for_surface<'a>(
    policy: &'a Value,
    case_id: &str,
    surface: &str,
    backend: &str,
) -> Result<&'a Value> {
    let cases = policy["cases"]
        .as_array()
        .context("Expected source-owned product cases")?;
    let case = selected(cases, case_id)?;
    ensure!(
        policy["schema_version"] == 1
            && policy["scope"] == "owner_gpu_product_qualification"
            && case["required"] == true
            && case["suite"] == "owner-gpu-qualification"
            && case["platform"] == "windows-x64"
            && case["surface"] == surface
            && case["backend"] == backend
            && case["scope"] == "packaged_application",
        "The input recipe does not match the source-owned product case"
    );
    identity(policy, "mandate_sha256")?;
    Ok(case)
}

pub(crate) fn validate_gpu_rejection(response: &Response) -> Result<()> {
    ensure!(
        !response.ok
            && response.request_id == GPU_REJECTION_REQUEST_ID
            && response.receipt_id.is_none()
            && response.result.is_none()
            && response
                .error
                .as_ref()
                .is_some_and(|error| error.code == GPU_REJECTION_CODE
                    && error.field.as_deref() == Some(GPU_REJECTION_FIELD)
                    && !error.retryable),
        "Packaged application did not return the exact strict GPU refusal"
    );
    Ok(())
}

fn gpu_rejection_recipe() -> Value {
    json!({
        "command":{"id":"media.encode","version":1},
        "request_id":GPU_REJECTION_REQUEST_ID,
        "settings":{
            "video_stream":0, "container":"matroska", "preset":"balanced", "audio":{"kind":"drop"},
            "picture":{"flip_horizontal":true},
            "compute":{"mode":"gpu_required", "device":GPU_REJECTION_DEVICE,
                "stages":["encode"],"profile":"h264_nvenc_cqp18"}
        },
        "expected_refusal":{"code":GPU_REJECTION_CODE,"field":GPU_REJECTION_FIELD,"retryable":false},
        "software_reference_case":CPU_CASE,
        "selected_device_review_required":true,
        "job_admission_must_be_unchanged":true, "output_must_be_absent":true,
        "owner_must_close":true,
    })
}

pub(crate) fn cpu_policy_identity() -> Result<Value> {
    let policy = decode_json(CASE_POLICY)?;
    let case = product_case(&policy, CPU_CASE, "software")?;
    Ok(json!({
        "case":case, "policy_sha256":sha256(CASE_POLICY),
        "case_sha256":sha256(&serde_json::to_vec(case)?), "mandate_sha256":policy["mandate_sha256"],
    }))
}

pub(crate) fn build(candidate: &Value, bundle: &Value, fixtures: &Value) -> Result<Value> {
    build_preparation(candidate, bundle, fixtures, Preparation::DesktopCpuV1)
}

pub(crate) fn build_nvenc_preparation(
    candidate: &Value,
    bundle: &Value,
    fixtures: &Value,
) -> Result<Value> {
    build_preparation(candidate, bundle, fixtures, Preparation::CompactWithNvenc)
}

pub(crate) fn encode(document: &Value) -> Result<Vec<u8>> {
    let mut bytes = serde_json::to_vec(document)?;
    bytes.push(b'\n');
    ensure!(
        bytes.len() <= MAX_INPUT_BYTES,
        "The prepared owner input exceeds its archive budget"
    );
    Ok(bytes)
}

pub(crate) fn build_legacy_preparation(
    candidate: &Value,
    bundle: &Value,
    fixtures: &Value,
) -> Result<Value> {
    build_preparation(candidate, bundle, fixtures, Preparation::Legacy)
}

pub(crate) fn build_expanded_preparation(
    candidate: &Value,
    bundle: &Value,
    fixtures: &Value,
) -> Result<Value> {
    build_preparation(candidate, bundle, fixtures, Preparation::ExpandedNvdec)
}

pub(crate) fn build_compact_preparation(
    candidate: &Value,
    bundle: &Value,
    fixtures: &Value,
) -> Result<Value> {
    build_preparation(candidate, bundle, fixtures, Preparation::CompactNvdec)
}

fn build_preparation(
    candidate: &Value,
    bundle: &Value,
    fixtures: &Value,
    preparation: Preparation,
) -> Result<Value> {
    let summary_version = product_summary_version(fixtures)?;
    ensure!(
        summary_version == 1 || matches!(preparation, Preparation::DesktopCpuV1),
        "The compact owner product summary needs the current input document"
    );
    let mut document = case_inputs(candidate, bundle, fixtures, true)?;
    let policy = decode_json(CASE_POLICY)?;
    let cases = &PACKAGED_NVDEC_CASES;
    let (cases, compact) = match preparation {
        Preparation::Legacy => (&cases[..0], false),
        Preparation::ExpandedNvdec => (&cases[..4], false),
        Preparation::CompactNvdec | Preparation::CompactWithNvenc | Preparation::DesktopCpuV1 => {
            (cases.as_slice(), true)
        }
    };
    if !cases.is_empty() {
        let inputs = packaged_nvdec::prepare(
            &policy,
            fixtures,
            &document["cpu_reference"]["input"]["identities"],
            cases,
            compact,
        )?;
        document["unresolved_product_input_ids"]
            .as_array_mut()
            .context("Missing unresolved owner case IDs")?
            .retain(|case| case.as_str().is_none_or(|id| !inputs.contains_key(id)));
        document[NVDEC_INPUTS] = Value::Object(inputs);
    }
    if compact {
        document[NVDEC_RECIPE_VERSION] = json!(2);
    }
    if matches!(
        preparation,
        Preparation::CompactWithNvenc | Preparation::DesktopCpuV1
    ) {
        let cpu = &document["cpu_reference"]["input"];
        let nvenc = packaged_nvenc::prepare(&policy, &cpu["identities"], &cpu["fixture"])?;
        document["unresolved_product_input_ids"]
            .as_array_mut()
            .context("Missing unresolved owner case IDs")?
            .retain(|case| case != packaged_nvenc::CASE);
        document[packaged_nvenc::INPUT] = nvenc;
    }
    let mut encode_products = Vec::new();
    if matches!(preparation, Preparation::DesktopCpuV1) {
        let prepared = desktop_cpu_input(&document, &policy)?;
        document[DESKTOP_CPU_INPUT] = prepared;
        document["unresolved_product_input_ids"]
            .as_array_mut()
            .context("Missing unresolved owner case IDs")?
            .retain(|case| case != DESKTOP_CPU_CASE);
        let cpu = &document["cpu_reference"]["input"];
        let hevc_proof = fixtures.get(hevc_main8_review::CORPUS_FIELD);
        if let Some(epoch) = fixtures.get(hevc_main8_review::PRODUCT_EPOCH) {
            encode_products.push(hevc_main8_review::prepare_product(
                &policy,
                &cpu["identities"],
                &cpu["fixture"],
                hevc_proof.context("Missing protected HEVC Main8 CPU reference")?,
                epoch,
            )?);
            document["unresolved_product_input_ids"]
                .as_array_mut()
                .context("Missing unresolved owner case IDs")?
                .retain(|case| case != hevc_main8_review::CASE);
        } else if let Some(proof) = hevc_proof {
            let supplemental =
                hevc_main8_review::prepare(&policy, &cpu["identities"], &cpu["fixture"], proof)?;
            document[hevc_main8_review::INPUT] = supplemental;
        }
        let hevc_proof = fixtures.get(hevc_main10_review::CORPUS_FIELD);
        if let Some(epoch) = fixtures.get(hevc_main10_review::PRODUCT_EPOCH) {
            ensure!(
                fixtures.get(hevc_main8_review::PRODUCT_EPOCH).is_some(),
                "The HEVC Main10 product input requires the versioned Main8 input"
            );
            let identities = &document["cpu_reference"]["input"]["identities"];
            encode_products.push(hevc_main10_review::prepare_product(
                &policy,
                identities,
                fixtures,
                hevc_proof.context("Missing protected HEVC Main10 CPU reference")?,
                epoch,
            )?);
            document["unresolved_product_input_ids"]
                .as_array_mut()
                .context("Missing unresolved owner case IDs")?
                .retain(|case| case != hevc_main10_review::CASE);
        } else if let Some(proof) = hevc_proof {
            let identities = &document["cpu_reference"]["input"]["identities"];
            let supplemental = hevc_main10_review::prepare(&policy, identities, fixtures, proof)?;
            document[hevc_main10_review::INPUT] = supplemental;
        }
    }
    if summary_version == COMPACT_PRODUCT_SUMMARY {
        ensure!(
            encode_products.len() == 2,
            "The compact owner product summary needs both protected HEVC product inputs"
        );
    }
    for control in av1_review::CONTROLS {
        if !control.present(fixtures) {
            continue;
        }
        ensure!(
            summary_version == COMPACT_PRODUCT_SUMMARY && av1_review::MAIN8.present(fixtures),
            "The AV1 product inputs require the compact summary and the Main8 control"
        );
        encode_products.push(av1_review::prepare_product(
            control,
            &policy,
            &document["cpu_reference"]["input"]["identities"],
            fixtures,
            fixtures
                .get(control.corpus_field)
                .context("Missing the protected AV1 CPU mirror")?,
        )?);
        document["unresolved_product_input_ids"]
            .as_array_mut()
            .context("Missing unresolved owner case IDs")?
            .retain(|case| case != control.case_id);
    }
    let cpu_input = &document["cpu_reference"]["input"];
    if let Some(lifecycle) =
        lifecycle_review::prepare(&policy, bundle, fixtures, cpu_input, summary_version)?
    {
        document["unresolved_product_input_ids"]
            .as_array_mut()
            .context("Missing unresolved owner case IDs")?
            .retain(|case| case != lifecycle_review::CASE);
        encode_products.push(lifecycle);
    }
    document["product_plan_preparation"] =
        product_plan_preparation(&document, &policy, cases, &encode_products, summary_version)?;
    document[NATIVE_FRAME_INPUT] = native_frame_input(&document)?;
    Ok(document)
}

fn desktop_cpu_input(document: &Value, policy: &Value) -> Result<Value> {
    let product = product_case_for_surface(policy, DESKTOP_CPU_CASE, "native-gui", "software")?;
    let window = &document["supplemental_native_window"];
    let cpu = &document["cpu_reference"];
    let identities = &window["input"]["identities"];
    ensure!(
        window["id"] == NATIVE_SUPPLEMENT
            && cpu["input"]["policy"]["id"] == CPU_CASE
            && identities == &cpu["input"]["identities"],
        "The desktop baseline leaves must use the exact packaged candidate"
    );
    let member = |row: &Value, case: &str| -> Result<Value> {
        let input = &row["input"];
        ensure!(
            row["status"] == "owner_run_pending"
                && row["input_sha256"] == sha256(&serde_json::to_vec(input)?)
                && input["recipe"].is_object(),
            "The desktop baseline leaf must bind its exact input and recipe"
        );
        Ok(json!({
            "case_id": case,
            "input_sha256": row["input_sha256"],
            "recipe_sha256": sha256(&serde_json::to_vec(&input["recipe"])?),
        }))
    };
    let input = json!({
        "identities_sha256": sha256(&serde_json::to_vec(identities)?),
        "policy": product,
        "recipe": {
            "schema_version": 1,
            "owner_preflight_schema_version": 2,
            "distinct_private_owner_roots": true,
            "native_window": member(window, NATIVE_SUPPLEMENT)?,
            "cpu_reference": member(cpu, CPU_CASE)?,
        }
    });
    Ok(json!({
        "id": DESKTOP_CPU_CASE,
        "input": input,
        "input_sha256": sha256(&serde_json::to_vec(&input)?),
        "status": "owner_run_pending",
    }))
}

fn native_frame_input(document: &Value) -> Result<Value> {
    let window = &document["supplemental_native_window"];
    let input = json!({
        "identities":window["input"]["identities"],
        "window_case_input_sha256":window["input_sha256"],
        "recipe":{
            "root_editor":"default_workspace",
            "preceding_command":"assets.list", "preceding_code":"OK",
            "readback":"egui_glow_root_viewport_rgba", "one_shot":true,
            "minimum_width":320, "minimum_height":240, "maximum_edge":4096,
            "maximum_pixels":8_388_608, "private_metadata_max_bytes":1024,
            "readback_wait_after_window_ms":2000,
            "same_retained_window_and_session":true, "owned_job_must_close":true
        }
    });
    Ok(json!({
        "id":NATIVE_FRAME_CASE, "input":input,
        "input_sha256":sha256(&serde_json::to_vec(&input)?), "status":"owner_run_pending"
    }))
}

fn product_plan_preparation(
    document: &Value,
    policy: &Value,
    nvdec_cases: &[PackagedNvdecCase],
    encode_products: &[PreparedEncode],
    summary_version: u64,
) -> Result<Value> {
    let mut entries = ["cpu_reference", GPU_REJECTION_INPUT]
        .map(|section| {
            let prepared = &document[section];
            (&prepared["input"]["policy"], prepared, None)
        })
        .to_vec();
    for case in nvdec_cases {
        entries.push((
            product_case(policy, case.product_case_id, "nvidia-nvdec")?,
            &document[NVDEC_INPUTS][case.product_case_id],
            Some(packaged_nvdec::recipe(case)),
        ));
    }
    if let Some(prepared) = document.get(packaged_nvenc::INPUT) {
        entries.push((
            product_case(policy, packaged_nvenc::CASE, "nvidia-nvenc")?,
            prepared,
            Some(packaged_nvenc::recipe()),
        ));
    }
    if let Some(prepared) = document.get(DESKTOP_CPU_INPUT) {
        entries.push((&prepared["input"]["policy"], prepared, None));
    }
    for prepared in encode_products {
        entries.push((
            product_case(policy, prepared.case, prepared.backend)?,
            &prepared.binding,
            Some(prepared.recipe.clone()),
        ));
    }
    let mut recipes = BTreeMap::new();
    let mut prepared_cases = Vec::new();
    for (policy, prepared, recipe) in entries {
        let input = &prepared["input"];
        let case = policy["id"]
            .as_str()
            .context("Missing prepared product case")?;
        let recipe = recipe.unwrap_or_else(|| input["recipe"].clone());
        ensure!(
            recipes.insert(case, recipe).is_none(),
            "A prepared product case appears twice"
        );
        let row = if summary_version == COMPACT_PRODUCT_SUMMARY {
            json!({"id":case,"input_sha256":prepared["input_sha256"]})
        } else {
            let mut row = json!({
                "id":case,"required":policy["required"],"suite":policy["suite"],
                "platform":policy["platform"],"surface":policy["surface"],"backend":policy["backend"],
                "scope":policy["scope"],"input_sha256":prepared["input_sha256"],
            });
            if matches!(case, hevc_main8_review::CASE | hevc_main10_review::CASE) {
                row["status"] = prepared["status"].clone();
            }
            row
        };
        prepared_cases.push(row);
    }
    let identities = &document["cpu_reference"]["input"]["identities"];
    let mut preparation = json!({
        "schema_version":summary_version,"scope":"owner_gpu_product_qualification_preparation",
        "case_policy_sha256":identities["product_case_policy_sha256"],
        "identities":{
            "application_sha256":identities["application_sha256"],
            "profile_sha256":identities["profile_sha256"],
            "harness_sha256":identities["harness_sha256"],
            "fixture_manifest_sha256":identities["fixture_manifest_sha256"],
            "settings_sha256":sha256(&serde_json::to_vec(&recipes)?),
            "device_policy_sha256":identities["device_policy_sha256"],
        },
        "prepared_cases":prepared_cases,
    });
    if summary_version == COMPACT_PRODUCT_SUMMARY {
        preparation["case_scope"] = json!("packaged_application");
        preparation["case_status"] = json!("owner_run_pending");
    } else if encode_products
        .iter()
        .any(|prepared| prepared.case == hevc_main10_review::CASE)
    {
        preparation
            .as_object_mut()
            .context("Expected protected product preparation")?
            .remove("case_policy_sha256");
    }
    Ok(preparation)
}

fn case_inputs(
    candidate: &Value,
    bundle: &Value,
    fixtures: &Value,
    include_gpu_rejection: bool,
) -> Result<Value> {
    let target = &candidate["owner_target"];
    ensure!(
        candidate["schema_version"] == 1
            && target["platform"] == "windows-x64"
            && fixtures["schema_version"] == 1
            && fixtures["candidate_sha256"] == bundle["candidate_sha256"],
        "Owner cases require the exact Windows x64 candidate and prepared corpus"
    );
    for key in ["application_sha256", "profile_sha256"] {
        identity(target, key)?;
    }
    for key in [
        "candidate_sha256",
        "harness_sha256",
        "decode_fixtures_sha256",
        "device_policy_sha256",
    ] {
        identity(bundle, key)?;
    }

    let policy = decode_json(CASE_POLICY)?;
    let cpu = product_case(&policy, CPU_CASE, "software")?;
    let cases = policy["cases"]
        .as_array()
        .context("Expected source-owned product cases")?;
    let fixture = selected(
        fixtures["fixtures"]
            .as_array()
            .context("Expected decode corpus inputs")?,
        "h264_8bit",
    )?;
    identity(&fixture["encoded"], "sha256")?;
    identity(fixture, "cpu_reference_sha256")?;
    ensure!(
        fixture["encoded"]["bytes"]
            .as_u64()
            .is_some_and(|bytes| bytes > 0)
            && fixture["decoded_bytes"] == FRAMES * WIDTH * HEIGHT * 3 / 2,
        "The CPU input requires measured encoded and decoded fixture byte counts"
    );
    let identities = json!({
        "candidate_sha256":bundle["candidate_sha256"],
        "application_sha256":target["application_sha256"], "profile_sha256":target["profile_sha256"],
        "harness_sha256":bundle["harness_sha256"], "fixture_manifest_sha256":bundle["decode_fixtures_sha256"],
        "device_policy_sha256":bundle["device_policy_sha256"], "product_case_policy_sha256":sha256(CASE_POLICY)
    });
    let recipes = json!({
        "cpu_reference":{
            "command":"media.encode", "settings":cpu_settings(), "encoder":"libx264", "decoder":"software",
            "expected_output_profile":"High", "presentation_ticks":CPU_TICKS, "time_base":"1/1000",
            "max_frame_mse":MAX_FRAME_MSE, "max_sample_error":MAX_SAMPLE_ERROR,
            "owner_must_close":true
        },
        "native_window":{
            "arguments":["--data-dir","<fresh-private-root>"], "media_inputs":[],
            "native_owner_ready_command":"assets.list", "native_owner_ready_outcome":"OK",
            "owned_visible_window_samples":2, "closure":"private_windows_job", "active_after_closure":0,
            "startup_limit_ms":30000, "sample_interval_ms":100, "closure_limit_ms":5000
        }
    });
    let settings_sha256 = sha256(&serde_json::to_vec(&recipes)?);
    let cpu_input = json!({"identities":identities,"policy":cpu,"recipe":recipes["cpu_reference"],"fixture":fixture});
    let native_input = json!({"identities":identities,"recipe":recipes["native_window"]});
    let unresolved = cases
        .iter()
        .filter(|case| {
            case["id"] != CPU_CASE && (!include_gpu_rejection || case["id"] != GPU_REJECTION_CASE)
        })
        .map(|case| &case["id"])
        .collect::<Vec<_>>();
    let mut plan = json!({
        "schema_version":1, "scope":"partial_owner_product_case_inputs",
        "candidate_sha256":bundle["candidate_sha256"], "settings_sha256":settings_sha256,
        "release_qualified":false,
        "cpu_reference":{
            "input":cpu_input, "input_sha256":sha256(&serde_json::to_vec(&cpu_input)?),
            "status":"owner_run_pending"
        },
        "supplemental_native_window":{
            "id":NATIVE_SUPPLEMENT, "input":native_input,
            "input_sha256":sha256(&serde_json::to_vec(&native_input)?), "status":"owner_run_pending"
        },
        "unresolved_product_input_ids":unresolved
    });
    if include_gpu_rejection {
        let case = product_case(&policy, GPU_REJECTION_CASE, "nvidia-cuda")?;
        let input = json!({
            "identities":identities, "policy":case, "recipe":gpu_rejection_recipe(), "fixture":fixture,
        });
        plan[GPU_REJECTION_INPUT] = json!({
            "input":input, "input_sha256":sha256(&serde_json::to_vec(&input)?),
            "status":"owner_run_pending"
        });
    }
    Ok(plan)
}

fn read_file(path: &Path, maximum: u64) -> Result<Vec<u8>> {
    ensure!(
        fs::symlink_metadata(path)?.is_file(),
        "Expected ordinary case input data"
    );
    let mut bytes = Vec::new();
    File::open(path)?
        .take(maximum + 1)
        .read_to_end(&mut bytes)?;
    ensure!(
        !bytes.is_empty() && bytes.len() as u64 <= maximum,
        "Case input exceeds its byte limit"
    );
    Ok(bytes)
}

pub(crate) fn authenticate(root: &Path, candidate: &Value, bundle: &Value) -> Result<Value> {
    let input = read_file(&root.join(FILE), MAX_INPUT_BYTES as u64)?;
    let fixtures = read_file(
        &root.join("fixtures/decode-fixtures.json"),
        MAX_FIXTURE_MANIFEST_BYTES as u64,
    )?;
    verify(candidate, bundle, &fixtures, &input)
}

pub(crate) fn verify(
    candidate: &Value,
    bundle: &Value,
    fixtures: &[u8],
    input: &[u8],
) -> Result<Value> {
    ensure!(
        !input.is_empty()
            && input.len() <= MAX_INPUT_BYTES
            && !fixtures.is_empty()
            && fixtures.len() <= MAX_FIXTURE_MANIFEST_BYTES,
        "Protected owner inputs or fixture corpus exceed their byte limits"
    );
    ensure!(
        bundle["owner_case_inputs_sha256"] == sha256(input)
            && bundle["decode_fixtures_sha256"] == sha256(fixtures),
        "The protected case inputs or fixture corpus differ from the preflight manifest"
    );
    let document = decode_json(input)?;
    let fixtures = decode_json(fixtures)?;
    ensure!(
        (fixtures.get(hevc_main8_review::CORPUS_FIELD).is_none()
            && fixtures.get(hevc_main8_review::PRODUCT_EPOCH).is_none()
            && fixtures.get(hevc_main10_review::CORPUS_FIELD).is_none()
            && fixtures.get(hevc_main10_review::PRODUCT_EPOCH).is_none()
            && !av1_review::CONTROLS
                .iter()
                .any(|control| control.present(&fixtures))
            && fixtures.get(lifecycle_review::CORPUS_FIELD).is_none()
            && fixtures.get(PRODUCT_SUMMARY_EPOCH).is_none())
            || (document.get("product_plan_preparation").is_some()
                && document.get(DESKTOP_CPU_INPUT).is_some()),
        "A current owner control requires the current prepared case document"
    );
    let expected = if document.get("product_plan_preparation").is_some() {
        let current = document.get(DESKTOP_CPU_INPUT).is_some();
        let mut expected = if current {
            build(candidate, bundle, &fixtures)?
        } else if document.get(packaged_nvenc::INPUT).is_some() {
            build_nvenc_preparation(candidate, bundle, &fixtures)?
        } else if document.get(NVDEC_RECIPE_VERSION).is_some() {
            build_compact_preparation(candidate, bundle, &fixtures)?
        } else if document.get(NVDEC_INPUTS).is_some() {
            build_expanded_preparation(candidate, bundle, &fixtures)?
        } else {
            build_legacy_preparation(candidate, bundle, &fixtures)?
        };
        if !current && document.get(NATIVE_FRAME_INPUT).is_none() {
            expected
                .as_object_mut()
                .context("Expected protected case inputs")?
                .remove(NATIVE_FRAME_INPUT);
        }
        expected
    } else {
        case_inputs(
            candidate,
            bundle,
            &fixtures,
            document.get(GPU_REJECTION_INPUT).is_some(),
        )?
    };
    ensure!(
        document == expected,
        "Protected case inputs differ from the expected recipe"
    );
    Ok(document)
}
