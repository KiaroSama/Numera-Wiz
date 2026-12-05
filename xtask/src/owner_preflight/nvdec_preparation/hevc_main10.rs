//! Exercise protected Main10 input replay in the existing preflight self-check.

use crate::owner_case_inputs::{
    self, hevc_main8_review as main8, hevc_main10_review as main10, sha256,
};
use anyhow::{Context, Result, ensure};
use serde_json::{Value, json};

pub(super) fn check(candidate: &Value, bundle: &Value, corpus: &Value) -> Result<()> {
    let encoded = json!({"bytes":497,"sha256":"4".repeat(64)});
    let reflected = "b".repeat(64);
    let mut historical = corpus.clone();
    historical[main8::CORPUS_FIELD] =
        main8::cpu_control(&corpus["fixtures"][0], &encoded, &reflected, &reflected)?;
    let historical_bytes = serde_json::to_vec_pretty(&historical)?;
    let mut bundle = bundle.clone();
    bundle["decode_fixtures_sha256"] = json!(sha256(&historical_bytes));
    let before = owner_case_inputs::build(candidate, &bundle, &historical)?;
    let before_bytes = owner_case_inputs::encode(&before)?;
    bundle["owner_case_inputs_sha256"] = json!(sha256(&before_bytes));
    ensure!(
        owner_case_inputs::verify(candidate, &bundle, &historical_bytes, &before_bytes)? == before
            && before.get(main10::INPUT).is_none(),
        "Historical Main8 archives must authenticate without the Main10 input"
    );

    let mut current = historical.clone();
    current[main10::CORPUS_FIELD] =
        main10::cpu_control(&corpus["fixtures"][2], &encoded, &reflected, &reflected)?;
    let current_bytes = serde_json::to_vec_pretty(&current)?;
    bundle["decode_fixtures_sha256"] = json!(sha256(&current_bytes));
    let plan = owner_case_inputs::build(candidate, &bundle, &current)?;
    let plan_bytes = owner_case_inputs::encode(&plan)?;
    bundle["owner_case_inputs_sha256"] = json!(sha256(&plan_bytes));
    let mut without_supplement = plan.clone();
    let supplement = without_supplement
        .as_object_mut()
        .context("Expected protected Main10 case input")?
        .remove(main10::INPUT)
        .context("Missing supplemental Main10 binding")?;
    ensure!(
        supplement["schema_version"] == 1
            && without_supplement == owner_case_inputs::build(candidate, &bundle, &historical)?
            && plan["product_plan_preparation"]["prepared_cases"]
                .as_array()
                .is_some_and(|rows| rows.len() == 9)
            && plan["unresolved_product_input_ids"]
                .as_array()
                .is_some_and(|rows| {
                    rows.len() == 12 && rows.iter().any(|id| id == main10::CASE)
                })
            && plan["release_qualified"] == false
            && owner_case_inputs::verify(candidate, &bundle, &current_bytes, &plan_bytes)? == plan,
        "The Main10 binding must authenticate without changing product qualification"
    );

    let mut forged_plan = plan.clone();
    forged_plan[main10::INPUT] = plan[main8::INPUT].clone();
    let mut main10_only = current.clone();
    main10_only
        .as_object_mut()
        .context("Expected fixture corpus")?
        .remove(main8::CORPUS_FIELD);
    let previous = owner_case_inputs::build_legacy_preparation(candidate, &bundle, &main10_only)?;
    let main10_only_bytes = serde_json::to_vec_pretty(&main10_only)?;
    for (case_inputs, fixtures) in [
        (without_supplement, &current_bytes),
        (forged_plan, &current_bytes),
        (previous, &main10_only_bytes),
    ] {
        let changed = owner_case_inputs::encode(&case_inputs)?;
        bundle["decode_fixtures_sha256"] = json!(sha256(fixtures));
        bundle["owner_case_inputs_sha256"] = json!(sha256(&changed));
        ensure!(
            owner_case_inputs::verify(candidate, &bundle, fixtures, &changed).is_err(),
            "Missing, substituted or legacy Main10 input must be refused"
        );
    }

    bundle["owner_case_inputs_sha256"] = json!(sha256(&plan_bytes));
    for (pointer, replacement) in [
        ("/frames/pixel_format", json!("yuv420p")),
        ("/frames/uses_low_sample_bits", json!(false)),
        ("/clock/presentation_ticks/2", json!(84)),
        ("/source/encoded_sha256", json!("5".repeat(64))),
        ("/output/cpu_decoded_sha256", json!("6".repeat(64))),
    ] {
        let mut forged = current.clone();
        *forged[main10::CORPUS_FIELD]
            .pointer_mut(pointer)
            .context("Missing Main10 proof field")? = replacement;
        let forged_bytes = serde_json::to_vec_pretty(&forged)?;
        bundle["decode_fixtures_sha256"] = json!(sha256(&forged_bytes));
        ensure!(
            owner_case_inputs::build(candidate, &bundle, &forged).is_err()
                && owner_case_inputs::verify(candidate, &bundle, &forged_bytes, &plan_bytes)
                    .is_err(),
            "The altered Main10 proof must be refused after recomputing outer checksums"
        );
    }
    Ok(())
}
