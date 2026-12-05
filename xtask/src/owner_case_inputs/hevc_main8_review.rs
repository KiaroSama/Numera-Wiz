//! Completion-neutral HEVC Main review and candidate CPU reference binding.

use super::{
    CPU_TICKS, GPU_REJECTION_DEVICE, identity, packaged_nvdec, packaged_nvenc, product_case, sha256,
};
use crate::preflight_contract::{FRAMES, HEIGHT, WIDTH};
use anyhow::{Context, Result, ensure};
use nw_domain::{
    avc_export::{Encode, NvencProfile, VideoCodec},
    preview::nvdec::Profile,
};
use serde_json::{Value, json};

pub(crate) const CASE: &str = "application_nvenc_hevc_8bit";
pub(crate) const CORPUS_FIELD: &str = "hevc_main8_cpu_control";
pub(crate) const INPUT: &str = "supplemental_hevc_main8_review_input";
pub(crate) const PRODUCT_EPOCH: &str = "hevc_main8_product_input_version";
pub(crate) const PRODUCT_VERSION: u64 = 1;
const FIXTURE: &str = "h264_8bit";

pub(crate) fn cpu_control(
    fixture: &Value,
    encoded: &Value,
    reflected_sha256: &str,
    decoded_sha256: &str,
) -> Result<Value> {
    ensure!(
        fixture["id"] == FIXTURE,
        "Expected the held H.264 source fixture"
    );
    packaged_nvdec::validate_fixture(Profile::H264Matroska, fixture)?;
    identity(encoded, "sha256")?;
    ensure!(
        encoded["bytes"]
            .as_u64()
            .is_some_and(|bytes| (1..=1024 * 1024).contains(&bytes)),
        "The temporary HEVC CPU control exceeds the fixture size bound"
    );
    let output = json!({
        "codec":"hevc","profile":"Main","encoded":{
            "bytes":encoded["bytes"],"sha256":encoded["sha256"]
        },
        "cpu_decoded_sha256":decoded_sha256,"reflected_source_sha256":reflected_sha256,
    });
    identity(&output, "cpu_decoded_sha256")?;
    identity(&output, "reflected_source_sha256")?;
    ensure!(
        decoded_sha256 == reflected_sha256 && fixture["cpu_reference_sha256"] != reflected_sha256,
        "The HEVC CPU control must match the reflection and distinguish the original"
    );
    Ok(json!({
        "schema_version":1,"scope":"candidate_hevc_main8_cpu_reference",
        "source":{
            "fixture_id":FIXTURE,"encoded_sha256":fixture["encoded"]["sha256"],
            "cpu_decoded_sha256":fixture["cpu_reference_sha256"],
        },
        "output":output,
        "clock":{"time_base":"1/1000","presentation_ticks":CPU_TICKS},
        "frames":{"count":FRAMES,"width":WIDTH,"height":HEIGHT,
            "pixel_format":"yuv420p","progressive":true,"sample_aspect_ratio":"1:1",
            "color_range":"tv","color_space":"bt709","color_transfer":"bt709","color_primaries":"bt709"},
    }))
}

fn recipe() -> Value {
    let mut settings = packaged_nvenc::settings(None);
    settings["codec"] = json!(VideoCodec::Hevc);
    settings["compute"]["profile"] = json!(NvencProfile::HevcMainNvencCqp18);
    let pairs = packaged_nvenc::REQUIRED_ARGUMENTS
        .iter()
        .map(|pair| match *pair {
            ["-c:v", "h264_nvenc"] => ["-c:v", "hevc_nvenc"],
            ["-profile:v", "high"] => ["-profile:v", "main"],
            other => other,
        })
        .collect::<Vec<_>>();
    json!({
        "command":{"id":"media.encode","version":1},"settings":settings,
        "device_selection":"verified_owner_nvidia_device","reviewed_argument_pairs":pairs,
        "required_flag":packaged_nvenc::REQUIRED_FLAG,
        "clock":{"time_base":"1/1000","presentation_ticks":CPU_TICKS},
    })
}

pub(super) fn prepare(
    policy: &Value,
    identities: &Value,
    fixture: &Value,
    proof: &Value,
) -> Result<Value> {
    let case = product_case(policy, CASE, "nvidia-nvenc")?;
    let output = &proof["output"];
    let digest = |field| {
        output[field]
            .as_str()
            .context("Missing HEVC CPU sample digest")
    };
    let expected = cpu_control(
        fixture,
        &output["encoded"],
        digest("reflected_source_sha256")?,
        digest("cpu_decoded_sha256")?,
    )?;
    ensure!(
        *proof == expected,
        "The HEVC CPU control differs from its fixed fixture, exact clock or layout"
    );
    let input = json!({
        "scope":"supplemental_hevc_main8_review",
        "identities_sha256":sha256(&serde_json::to_vec(identities)?),
        "policy_sha256":sha256(&serde_json::to_vec(case)?),
        "fixture_record_sha256":sha256(&serde_json::to_vec(fixture)?),
        "cpu_control_sha256":sha256(&serde_json::to_vec(proof)?),
        "recipe_sha256":sha256(&serde_json::to_vec(&recipe())?),
    });
    Ok(json!({"schema_version":1,"input_sha256":sha256(&serde_json::to_vec(&input)?)}))
}

pub(super) struct PreparedProduct {
    pub(super) binding: Value,
    pub(super) recipe: Value,
}

pub(super) fn prepare_product(
    policy: &Value,
    identities: &Value,
    fixture: &Value,
    proof: &Value,
    epoch: &Value,
) -> Result<PreparedProduct> {
    ensure!(
        epoch.as_u64() == Some(PRODUCT_VERSION),
        "Unknown HEVC Main8 product input version"
    );
    let supplemental = prepare(policy, identities, fixture, proof)?;
    let mut recipe = recipe();
    // Parse the settings with the existing syntax-test device. The archived
    // recipe requires the actual owner device to be bound at runtime.
    let mut settings = recipe["settings"].clone();
    settings["compute"]["device"] = json!(GPU_REJECTION_DEVICE);
    let settings: Encode = serde_json::from_value(settings)?;
    settings.validate()?;
    ensure!(
        settings.nvenc_profile() == Some(NvencProfile::HevcMainNvencCqp18),
        "Expected the fixed typed HEVC Main8 product profile"
    );
    recipe["expected_output"] = json!({
        "container":"matroska","codec":"hevc","profile":"Main","video_streams":1,"audio_streams":0,
        "frames":proof["frames"],"clock":proof["clock"],
        "comparison_reference_sha256":proof["output"]["cpu_decoded_sha256"],
        "comparison":"independent_cpu_decoded_horizontal_mirror",
        "requires_packaged_device_run":true,"requires_codec_specific_lossy_acceptance":true,
    });
    let input = json!({
        "schema_version":PRODUCT_VERSION,
        "scope":"prepared_hevc_main8_owner_case",
        "checked_case_input_sha256":supplemental["input_sha256"],
        "recipe_sha256":sha256(&serde_json::to_vec(&recipe)?),
    });
    Ok(PreparedProduct {
        binding: json!({
            "input_sha256":sha256(&serde_json::to_vec(&input)?),
            "status":"owner_run_pending",
        }),
        recipe,
    })
}
