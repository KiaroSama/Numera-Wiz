//! Synthetic conformance inputs for the candidate recipe verifier.

use super::{policy, sha256};
use crate::owner_case_inputs::{
    self, CPU_CASE, GPU_REJECTION_CASE, GPU_REJECTION_INPUT, NVDEC_INPUTS, NVDEC_RECIPE_VERSION,
};
use anyhow::{Context, Result, ensure};
use serde_json::{Value, json};
use std::collections::BTreeMap;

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
        "Prepared NVDEC inputs must authenticate within the existing archive budget"
    );
    let expanded = owner_case_inputs::build_expanded_preparation(&candidate, &bundle, &corpus)?;
    check_rows(&plan, &corpus, &expanded)?;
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

fn check_rows(plan: &Value, corpus: &Value, expanded: &Value) -> Result<()> {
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
    ensure!(
        plan[NVDEC_RECIPE_VERSION] == 2
            && inputs.len() == 5
            && prepared.len() == 7
            && pending.len() == 14
            && pending
                .iter()
                .any(|id| id == "application_desktop_startup_cpu_baseline"),
        "Only the five packaged decode routes have new inputs"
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
    }
    ensure!(
        plan["product_plan_preparation"]["identities"]["settings_sha256"]
            == sha256(&serde_json::to_vec(&recipes)?),
        "The preparation index must hash all seven recipes by product case ID"
    );
    Ok(())
}
