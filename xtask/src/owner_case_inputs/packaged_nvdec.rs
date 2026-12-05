//! Prepare the exact inputs to the packaged first-frame recipes.

use super::{NVDEC_INPUTS, identity, product_case, selected, sha256};
use crate::preflight_contract::{FRAMES, HEIGHT, PACKAGED_NVDEC_CLOCK, PackagedNvdecCase, WIDTH};
use anyhow::{Context, Result, ensure};
use nw_domain::preview::{self, nvdec};
use serde_json::{Map, Value, json};

/// Project an authenticated preparation onto the exact packaged fixture observation.
pub(crate) fn binding(
    inputs: &Value,
    inputs_sha256: &str,
    case: &PackagedNvdecCase,
    fixture: &Value,
) -> Result<Option<Value>> {
    let Some(prepared) = inputs[NVDEC_INPUTS].get(case.product_case_id) else {
        return Ok(None);
    };
    let rows = inputs["product_plan_preparation"]["prepared_cases"]
        .as_array()
        .context("Missing prepared product case inventory")?;
    let row = selected(rows, case.product_case_id)?;
    let bound_fixture = &prepared["input"]["fixture"];
    ensure!(
        row["input_sha256"] == prepared["input_sha256"]
            && row["scope"] == "packaged_application"
            && fixture["id"] == case.fixture_id
            && bound_fixture["id"] == case.fixture_id
            && bound_fixture["record_sha256"] == sha256(&serde_json::to_vec(fixture)?)
            && bound_fixture["encoded_sha256"] == fixture["encoded"]["sha256"],
        "Prepared NVDEC input does not bind this packaged fixture"
    );
    Ok(Some(json!({
        "id": case.product_case_id,
        "scope": row["scope"],
        "input_sha256": row["input_sha256"],
        "owner_case_inputs_sha256": inputs_sha256,
    })))
}

pub(super) fn prepare(
    policy: &Value,
    fixtures: &Value,
    identities: &Value,
    cases: &[PackagedNvdecCase],
    compact: bool,
) -> Result<Map<String, Value>> {
    let fixtures = fixtures["fixtures"]
        .as_array()
        .context("Expected the prepared decode corpus")?;
    let identities_sha256 = sha256(&serde_json::to_vec(identities)?);
    let mut inputs = Map::new();
    for case in cases {
        let product = product_case(policy, case.product_case_id, "nvidia-nvdec")?;
        let fixture = selected(fixtures, case.fixture_id)?;
        validate_fixture(case.profile, fixture)?;
        let mut input = json!({
            "identities_sha256":identities_sha256,
            "policy_sha256":sha256(&serde_json::to_vec(product)?),
            "fixture":{
                "id":case.fixture_id, "record_sha256":sha256(&serde_json::to_vec(fixture)?),
                "encoded_sha256":fixture["encoded"]["sha256"],
                "cpu_reference_sha256":fixture["cpu_reference_sha256"],
            },
        });
        let recipe = recipe(case);
        if compact {
            input["recipe_sha256"] = json!(sha256(&serde_json::to_vec(&recipe)?));
        } else {
            input["recipe"] = recipe;
        }
        let prepared = json!({
            "input":input, "input_sha256":sha256(&serde_json::to_vec(&input)?),
            "status":"owner_run_pending"
        });
        ensure!(
            inputs
                .insert(case.product_case_id.into(), prepared)
                .is_none(),
            "A packaged NVDEC product case appears twice"
        );
    }
    Ok(inputs)
}

pub(super) fn validate_fixture(profile: nvdec::Profile, fixture: &Value) -> Result<()> {
    identity(&fixture["encoded"], "sha256")?;
    identity(fixture, "cpu_reference_sha256")?;
    let surface = profile.decoded_surface();
    let stream = &fixture["stream"];
    let packet_count = FRAMES.to_string();
    ensure!(
        fixture["encoded"]["bytes"]
            .as_u64()
            .is_some_and(|bytes| (1..=1024 * 1024).contains(&bytes))
            && fixture["decoded_bytes"]
                == WIDTH * HEIGHT * 3 / 2 * FRAMES * usize::from(surface.bit_depth()).div_ceil(8)
            && stream["codec_name"] == profile.decoder()
            && stream["codec_type"] == "video"
            && profile.accepts_probe_profile(&stream["profile"])
            && stream["width"] == WIDTH
            && stream["height"] == HEIGHT
            && stream["pix_fmt"] == surface.planar_pixel_format()
            && stream["avg_frame_rate"] == "24/1"
            && stream["nb_read_packets"].as_str() == Some(packet_count.as_str())
            && stream["color_range"] == "tv"
            && stream["color_space"] == "bt709"
            && stream["color_transfer"] == "bt709"
            && stream["color_primaries"] == "bt709",
        "The prepared fixture does not match the packaged NVDEC recipe"
    );
    Ok(())
}

pub(super) fn recipe(case: &PackagedNvdecCase) -> Value {
    json!({
        "observation_id":case.case_id,
        "command":{"id":"media.preview_frame","version":1},
        "parameters":{
            "asset_id":"<registered-candidate-fixture>", "stream_index":0, "frame":0,
            "compute":{
                "mode":"gpu_required", "device":"<owner-selected-device>",
                "stages":["decode"], "profile":case.profile
            }
        },
        "expected":{
            "graph_sha256":case.graph_sha256, "decoded_surface":case.profile.decoded_surface(),
            "time_base":"1/1000", "presentation_ticks":PACKAGED_NVDEC_CLOCK,
            "width":preview::WIDTH, "height":preview::HEIGHT, "rgba_bytes":preview::RGBA_BYTES,
            "scoped_required_refusal":"PERMISSION_DENIED", "nonfirst_required_refusal":"INVALID_RANGE",
            "component_cpu_and_cuda_bytes_must_match":true, "application_cpu_and_cuda_rgba_must_match":true,
            "durable_jobs_must_be_empty":true, "owner_job_must_close":true,
        }
    })
}
