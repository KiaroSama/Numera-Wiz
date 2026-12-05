//! Inputs to the fixed packaged H.264 NVENC owner observation.

use super::{packaged_nvdec, product_case, selected, sha256};
use crate::preflight_contract::{FRAMES, HEIGHT, MAX_FRAME_MSE, MAX_SAMPLE_ERROR, WIDTH};
use anyhow::{Context, Result, ensure};
use nw_domain::preview::nvdec::Profile;
use serde_json::{Value, json};

pub(crate) const CASE: &str = "application_nvenc_h264_8bit";
pub(crate) const INPUT: &str = "packaged_h264_nvenc_input";
pub(crate) const PROFILE: &str = "h264_nvenc_cqp18";
const FIXTURE_ID: &str = "h264_8bit";
const REQUIRED_FLAG: &str = "-xerror";
const EXCLUDED_ENCODER: &str = "libx264";
const REQUIRED_ARGUMENTS: &[[&str; 2]] = &[
    ["-init_hw_device", "cuda=qualified:0"],
    ["-filter_hw_device", "qualified"],
    ["-filter_buffered_frames", "8"],
    ["-hwaccel", "none"],
    ["-max_pixels", "2073600"],
    ["-drop_changed:0", "1"],
    ["-c:0", "h264"],
    ["-i", "fd:"],
    ["-c:v", "h264_nvenc"],
    ["-pix_fmt", "cuda"],
    ["-profile:v", "high"],
    ["-preset", "p4"],
    ["-tune", "hq"],
    ["-rc", "constqp"],
    ["-qp", "18"],
    ["-bf", "0"],
    ["-rc-lookahead", "0"],
    ["-surfaces", "4"],
    ["-delay", "3"],
    [
        "-filter:v",
        "hflip,setsar=1/1:max=65535,format=nv12,hwupload",
    ],
    ["-f", "matroska"],
];

pub(crate) fn settings(device: Option<&str>) -> Value {
    let mut settings = json!({
        "video_stream":0,"container":"matroska","preset":"balanced","audio":{"kind":"drop"},
        "picture":{"flip_horizontal":true},
        "compute":{"mode":"gpu_required","stages":["encode"],"profile":PROFILE}
    });
    if let Some(device) = device {
        settings["compute"]["device"] = json!(device);
    }
    settings
}

#[cfg(all(windows, target_arch = "x86_64"))]
pub(crate) fn reviewed_profile(argv: &[String]) -> bool {
    REQUIRED_ARGUMENTS
        .iter()
        .all(|&pair| argv.windows(2).any(|args| args == pair))
        && argv.iter().any(|arg| arg == REQUIRED_FLAG)
        && argv.iter().all(|arg| arg != EXCLUDED_ENCODER)
}

pub(crate) fn recipe() -> Value {
    json!({
        "command":{"id":"media.encode","version":1},
        "settings":settings(None),
        "device_selection":"verified_owner_nvidia_device",
        "reviewed_argument_pairs":REQUIRED_ARGUMENTS,
        "required_flag":REQUIRED_FLAG,"excluded_encoder":EXCLUDED_ENCODER,
        "expected_output":{
            "codec":"h264","profile":"High","width":WIDTH,"height":HEIGHT,"frames":FRAMES,
            "pixel_format":"yuv420p","color_space":"bt709","color_range":"tv",
            "max_frame_mse":MAX_FRAME_MSE,"max_sample_error":MAX_SAMPLE_ERROR,
            "compare_to_cpu_decoded_horizontal_mirror":true,
        },
        "owner_must_close":true,
    })
}

pub(super) fn prepare(policy: &Value, identities: &Value, fixture: &Value) -> Result<Value> {
    let product = product_case(policy, CASE, "nvidia-nvenc")?;
    ensure!(
        fixture["id"] == FIXTURE_ID,
        "Missing fixed H.264 NVENC fixture"
    );
    packaged_nvdec::validate_fixture(Profile::H264Matroska, fixture)?;
    let input = json!({
        "identities_sha256":sha256(&serde_json::to_vec(identities)?),
        "policy_sha256":sha256(&serde_json::to_vec(product)?),
        "fixture":{
            "id":FIXTURE_ID,"record_sha256":sha256(&serde_json::to_vec(fixture)?),
            "encoded_sha256":fixture["encoded"]["sha256"],
            "cpu_reference_sha256":fixture["cpu_reference_sha256"],
        },
        "recipe_sha256":sha256(&serde_json::to_vec(&recipe())?),
    });
    Ok(json!({
        "input":input,"input_sha256":sha256(&serde_json::to_vec(&input)?),
        "status":"owner_run_pending",
    }))
}

pub(crate) fn binding(
    inputs: &Value,
    inputs_sha256: &str,
    fixture: &Value,
) -> Result<Option<Value>> {
    let Some(prepared) = inputs.get(INPUT) else {
        return Ok(None);
    };
    let rows = inputs["product_plan_preparation"]["prepared_cases"]
        .as_array()
        .context("Missing prepared product case inventory")?;
    let row = selected(rows, CASE)?;
    let bound_fixture = &prepared["input"]["fixture"];
    ensure!(
        row["input_sha256"] == prepared["input_sha256"]
            && row["scope"] == "packaged_application"
            && fixture["id"] == FIXTURE_ID
            && bound_fixture["id"] == FIXTURE_ID
            && bound_fixture["record_sha256"] == sha256(&serde_json::to_vec(fixture)?)
            && bound_fixture["encoded_sha256"] == fixture["encoded"]["sha256"]
            && bound_fixture["cpu_reference_sha256"] == fixture["cpu_reference_sha256"],
        "Prepared NVENC input does not bind this packaged fixture and reference"
    );
    Ok(Some(json!({
        "id":CASE, "scope":row["scope"], "input_sha256":row["input_sha256"],
        "owner_case_inputs_sha256":inputs_sha256,
    })))
}
