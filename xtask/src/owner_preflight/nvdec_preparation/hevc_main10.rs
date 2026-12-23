//! Exercise protected Main10 input replay in the existing preflight self-check.

use crate::owner_case_inputs::{
    self, COMPACT_PRODUCT_SUMMARY, PRODUCT_SUMMARY_EPOCH, av1_review as av1,
    hevc_main8_review as main8, hevc_main10_review as main10, packaged_nvenc, sha256,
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
    check_product(candidate, &bundle, current)
}

fn check_product(candidate: &Value, bundle: &Value, mut corpus: Value) -> Result<()> {
    let mut bundle = bundle.clone();
    corpus["fixtures"][0]["encoded"]["bytes"] = json!(1_048_576);
    corpus["fixtures"][2]["encoded"]["bytes"] = json!(1_048_576);
    let encoded = json!({"bytes":1_048_576,"sha256":"4".repeat(64)});
    let reflected = "b".repeat(64);
    corpus[main8::CORPUS_FIELD] =
        main8::cpu_control(&corpus["fixtures"][0], &encoded, &reflected, &reflected)?;
    corpus[main10::CORPUS_FIELD] =
        main10::cpu_control(&corpus["fixtures"][2], &encoded, &reflected, &reflected)?;
    corpus[main8::PRODUCT_EPOCH] = json!(main8::PRODUCT_VERSION);
    let previous_corpus = serde_json::to_vec_pretty(&corpus)?;
    bundle["decode_fixtures_sha256"] = json!(sha256(&previous_corpus));
    let previous = owner_case_inputs::build(candidate, &bundle, &corpus)?;
    let previous_bytes = owner_case_inputs::encode(&previous)?;
    bundle["owner_case_inputs_sha256"] = json!(sha256(&previous_bytes));
    let previous_plan = &previous["product_plan_preparation"];
    ensure!(
        previous_plan["prepared_cases"]
            .as_array()
            .is_some_and(|rows| rows.len() == 10 && rows[9]["id"] == main8::CASE)
            && previous["unresolved_product_input_ids"]
                .as_array()
                .is_some_and(|ids| ids.len() == 11 && ids.iter().any(|id| id == main10::CASE))
            && previous[main10::INPUT].is_object()
            && owner_case_inputs::verify(candidate, &bundle, &previous_corpus, &previous_bytes)?
                == previous,
        "The Main8-only product archive must still replay with its supplemental Main10 input"
    );

    corpus[main10::PRODUCT_EPOCH] = json!(main10::PRODUCT_VERSION);
    let corpus_bytes = serde_json::to_vec_pretty(&corpus)?;
    bundle["decode_fixtures_sha256"] = json!(sha256(&corpus_bytes));
    let current = owner_case_inputs::build(candidate, &bundle, &corpus)?;
    let current_bytes = owner_case_inputs::encode(&current)?;
    bundle["owner_case_inputs_sha256"] = json!(sha256(&current_bytes));
    let plan = &current["product_plan_preparation"];
    let rows = plan["prepared_cases"]
        .as_array()
        .context("Expected prepared product rows")?;
    let prepared = rows
        .last()
        .context("Missing the prepared HEVC Main10 input")?;
    ensure!(
        rows.len() == 11
            && rows[9]["id"] == main8::CASE
            && prepared["id"] == main10::CASE
            && prepared["required"] == true
            && prepared["suite"] == "owner-gpu-qualification"
            && prepared["platform"] == "windows-x64"
            && prepared["surface"] == "cli"
            && prepared["backend"] == "nvidia-nvenc"
            && prepared["scope"] == "packaged_application"
            && prepared["status"] == "owner_run_pending"
            && prepared["input_sha256"] != previous[main10::INPUT]["input_sha256"]
            && current["unresolved_product_input_ids"]
                .as_array()
                .is_some_and(|ids| ids.len() == 10 && ids.iter().all(|id| id != main10::CASE))
            && current.get(main10::INPUT).is_none()
            && plan.get("case_policy_sha256").is_none()
            && previous_plan["case_policy_sha256"].is_string()
            && current["cpu_reference"]["input"]["identities"]["product_case_policy_sha256"]
                == previous_plan["case_policy_sha256"]
            && current["release_qualified"] == false
            && current_bytes.len() <= owner_case_inputs::MAX_INPUT_BYTES
            && owner_case_inputs::verify(candidate, &bundle, &corpus_bytes, &current_bytes)?
                == current,
        "Main10 must join the bounded prepared inventory with owner execution pending"
    );

    let mut substituted = current.clone();
    substituted["product_plan_preparation"]["prepared_cases"][10]["input_sha256"] =
        previous[main10::INPUT]["input_sha256"].clone();
    let substituted_bytes = owner_case_inputs::encode(&substituted)?;
    for changed in [&substituted_bytes, &previous_bytes] {
        bundle["owner_case_inputs_sha256"] = json!(sha256(changed));
        ensure!(
            owner_case_inputs::verify(candidate, &bundle, &corpus_bytes, changed).is_err(),
            "The current Main10 corpus must refuse an earlier input or a substituted digest"
        );
    }

    bundle["owner_case_inputs_sha256"] = json!(sha256(&current_bytes));
    for (key, replacement) in [
        (main10::PRODUCT_EPOCH, json!(2)),
        (main10::CORPUS_FIELD, Value::Null),
        (main8::PRODUCT_EPOCH, Value::Null),
    ] {
        let mut changed = corpus.clone();
        changed[key] = replacement;
        let changed_bytes = serde_json::to_vec_pretty(&changed)?;
        bundle["decode_fixtures_sha256"] = json!(sha256(&changed_bytes));
        ensure!(
            owner_case_inputs::verify(candidate, &bundle, &changed_bytes, &current_bytes).is_err(),
            "The Main10 input must refuse an invalid version or missing protected proof"
        );
    }
    check_compact_summary(candidate, bundle, corpus, &current_bytes)
}

fn check_compact_summary(
    candidate: &Value,
    mut bundle: Value,
    mut corpus: Value,
    full: &[u8],
) -> Result<()> {
    corpus[PRODUCT_SUMMARY_EPOCH] = json!(COMPACT_PRODUCT_SUMMARY);
    let fixtures = serde_json::to_vec_pretty(&corpus)?;
    bundle["decode_fixtures_sha256"] = json!(sha256(&fixtures));
    let compact = owner_case_inputs::build(candidate, &bundle, &corpus)?;
    let compact_bytes = owner_case_inputs::encode(&compact)?;
    bundle["owner_case_inputs_sha256"] = json!(sha256(&compact_bytes));
    let summary = &compact["product_plan_preparation"];
    ensure!(
        summary["schema_version"] == COMPACT_PRODUCT_SUMMARY
            && summary["case_scope"] == "packaged_application"
            && summary["case_status"] == "owner_run_pending"
            && summary["case_policy_sha256"]
                == compact["cpu_reference"]["input"]["identities"]["product_case_policy_sha256"]
            && summary["prepared_cases"].as_array().is_some_and(|rows| {
                rows.len() == 11
                    && rows
                        .iter()
                        .all(|row| row.as_object().is_some_and(|fields| fields.len() == 2))
            })
            && compact_bytes.len() < full.len()
            && owner_case_inputs::verify(candidate, &bundle, &fixtures, &compact_bytes)? == compact,
        "V2 must preserve the original prepared inventory with compact pending rows"
    );
    let h264 = &corpus["fixtures"][0];
    let binding = packaged_nvenc::binding(&compact, &sha256(&compact_bytes), h264)?
        .context("Missing compact H.264 product binding")?;
    let nvdec = owner_case_inputs::packaged_nvdec_binding(
        &compact,
        &sha256(&compact_bytes),
        &crate::preflight_contract::PACKAGED_NVDEC_CASES[0],
        h264,
    )?
    .context("Missing compact H.264 NVDEC product binding")?;
    ensure!(
        binding["scope"] == "packaged_application" && nvdec["scope"] == binding["scope"],
        "Current packaged observations must bind the inherited product scope"
    );
    bundle["owner_case_inputs_sha256"] = json!(sha256(full));
    ensure!(
        owner_case_inputs::verify(candidate, &bundle, &fixtures, full).is_err(),
        "A compact corpus must refuse the historical full row format"
    );

    let [av1_main8, _] = av1::CONTROLS;
    let mirror = "b".repeat(64);
    corpus[av1_main8.corpus_field] =
        av1::cpu_control(av1_main8, &corpus["fixtures"][3], &mirror, &mirror)?;
    corpus[av1_main8.product_epoch] = json!(av1::PRODUCT_VERSION);
    let fixtures = serde_json::to_vec_pretty(&corpus)?;
    bundle["decode_fixtures_sha256"] = json!(sha256(&fixtures));
    let with_av1 = owner_case_inputs::build(candidate, &bundle, &corpus)?;
    let archive = owner_case_inputs::encode(&with_av1)?;
    bundle["owner_case_inputs_sha256"] = json!(sha256(&archive));
    let av1_rows = with_av1["product_plan_preparation"]["prepared_cases"]
        .as_array()
        .context("Missing compact AV1 prepared inventory")?;
    ensure!(
        av1_rows.len() == 12
            && av1_rows[11]["id"] == av1_main8.case_id
            && av1_rows[11]["input_sha256"].is_string()
            && with_av1["unresolved_product_input_ids"]
                .as_array()
                .is_some_and(|ids| ids.len() == 9 && ids.iter().all(|id| id != av1_main8.case_id))
            && with_av1["release_qualified"] == false
            && archive.len() < full.len()
            && owner_case_inputs::verify(candidate, &bundle, &fixtures, &archive)? == with_av1,
        "The reviewed AV1 Main8 input must join V2 only while owner execution is pending"
    );
    for (field, altered) in [
        ("case_scope", json!("hardware_component")),
        ("case_status", json!("supported_and_passed")),
    ] {
        let mut forged = with_av1.clone();
        forged["product_plan_preparation"][field] = altered;
        let changed = owner_case_inputs::encode(&forged)?;
        bundle["owner_case_inputs_sha256"] = json!(sha256(&changed));
        ensure!(
            owner_case_inputs::verify(candidate, &bundle, &fixtures, &changed).is_err(),
            "The compact preparation must reject substituted scope or success status"
        );
    }
    let mut altered_mirror = corpus[av1_main8.corpus_field].clone();
    altered_mirror["mirror"]["software_filter_sha256"] = json!("7".repeat(64));
    bundle["owner_case_inputs_sha256"] = json!(sha256(&archive));
    for (key, altered) in [
        (PRODUCT_SUMMARY_EPOCH, json!(1)),
        (av1_main8.product_epoch, json!(2)),
        (av1_main8.corpus_field, Value::Null),
        (av1_main8.corpus_field, altered_mirror),
    ] {
        let mut forged = corpus.clone();
        forged[key] = altered;
        let forged_bytes = serde_json::to_vec_pretty(&forged)?;
        bundle["decode_fixtures_sha256"] = json!(sha256(&forged_bytes));
        ensure!(
            owner_case_inputs::verify(candidate, &bundle, &forged_bytes, &archive).is_err(),
            "The compact reader must refuse forged version or missing CPU proof"
        );
    }
    check_summary_bindings(full, &with_av1, &corpus["fixtures"][0])?;
    check_av1_main10(candidate, &bundle, &corpus, &archive)?;
    let oversized = {
        let mut bytes = archive;
        bytes.resize(owner_case_inputs::MAX_INPUT_BYTES + 1, b' ');
        bytes
    };
    bundle["decode_fixtures_sha256"] = json!(sha256(&fixtures));
    bundle["owner_case_inputs_sha256"] = json!(sha256(&oversized));
    ensure!(
        owner_case_inputs::verify(candidate, &bundle, &fixtures, &oversized).is_err(),
        "The compact reader must retain the existing raw archive byte limit"
    );
    Ok(())
}

fn check_summary_bindings(full: &[u8], compact: &Value, fixture: &Value) -> Result<()> {
    let bindings = |inputs: &Value| -> Result<()> {
        let digest = sha256(&serde_json::to_vec(inputs)?);
        let nvenc = packaged_nvenc::binding(inputs, &digest, fixture)?
            .context("Missing H.264 NVENC summary binding")?;
        let nvdec = owner_case_inputs::packaged_nvdec_binding(
            inputs,
            &digest,
            &crate::preflight_contract::PACKAGED_NVDEC_CASES[0],
            fixture,
        )?
        .context("Missing H.264 NVDEC summary binding")?;
        ensure!(
            nvenc["scope"] == "packaged_application" && nvdec["scope"] == nvenc["scope"],
            "Prepared owner bindings must use the packaged application scope"
        );
        Ok(())
    };
    let mut historical: Value = serde_json::from_slice(full)?;
    bindings(&historical)?;
    ensure!(
        historical["product_plan_preparation"]
            .as_object_mut()
            .context("Missing historical owner summary")?
            .remove("schema_version")
            == Some(json!(1)),
        "The historic fixture must use explicit V1 before testing omission"
    );
    bindings(&historical)?;
    bindings(compact)?;
    for version in [Value::Null, json!("2"), json!(3), json!(-1)] {
        let mut forged = compact.clone();
        forged["product_plan_preparation"]["schema_version"] = version;
        let digest = sha256(&serde_json::to_vec(&forged)?);
        ensure!(
            packaged_nvenc::binding(&forged, &digest, fixture).is_err()
                && owner_case_inputs::packaged_nvdec_binding(
                    &forged,
                    &digest,
                    &crate::preflight_contract::PACKAGED_NVDEC_CASES[0],
                    fixture,
                )
                .is_err(),
            "An explicit malformed or unknown summary version must refuse both product bindings"
        );
    }
    Ok(())
}

fn check_av1_main10(
    candidate: &Value,
    bundle: &Value,
    corpus: &Value,
    main8_archive: &[u8],
) -> Result<()> {
    let [main8, main10] = av1::CONTROLS;
    for (control, expected) in [
        (main8, "hflip,setsar=1/1:max=65535,format=nv12,hwupload"),
        (main10, "hflip,setsar=1/1:max=65535,format=p010le,hwupload"),
    ] {
        ensure!(
            av1::reviewed_argument_pairs(control)
                .iter()
                .filter(|pair| pair[0] == "-filter:v")
                .map(|pair| pair[1].as_str())
                .eq([expected]),
            "The reviewed AV1 upload must match its exact coded depth"
        );
    }
    let mut corpus = corpus.clone();
    let mut bundle = bundle.clone();
    let mirror = "b".repeat(64);
    ensure!(
        av1::cpu_control(main10, &corpus["fixtures"][3], &mirror, &mirror).is_err(),
        "A Main8 fixture cannot certify AV1 Main10"
    );
    corpus[main10.corpus_field] =
        av1::cpu_control(main10, &corpus["fixtures"][4], &mirror, &mirror)?;
    corpus[main10.product_epoch] = json!(av1::PRODUCT_VERSION);
    let fixtures = serde_json::to_vec_pretty(&corpus)?;
    bundle["decode_fixtures_sha256"] = json!(sha256(&fixtures));
    let inputs = owner_case_inputs::build(candidate, &bundle, &corpus)?;
    let archive = owner_case_inputs::encode(&inputs)?;
    bundle["owner_case_inputs_sha256"] = json!(sha256(&archive));
    ensure!(
        inputs["product_plan_preparation"]["prepared_cases"]
            .as_array()
            .is_some_and(|rows| {
                rows.len() == 13
                    && rows[11]["id"] == main8.case_id
                    && rows[12]["id"] == main10.case_id
                    && rows[12]["input_sha256"].is_string()
            })
            && inputs["unresolved_product_input_ids"]
                .as_array()
                .is_some_and(|ids| ids.len() == 8 && ids.iter().all(|id| id != main10.case_id))
            && inputs["product_plan_preparation"]["case_status"] == "owner_run_pending"
            && inputs["release_qualified"] == false
            && owner_case_inputs::verify(candidate, &bundle, &fixtures, &archive)? == inputs,
        "Both AV1 owner cases must replay under the compact pending summary"
    );
    corpus[main10.corpus_field]["frames"]["pixel_format"] = json!("yuv420p");
    let forged = serde_json::to_vec_pretty(&corpus)?;
    bundle["decode_fixtures_sha256"] = json!(sha256(&forged));
    ensure!(
        owner_case_inputs::verify(candidate, &bundle, &forged, &archive).is_err(),
        "An 8-bit CPU mirror description cannot authenticate the Main10 input"
    );
    bundle["decode_fixtures_sha256"] = json!(sha256(&fixtures));
    bundle["owner_case_inputs_sha256"] = json!(sha256(main8_archive));
    ensure!(
        owner_case_inputs::verify(candidate, &bundle, &fixtures, main8_archive).is_err(),
        "A Main10 corpus cannot replay a Main8-only prepared archive"
    );
    Ok(())
}
