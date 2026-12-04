//! Prepare the exact inputs to the packaged first-frame recipes.

use super::{identity, product_case, selected, sha256};
use crate::preflight_contract::{FRAMES, HEIGHT, PACKAGED_NVDEC_CLOCK, PackagedNvdecCase, WIDTH};
use anyhow::{Context, Result, ensure};
use nw_domain::preview;
use serde_json::{Map, Value, json};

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
        validate_fixture(case, fixture)?;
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

fn validate_fixture(case: &PackagedNvdecCase, fixture: &Value) -> Result<()> {
    identity(&fixture["encoded"], "sha256")?;
    identity(fixture, "cpu_reference_sha256")?;
    let surface = case.profile.decoded_surface();
    let stream = &fixture["stream"];
    let packet_count = FRAMES.to_string();
    ensure!(
        fixture["encoded"]["bytes"]
            .as_u64()
            .is_some_and(|bytes| (1..=1024 * 1024).contains(&bytes))
            && fixture["decoded_bytes"]
                == WIDTH * HEIGHT * 3 / 2 * FRAMES * usize::from(surface.bit_depth()).div_ceil(8)
            && stream["codec_name"] == case.profile.decoder()
            && stream["codec_type"] == "video"
            && case.profile.accepts_probe_profile(&stream["profile"])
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
