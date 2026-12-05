//! Check new Main8 preparation and authenticated historical replay.

use crate::owner_case_inputs::{
    self, hevc_main8_review as main8, hevc_main10_review as main10, sha256,
};
use anyhow::{Context, Result, ensure};
use serde_json::{Value, json};

pub(super) fn check(candidate: &Value, bundle: &Value, corpus: &Value) -> Result<()> {
    let mut reviewed = corpus.clone();
    // Use the longest admitted byte count and the full H.264 profile caption.
    reviewed["fixtures"][0]["encoded"]["bytes"] = json!(1_048_576);
    let encoded = json!({"bytes":1_048_576,"sha256":"4".repeat(64)});
    let reflected = "b".repeat(64);
    reviewed[main8::CORPUS_FIELD] =
        main8::cpu_control(&reviewed["fixtures"][0], &encoded, &reflected, &reflected)?;
    reviewed[main10::CORPUS_FIELD] =
        main10::cpu_control(&reviewed["fixtures"][2], &encoded, &reflected, &reflected)?;
    let mut bundle = bundle.clone();
    let legacy_bytes = serde_json::to_vec_pretty(&reviewed)?;
    bundle["decode_fixtures_sha256"] = json!(sha256(&legacy_bytes));
    let previous = owner_case_inputs::build(candidate, &bundle, &reviewed)?;
    let previous_bytes = owner_case_inputs::encode(&previous)?;
    bundle["owner_case_inputs_sha256"] = json!(sha256(&previous_bytes));
    ensure!(
        owner_case_inputs::verify(candidate, &bundle, &legacy_bytes, &previous_bytes)? == previous
            && previous[main8::INPUT].is_object(),
        "The previous Main8 and Main10 archive must retain its original input shape"
    );
    reviewed[main8::PRODUCT_EPOCH] = json!(main8::PRODUCT_VERSION);
    let corpus_bytes = serde_json::to_vec_pretty(&reviewed)?;
    bundle["decode_fixtures_sha256"] = json!(sha256(&corpus_bytes));
    let plan = owner_case_inputs::build(candidate, &bundle, &reviewed)?;
    let input = owner_case_inputs::encode(&plan)?;
    bundle["owner_case_inputs_sha256"] = json!(sha256(&input));
    let rows = plan["product_plan_preparation"]["prepared_cases"]
        .as_array()
        .context("Expected prepared product rows")?;
    let unresolved = plan["unresolved_product_input_ids"]
        .as_array()
        .context("Expected unresolved product inputs")?;
    let prepared = rows.last().context("Expected the protected Main8 row")?;
    ensure!(
        rows.len() == 10
            && unresolved.len() == 11
            && unresolved.iter().all(|id| id != main8::CASE)
            && prepared["id"] == main8::CASE
            && prepared["status"] == "owner_run_pending"
            && prepared["scope"] == "packaged_application"
            && prepared["input_sha256"] != previous[main8::INPUT]["input_sha256"]
            && plan.get(main8::INPUT).is_none()
            && plan[main10::INPUT].is_object()
            && plan["release_qualified"] == false
            && input.len() <= owner_case_inputs::MAX_INPUT_BYTES
            && owner_case_inputs::verify(candidate, &bundle, &corpus_bytes, &input)? == plan,
        "Only the tightly bounded Main8 input may join the prepared inventory"
    );

    let mut forged = plan.clone();
    forged["product_plan_preparation"]["prepared_cases"][9]["input_sha256"] =
        previous[main8::INPUT]["input_sha256"].clone();
    let forged_bytes = owner_case_inputs::encode(&forged)?;
    for changed in [&forged_bytes, &previous_bytes] {
        bundle["owner_case_inputs_sha256"] = json!(sha256(changed));
        ensure!(
            owner_case_inputs::verify(candidate, &bundle, &corpus_bytes, changed).is_err(),
            "A fabricated digest or an earlier case document must fail on the new corpus"
        );
    }

    bundle["owner_case_inputs_sha256"] = json!(sha256(&input));
    for (key, replacement) in [
        (main8::PRODUCT_EPOCH, json!(2)),
        (main8::CORPUS_FIELD, Value::Null),
    ] {
        let mut changed = reviewed.clone();
        changed[key] = replacement;
        let changed = serde_json::to_vec_pretty(&changed)?;
        bundle["decode_fixtures_sha256"] = json!(sha256(&changed));
        ensure!(
            owner_case_inputs::verify(candidate, &bundle, &changed, &input).is_err(),
            "Invalid epoch or missing CPU proof must fail despite matching outer digests"
        );
    }
    Ok(())
}
