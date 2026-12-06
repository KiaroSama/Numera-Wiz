//! The compact and historical owner product summaries.
use super::{
    COMPACT_PRODUCT_SUMMARY, DESKTOP_CPU_INPUT, GPU_REJECTION_INPUT, NVDEC_INPUTS,
    PackagedNvdecCase, PreparedEncode, hevc_main8_review, hevc_main10_review, packaged_nvdec,
    packaged_nvenc, product_case, sha256,
};
use anyhow::{Context, Result, ensure};
use serde_json::{Value, json};
use std::collections::BTreeMap;

pub(super) fn product_plan_preparation(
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
