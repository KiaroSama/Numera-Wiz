//! Bind the candidate-only HEVC Main10 CPU reference to the reviewed case.

use super::{
    CPU_TICKS, PreparedEncode, identity, packaged_nvdec, packaged_nvenc, product_case, selected,
    sha256, validate_encode_profile,
};
use crate::preflight_contract::{FRAMES, HEIGHT, WIDTH};
use anyhow::{Context, Result, ensure};
use nw_domain::{
    avc_export::{NvencProfile, VideoCodec},
    preview::nvdec::Profile,
};
use serde_json::{Value, json};

pub(crate) const CASE: &str = "application_nvenc_hevc_10bit";
pub(crate) const FIXTURE: &str = "hevc_10bit";
pub(crate) const CORPUS_FIELD: &str = "hevc_main10_cpu_control";
pub(crate) const INPUT: &str = "supplemental_hevc_main10_review_input";
pub(crate) const PRODUCT_EPOCH: &str = "hevc_main10_product_input_version";
pub(crate) const PRODUCT_VERSION: u64 = 1;

pub(crate) fn cpu_control(
    fixture: &Value,
    encoded: &Value,
    reflected_sha256: &str,
    decoded_sha256: &str,
) -> Result<Value> {
    ensure!(
        fixture["id"] == FIXTURE,
        "Expected the held HEVC Main10 source"
    );
    packaged_nvdec::validate_fixture(Profile::HevcMain10Matroska, fixture)?;
    identity(encoded, "sha256")?;
    ensure!(
        encoded["bytes"]
            .as_u64()
            .is_some_and(|bytes| (1..=1024 * 1024).contains(&bytes)),
        "The HEVC Main10 CPU output exceeds the fixture limit"
    );
    let output = json!({
        "codec":"hevc","profile":"Main 10",
        "encoded":{"bytes":encoded["bytes"],"sha256":encoded["sha256"]},
        "cpu_decoded_sha256":decoded_sha256,"reflected_source_sha256":reflected_sha256,
    });
    identity(&output, "cpu_decoded_sha256")?;
    identity(&output, "reflected_source_sha256")?;
    ensure!(
        decoded_sha256 == reflected_sha256 && fixture["cpu_reference_sha256"] != reflected_sha256,
        "The HEVC Main10 CPU output must match only the reflected reference"
    );
    Ok(json!({
        "schema_version":1,"scope":"candidate_hevc_main10_cpu_reference",
        "source":{
            "fixture_id":FIXTURE,"encoded_sha256":fixture["encoded"]["sha256"],
            "cpu_decoded_sha256":fixture["cpu_reference_sha256"],
        },
        "output":output,
        "clock":{"time_base":"1/1000","presentation_ticks":CPU_TICKS},
        "frames":{"count":FRAMES,"width":WIDTH,"height":HEIGHT,
            "pixel_format":"yuv420p10le","progressive":true,"sample_aspect_ratio":"1:1",
            "color_range":"tv","color_space":"bt709","color_transfer":"bt709","color_primaries":"bt709",
            "uses_low_sample_bits":true},
    }))
}

pub(crate) fn recipe() -> Value {
    let mut settings = packaged_nvenc::settings(None);
    settings["codec"] = json!(VideoCodec::Hevc);
    settings["compute"]["profile"] = json!(NvencProfile::HevcMain10NvencCqp18);
    let pairs = packaged_nvenc::REQUIRED_ARGUMENTS
        .iter()
        .map(|pair| match *pair {
            ["-c:0", "h264"] => ["-c:0", "hevc"],
            ["-c:v", "h264_nvenc"] => ["-c:v", "hevc_nvenc"],
            ["-profile:v", "high"] => ["-profile:v", "main10"],
            ["-filter:v", _] => [
                "-filter:v",
                "hflip,setsar=1/1:max=65535,format=p010le,hwupload",
            ],
            other => other,
        })
        .collect::<Vec<_>>();
    json!({
        "command":{"id":"media.encode","version":1},"settings":settings,
        "device_selection":"verified_owner_nvidia_device",
        "reviewed_argument_pairs":pairs,"required_flag":packaged_nvenc::REQUIRED_FLAG,
        "clock":{"time_base":"1/1000","presentation_ticks":CPU_TICKS},
    })
}

pub(super) fn prepare(
    policy: &Value,
    identities: &Value,
    corpus: &Value,
    proof: &Value,
) -> Result<Value> {
    let case = product_case(policy, CASE, "nvidia-nvenc")?;
    let fixture = selected(
        corpus["fixtures"]
            .as_array()
            .context("Missing HEVC fixture corpus")?,
        FIXTURE,
    )?;
    let output = &proof["output"];
    let digest = |field: &str| {
        output[field]
            .as_str()
            .context("Missing HEVC Main10 CPU sample digest")
    };
    let expected = cpu_control(
        fixture,
        &output["encoded"],
        digest("reflected_source_sha256")?,
        digest("cpu_decoded_sha256")?,
    )?;
    ensure!(
        *proof == expected,
        "The HEVC Main10 CPU control differs from the verified fixture"
    );
    let input = json!({
        "scope":"supplemental_hevc_main10_review",
        "identities_sha256":sha256(&serde_json::to_vec(identities)?),
        "policy_sha256":sha256(&serde_json::to_vec(case)?),
        "fixture_record_sha256":sha256(&serde_json::to_vec(fixture)?),
        "cpu_control_sha256":sha256(&serde_json::to_vec(proof)?),
        "recipe_sha256":sha256(&serde_json::to_vec(&recipe())?),
    });
    Ok(json!({"schema_version":1,"input_sha256":sha256(&serde_json::to_vec(&input)?)}))
}

pub(super) fn prepare_product(
    policy: &Value,
    identities: &Value,
    corpus: &Value,
    proof: &Value,
    epoch: &Value,
) -> Result<PreparedEncode> {
    ensure!(
        epoch.as_u64() == Some(PRODUCT_VERSION),
        "Unknown HEVC Main10 product input version"
    );
    let supplemental = prepare(policy, identities, corpus, proof)?;
    let mut recipe = recipe();
    validate_encode_profile(&recipe, NvencProfile::HevcMain10NvencCqp18)?;
    recipe["expected_output"] = json!({
        "container":"matroska","codec":"hevc","profile":"Main 10","video_streams":1,"audio_streams":0,
        "frames":proof["frames"],"clock":proof["clock"],
        "comparison_reference_sha256":proof["output"]["cpu_decoded_sha256"],
        "comparison":"independent_cpu_decoded_horizontal_mirror",
        "requires_packaged_device_run":true,"requires_codec_specific_lossy_acceptance":true,
        "owner_must_close":true,
    });
    PreparedEncode::new(
        CASE,
        PRODUCT_VERSION,
        "prepared_hevc_main10_owner_case",
        &supplemental,
        recipe,
    )
}
