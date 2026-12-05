//! Synthetic conformance inputs for the candidate recipe verifier.

use super::{policy, sha256};
use crate::owner_case_inputs::{
    self, CPU_CASE, DESKTOP_CPU_CASE, DESKTOP_CPU_INPUT, GPU_REJECTION_CASE, GPU_REJECTION_INPUT,
    NATIVE_FRAME_INPUT, NVDEC_INPUTS, NVDEC_RECIPE_VERSION, hevc_main8_review, packaged_nvenc,
};
use anyhow::{Context, Result, ensure};
use serde_json::{Value, json};
use std::collections::BTreeMap;

#[path = "nvdec_preparation/hevc_main10.rs"]
mod hevc_main10;
#[path = "nvdec_preparation/hevc_main8_product.rs"]
mod hevc_main8_product;

pub(super) fn self_check() -> Result<()> {
    let candidate = json!({"schema_version":1,"owner_target":{
        "platform":"windows-x64","application_sha256":"a".repeat(64),"profile_sha256":"b".repeat(64),
    }});
    let profiles = ["Constrained Baseline", "Main", "Main 10", "Main", "Main"];
    let fixtures = policy::DECODE_CASES
        .into_iter()
        .zip(profiles)
        .enumerate()
        .map(|(index, ((id, codec, depth), profile))| {
            json!({
                "id":id,"encoded":{"sha256":format!("{:064x}",index + 1),"bytes":123+index},
                "cpu_reference_sha256":format!("{:064x}",index + 6),
                "decoded_bytes":policy::WIDTH*policy::HEIGHT*3/2*policy::FRAMES*depth.div_ceil(8),
                "stream":{
                    "codec_type":"video","codec_name":codec,"profile":profile,
                    "width":policy::WIDTH,"height":policy::HEIGHT,
                    "pix_fmt":if depth == 8 { "yuv420p" } else { "yuv420p10le" },
                    "avg_frame_rate":"24/1","nb_read_packets":policy::FRAMES.to_string(),
                    "color_range":"tv","color_space":"bt709","color_transfer":"bt709","color_primaries":"bt709",
                }
            })
        })
        .collect::<Vec<_>>();
    let mut corpus =
        json!({"schema_version":1,"candidate_sha256":"c".repeat(64),"fixtures":fixtures});
    let bytes = serde_json::to_vec_pretty(&corpus)?;
    let mut bundle = json!({
        "candidate_sha256":"c".repeat(64),"harness_sha256":"f".repeat(64),
        "decode_fixtures_sha256":sha256(&bytes),"device_policy_sha256":"9".repeat(64),
    });
    let plan = owner_case_inputs::build(&candidate, &bundle, &corpus)?;
    let input_bytes = owner_case_inputs::encode(&plan)?;
    bundle["owner_case_inputs_sha256"] = json!(sha256(&input_bytes));
    ensure!(
        input_bytes.len() <= owner_case_inputs::MAX_INPUT_BYTES
            && owner_case_inputs::verify(&candidate, &bundle, &bytes, &input_bytes)? == plan
            && plan["release_qualified"] == false,
        "Prepared GPU inputs must authenticate within the existing archive budget"
    );
    let compact = owner_case_inputs::build_compact_preparation(&candidate, &bundle, &corpus)?;
    let compact_bytes = owner_case_inputs::encode(&compact)?;
    bundle["owner_case_inputs_sha256"] = json!(sha256(&compact_bytes));
    ensure!(
        compact.get(packaged_nvenc::INPUT).is_none()
            && owner_case_inputs::verify(&candidate, &bundle, &bytes, &compact_bytes)? == compact
            && packaged_nvenc::binding(&compact, &sha256(&compact_bytes), &corpus["fixtures"][0])?
                .is_none(),
        "The five-case compact plan must authenticate without an NVENC binding"
    );
    let expanded = owner_case_inputs::build_expanded_preparation(&candidate, &bundle, &corpus)?;
    let previous = owner_case_inputs::build_nvenc_preparation(&candidate, &bundle, &corpus)?;
    let previous_bytes = owner_case_inputs::encode(&previous)?;
    bundle["owner_case_inputs_sha256"] = json!(sha256(&previous_bytes));
    ensure!(
        previous.get(DESKTOP_CPU_INPUT).is_none()
            && owner_case_inputs::verify(&candidate, &bundle, &bytes, &previous_bytes)? == previous,
        "The original eight-case preparation must remain reproducible"
    );
    let recipes = check_rows(&previous, &corpus, &expanded)?;
    check_desktop_case(&candidate, &bundle, &bytes, &plan, &previous, recipes)?;
    check_hevc_main8_control(&candidate, &bundle, &corpus)?;
    hevc_main10::check(&candidate, &bundle, &corpus)?;
    hevc_main8_product::check(&candidate, &bundle, &corpus)?;
    let expanded_bytes = owner_case_inputs::encode(&expanded)?;
    bundle["owner_case_inputs_sha256"] = json!(sha256(&expanded_bytes));
    ensure!(
        expanded.get(NVDEC_RECIPE_VERSION).is_none()
            && expanded[NVDEC_INPUTS]
                .as_object()
                .is_some_and(|rows| rows.len() == 4)
            && owner_case_inputs::verify(&candidate, &bundle, &bytes, &expanded_bytes)? == expanded,
        "The earlier four-case plan must retain its exact expanded format"
    );
    let legacy = owner_case_inputs::build_legacy_preparation(&candidate, &bundle, &corpus)?;
    let legacy_bytes = serde_json::to_vec_pretty(&legacy)?;
    bundle["owner_case_inputs_sha256"] = json!(sha256(&legacy_bytes));
    ensure!(
        legacy.get(NVDEC_INPUTS).is_none()
            && legacy["product_plan_preparation"]["prepared_cases"]
                .as_array()
                .is_some_and(|rows| rows.len() == 2)
            && owner_case_inputs::verify(&candidate, &bundle, &bytes, &legacy_bytes)? == legacy,
        "A previous pinned candidate must retain its exact preparation format"
    );
    let mut changed = plan;
    let mut wrong_nvenc = changed.clone();
    let nvenc = &mut wrong_nvenc[packaged_nvenc::INPUT];
    nvenc["input"]["recipe_sha256"] = json!("a".repeat(64));
    nvenc["input_sha256"] = json!(sha256(&serde_json::to_vec(&nvenc["input"])?));
    let wrong_nvenc = owner_case_inputs::encode(&wrong_nvenc)?;
    bundle["owner_case_inputs_sha256"] = json!(sha256(&wrong_nvenc));
    ensure!(
        owner_case_inputs::verify(&candidate, &bundle, &bytes, &wrong_nvenc).is_err(),
        "The H.264 NVENC recipe must reject a substituted digest"
    );
    let wrong_recipe =
        changed[NVDEC_INPUTS]["application_nvdec_av1_8bit"]["input"]["recipe_sha256"].clone();
    let replacement = &mut changed[NVDEC_INPUTS]["application_nvdec_av1_10bit"];
    replacement["input"]["recipe_sha256"] = wrong_recipe;
    replacement["input_sha256"] = json!(sha256(&serde_json::to_vec(&replacement["input"])?));
    let altered = serde_json::to_vec(&changed)?;
    bundle["owner_case_inputs_sha256"] = json!(sha256(&altered));
    ensure!(
        owner_case_inputs::verify(&candidate, &bundle, &bytes, &altered).is_err(),
        "A different application recipe cannot authenticate with a replacement digest"
    );
    corpus["fixtures"][4]["stream"]["pix_fmt"] = json!("yuv420p");
    ensure!(
        owner_case_inputs::build(&candidate, &bundle, &corpus).is_err(),
        "The Main 10 recipe must reject a substituted 8-bit fixture"
    );
    corpus["fixtures"]
        .as_array_mut()
        .context("Expected fixture rows")?
        .remove(4);
    ensure!(
        owner_case_inputs::build(&candidate, &bundle, &corpus).is_err(),
        "Current candidate preparation requires all five admitted fixture rows"
    );
    Ok(())
}

fn check_hevc_main8_control(candidate: &Value, bundle: &Value, corpus: &Value) -> Result<()> {
    let mut current = corpus.clone();
    let fixture = &corpus["fixtures"][0];
    let mirrored = "b".repeat(64);
    let observation = hevc_main8_review::cpu_control(
        fixture,
        &json!({"bytes":497,"sha256":"4".repeat(64)}),
        &mirrored,
        &mirrored,
    )?;
    current[hevc_main8_review::CORPUS_FIELD] = observation;
    let current_bytes = serde_json::to_vec_pretty(&current)?;
    let mut current_bundle = bundle.clone();
    current_bundle["decode_fixtures_sha256"] = json!(sha256(&current_bytes));
    let plan = owner_case_inputs::build(candidate, &current_bundle, &current)?;
    let plan_bytes = owner_case_inputs::encode(&plan)?;
    current_bundle["owner_case_inputs_sha256"] = json!(sha256(&plan_bytes));
    let legacy = owner_case_inputs::build(candidate, &current_bundle, corpus)?;
    let mut without_supplement = plan.clone();
    ensure!(
        without_supplement
            .as_object_mut()
            .context("Expected protected input object")?
            .remove(hevc_main8_review::INPUT)
            .is_some()
            && without_supplement == legacy
            && plan["product_plan_preparation"]["prepared_cases"]
                .as_array()
                .is_some_and(|rows| rows.len() == 9)
            && plan["unresolved_product_input_ids"].as_array().is_some_and(
                |rows| rows.len() == 12 && rows.iter().any(|id| id == hevc_main8_review::CASE)
            )
            && plan["release_qualified"] == false
            && owner_case_inputs::verify(candidate, &current_bundle, &current_bytes, &plan_bytes)?
                == plan,
        "The CPU control must authenticate within the fixed archive and leave product inputs unchanged"
    );
    let mut forged_digest = plan.clone();
    forged_digest[hevc_main8_review::INPUT]["input_sha256"] = json!("c".repeat(64));
    for substituted in [
        without_supplement,
        forged_digest,
        owner_case_inputs::build_legacy_preparation(candidate, &current_bundle, &current)?,
    ] {
        let altered = owner_case_inputs::encode(&substituted)?;
        current_bundle["owner_case_inputs_sha256"] = json!(sha256(&altered));
        ensure!(
            owner_case_inputs::verify(candidate, &current_bundle, &current_bytes, &altered)
                .is_err(),
            "Missing or substituted HEVC CPU input must not authenticate with a replaced digest"
        );
    }
    for (pointer, replacement) in [
        ("/clock/presentation_ticks/2", json!(84)),
        ("/source/encoded_sha256", json!("5".repeat(64))),
        ("/output/cpu_decoded_sha256", json!("6".repeat(64))),
    ] {
        let mut forged = current.clone();
        *forged[hevc_main8_review::CORPUS_FIELD]
            .pointer_mut(pointer)
            .context("Missing CPU proof field")? = replacement;
        let forged_bytes = serde_json::to_vec_pretty(&forged)?;
        current_bundle["decode_fixtures_sha256"] = json!(sha256(&forged_bytes));
        current_bundle["owner_case_inputs_sha256"] = json!(sha256(&plan_bytes));
        ensure!(
            owner_case_inputs::build(candidate, &current_bundle, &forged).is_err()
                && owner_case_inputs::verify(
                    candidate,
                    &current_bundle,
                    &forged_bytes,
                    &plan_bytes
                )
                .is_err(),
            "The altered CPU trace must not authenticate after recomputing outer checksums"
        );
    }
    Ok(())
}

fn check_rows(
    plan: &Value,
    corpus: &Value,
    expanded: &Value,
) -> Result<BTreeMap<&'static str, Value>> {
    let prepared = plan["product_plan_preparation"]["prepared_cases"]
        .as_array()
        .context("Expected prepared product rows")?;
    let pending = plan["unresolved_product_input_ids"]
        .as_array()
        .context("Expected pending product rows")?;
    let fixtures = corpus["fixtures"]
        .as_array()
        .context("Expected fixture rows")?;
    let inputs = plan[NVDEC_INPUTS]
        .as_object()
        .context("Expected NVDEC inputs")?;
    let plan_digest = sha256(&owner_case_inputs::encode(plan)?);
    ensure!(
        plan[NVDEC_RECIPE_VERSION] == 2
            && inputs.len() == 5
            && prepared.len() == 8
            && pending.len() == 13
            && pending
                .iter()
                .any(|id| id == "application_desktop_startup_cpu_baseline"),
        "The five packaged decode routes and one encode route have new inputs"
    );
    let mut recipes = BTreeMap::from([
        (CPU_CASE, plan["cpu_reference"]["input"]["recipe"].clone()),
        (
            GPU_REJECTION_CASE,
            plan[GPU_REJECTION_INPUT]["input"]["recipe"].clone(),
        ),
    ]);
    let identities = sha256(&serde_json::to_vec(
        &plan["cpu_reference"]["input"]["identities"],
    )?);
    for case in policy::PACKAGED_NVDEC_CASES {
        let row = &inputs[case.product_case_id];
        let input = &row["input"];
        let fixture = fixtures
            .iter()
            .find(|fixture| fixture["id"] == case.fixture_id)
            .context("Expected fixed fixture")?;
        let previous = &expanded[NVDEC_INPUTS];
        let recipe = if case.fixture_id == "av1_10bit" {
            let mut recipe = previous["application_nvdec_av1_8bit"]["input"]["recipe"].clone();
            recipe["observation_id"] = json!("application_nvdec_av1_main_10bit_first_frame");
            recipe["parameters"]["compute"]["profile"] = json!("av1_nvdec_main_10bit_matroska");
            recipe["expected"]["decoded_surface"] = json!("cuda_p010le");
            recipe["expected"]["graph_sha256"] =
                json!("c58898e49be29878692b1726c4f3e955e6311bd9a4dc242f010bde45ec0bd2b1");
            recipe
        } else {
            previous[case.product_case_id]["input"]["recipe"].clone()
        };
        ensure!(
            row["status"] == "owner_run_pending"
                && input["identities_sha256"] == identities
                && input["fixture"]["record_sha256"] == sha256(&serde_json::to_vec(fixture)?)
                && input["recipe_sha256"] == sha256(&serde_json::to_vec(&recipe)?)
                && input.get("recipe").is_none()
                && row["input_sha256"] == sha256(&serde_json::to_vec(input)?)
                && prepared
                    .iter()
                    .any(|entry| entry["id"] == case.product_case_id
                        && entry["backend"] == "nvidia-nvdec"
                        && entry["input_sha256"] == row["input_sha256"])
                && pending.iter().all(|id| id != case.product_case_id),
            "The prepared NVDEC row must bind the exact recipe and fixture without credit"
        );
        ensure!(
            recipes.insert(case.product_case_id, recipe).is_none(),
            "A prepared NVDEC recipe cannot replace another recipe"
        );
        let binding =
            owner_case_inputs::packaged_nvdec_binding(plan, &plan_digest, &case, fixture)?;
        ensure!(
            binding
                == Some(json!({
                    "id":case.product_case_id,"scope":"packaged_application",
                    "input_sha256":row["input_sha256"],"owner_case_inputs_sha256":plan_digest,
                })),
            "The observed NVDEC case does not identify the prepared product input"
        );
        let mut changed = fixture.clone();
        changed["cpu_reference_sha256"] = json!("b".repeat(64));
        ensure!(
            owner_case_inputs::packaged_nvdec_binding(plan, &plan_digest, &case, &changed).is_err(),
            "Changed fixture data cannot retain a prepared product binding"
        );
    }
    let nvenc = &plan[packaged_nvenc::INPUT];
    let mut wrong_reference = fixtures[0].clone();
    wrong_reference["cpu_reference_sha256"] = json!("b".repeat(64));
    ensure!(
        nvenc["status"] == "owner_run_pending"
            && nvenc["input"]["fixture"]["cpu_reference_sha256"]
                == fixtures[0]["cpu_reference_sha256"]
            && nvenc["input"]["identities_sha256"] == identities
            && prepared.iter().any(|row| row["id"] == packaged_nvenc::CASE
                && row["backend"] == "nvidia-nvenc"
                && row["input_sha256"] == nvenc["input_sha256"])
            && pending.iter().all(|id| id != packaged_nvenc::CASE)
            && packaged_nvenc::binding(plan, &plan_digest, &fixtures[0])?
                == Some(json!({
                    "id":packaged_nvenc::CASE,"scope":"packaged_application",
                    "input_sha256":nvenc["input_sha256"],"owner_case_inputs_sha256":plan_digest,
                }))
            && packaged_nvenc::binding(plan, &plan_digest, &wrong_reference).is_err(),
        "The prepared H.264 encode must bind the exact fixture and CPU reference"
    );
    recipes.insert(packaged_nvenc::CASE, packaged_nvenc::recipe());
    ensure!(
        plan["product_plan_preparation"]["identities"]["settings_sha256"]
            == sha256(&serde_json::to_vec(&recipes)?),
        "The preparation index must hash all eight recipes by product case ID"
    );
    Ok(recipes)
}

fn check_desktop_case(
    candidate: &Value,
    bundle: &Value,
    corpus: &[u8],
    plan: &Value,
    previous: &Value,
    mut recipes: BTreeMap<&'static str, Value>,
) -> Result<()> {
    let desktop = &plan[DESKTOP_CPU_INPUT];
    let input = &desktop["input"];
    let recipe = &input["recipe"];
    let window = &plan["supplemental_native_window"];
    let cpu = &plan["cpu_reference"];
    let prepared = plan["product_plan_preparation"]["prepared_cases"]
        .as_array()
        .context("Expected prepared product rows")?;
    let legacy_rows = previous["product_plan_preparation"]["prepared_cases"]
        .as_array()
        .context("Expected original prepared product rows")?;
    let pending = plan["unresolved_product_input_ids"]
        .as_array()
        .context("Expected unresolved owner rows")?;
    ensure!(
        desktop["id"] == DESKTOP_CPU_CASE
            && desktop["status"] == "owner_run_pending"
            && desktop["input_sha256"] == sha256(&serde_json::to_vec(input)?)
            && input["identities_sha256"]
                == sha256(&serde_json::to_vec(&window["input"]["identities"])?)
            && recipe["schema_version"] == 1
            && recipe["owner_preflight_schema_version"] == 2
            && recipe["distinct_private_owner_roots"] == true
            && recipe["native_window"]["case_id"] == window["id"]
            && recipe["native_window"]["input_sha256"] == window["input_sha256"]
            && recipe["native_window"]["recipe_sha256"]
                == sha256(&serde_json::to_vec(&window["input"]["recipe"])?)
            && recipe["cpu_reference"]["case_id"] == CPU_CASE
            && recipe["cpu_reference"]["input_sha256"] == cpu["input_sha256"]
            && recipe["cpu_reference"]["recipe_sha256"]
                == sha256(&serde_json::to_vec(&cpu["input"]["recipe"])?)
            && window == &previous["supplemental_native_window"]
            && cpu == &previous["cpu_reference"]
            && plan["settings_sha256"] == previous["settings_sha256"]
            && plan["release_qualified"] == false
            && prepared.len() == 9
            && prepared.starts_with(legacy_rows)
            && pending.len() == 12
            && pending.iter().all(|id| id != DESKTOP_CPU_CASE)
            && prepared.last().is_some_and(|row| {
                row["id"] == DESKTOP_CPU_CASE
                    && row["surface"] == "native-gui"
                    && row["backend"] == "software"
                    && row["platform"] == "windows-x64"
                    && row["scope"] == "packaged_application"
                    && row["input_sha256"] == desktop["input_sha256"]
            }),
        "The desktop recipe must add one exact software case alongside the original eight inputs"
    );
    recipes.insert(DESKTOP_CPU_CASE, recipe.clone());
    ensure!(
        plan["product_plan_preparation"]["identities"]["settings_sha256"]
            == sha256(&serde_json::to_vec(&recipes)?),
        "The new preparation index must bind all exact product recipes"
    );

    let mut altered_bundle = bundle.clone();
    let mut substituted = plan.clone();
    let changed = &mut substituted[DESKTOP_CPU_INPUT];
    changed["input"]["recipe"]["native_window"] = recipe["cpu_reference"].clone();
    let altered_input = sha256(&serde_json::to_vec(&changed["input"])?);
    changed["input_sha256"] = json!(altered_input);
    recipes.insert(DESKTOP_CPU_CASE, changed["input"]["recipe"].clone());
    substituted["product_plan_preparation"]["prepared_cases"][8]["input_sha256"] =
        json!(altered_input);
    substituted["product_plan_preparation"]["identities"]["settings_sha256"] =
        json!(sha256(&serde_json::to_vec(&recipes)?));
    let bytes = owner_case_inputs::encode(&substituted)?;
    altered_bundle["owner_case_inputs_sha256"] = json!(sha256(&bytes));
    ensure!(
        owner_case_inputs::verify(candidate, &altered_bundle, corpus, &bytes).is_err(),
        "A rewritten hash cannot authenticate the wrong desktop leaf"
    );
    let mut missing_frame = plan.clone();
    missing_frame
        .as_object_mut()
        .context("Expected the current prepared input object")?
        .remove(NATIVE_FRAME_INPUT);
    let bytes = owner_case_inputs::encode(&missing_frame)?;
    altered_bundle["owner_case_inputs_sha256"] = json!(sha256(&bytes));
    ensure!(
        owner_case_inputs::verify(candidate, &altered_bundle, corpus, &bytes).is_err(),
        "The current prepared plan must retain its exact canonical sections"
    );
    let mut oversized = owner_case_inputs::encode(plan)?;
    oversized.resize(owner_case_inputs::MAX_INPUT_BYTES + 1, b' ');
    altered_bundle["owner_case_inputs_sha256"] = json!(sha256(&oversized));
    ensure!(
        owner_case_inputs::verify(candidate, &altered_bundle, corpus, &oversized).is_err(),
        "The protected input verifier must reject over-limit bytes with a matching checksum"
    );
    Ok(())
}
