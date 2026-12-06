//! Bind each reviewed AV1 recipe to the candidate's independent CPU mirror.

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

pub(crate) const PRODUCT_VERSION: u64 = 1;
const QINDEX: u8 = 128;

#[derive(Clone, Copy)]
pub(crate) struct Control {
    pub(crate) fixture: &'static str,
    pub(crate) corpus_field: &'static str,
    pub(crate) product_epoch: &'static str,
    pub(crate) preview_profile: Profile,
    pub(crate) case_id: &'static str,
    proof_scope: &'static str,
    recipe_scope: &'static str,
    pub(crate) encoder_profile: NvencProfile,
}

pub(super) const MAIN8: Control = Control {
    fixture: "av1_8bit",
    corpus_field: "av1_main8_cpu_mirror",
    product_epoch: "av1_main8_product_input_version",
    preview_profile: Profile::Av1MainMatroska,
    case_id: "application_nvenc_av1_8bit",
    proof_scope: "candidate_av1_main8_cpu_mirror",
    recipe_scope: "prepared_av1_main8_owner_case",
    encoder_profile: NvencProfile::Av1MainNvencCqp { qindex: QINDEX },
};
const MAIN10: Control = Control {
    fixture: "av1_10bit",
    corpus_field: "av1_main10_cpu_mirror",
    product_epoch: "av1_main10_product_input_version",
    preview_profile: Profile::Av1Main10Matroska,
    case_id: "application_nvenc_av1_10bit",
    proof_scope: "candidate_av1_main10_cpu_mirror",
    recipe_scope: "prepared_av1_main10_owner_case",
    encoder_profile: NvencProfile::Av1Main10NvencCqp { qindex: QINDEX },
};
pub(crate) const CONTROLS: [Control; 2] = [MAIN8, MAIN10];

impl Control {
    pub(super) fn present(self, corpus: &Value) -> bool {
        corpus.get(self.corpus_field).is_some() || corpus.get(self.product_epoch).is_some()
    }
}

pub(crate) fn cpu_control(
    control: Control,
    fixture: &Value,
    independent_sha256: &str,
    measured_sha256: &str,
) -> Result<Value> {
    ensure!(
        fixture["id"] == control.fixture,
        "Expected the held AV1 source at the reviewed depth"
    );
    packaged_nvdec::validate_fixture(control.preview_profile, fixture)?;
    let mirror = json!({
        "independent_sha256":independent_sha256,
        "software_filter_sha256":measured_sha256,
    });
    identity(&mirror, "independent_sha256")?;
    identity(&mirror, "software_filter_sha256")?;
    ensure!(
        independent_sha256 == measured_sha256
            && fixture["cpu_reference_sha256"] != independent_sha256,
        "The independently decoded AV1 source must distinguish the CPU mirror"
    );
    Ok(json!({
        "schema_version":1,"scope":control.proof_scope,
        "source":{
            "fixture_id":control.fixture,"encoded_sha256":fixture["encoded"]["sha256"],
            "cpu_decoded_sha256":fixture["cpu_reference_sha256"],
        },
        "mirror":mirror,
        "clock":{"time_base":"1/1000","presentation_ticks":CPU_TICKS},
        "frames":{"count":FRAMES,"width":WIDTH,"height":HEIGHT,"pixel_format":control.encoder_profile.source_pixel_format(),
            "progressive":true,"sample_aspect_ratio":"1:1","color_range":"tv",
            "color_space":"bt709","color_transfer":"bt709","color_primaries":"bt709"},
    }))
}

pub(super) fn prepare_product(
    control: Control,
    policy: &Value,
    identities: &Value,
    corpus: &Value,
    proof: &Value,
) -> Result<PreparedEncode> {
    ensure!(
        corpus[control.product_epoch].as_u64() == Some(PRODUCT_VERSION),
        "Unknown AV1 product input version"
    );
    let case = product_case(policy, control.case_id, "nvidia-nvenc")?;
    let fixture = selected(
        corpus["fixtures"]
            .as_array()
            .context("Missing AV1 corpus")?,
        control.fixture,
    )?;
    let mirror = |key: &str| {
        proof["mirror"][key]
            .as_str()
            .context("Missing AV1 CPU mirror digest")
    };
    let expected = cpu_control(
        control,
        fixture,
        mirror("independent_sha256")?,
        mirror("software_filter_sha256")?,
    )?;
    ensure!(
        &expected == proof,
        "The AV1 CPU mirror differs from the held source and exact clock"
    );
    let profile = control.encoder_profile;
    let mut recipe = reviewed_recipe(control);
    recipe["expected_output"] = json!({
        "container":"matroska","codec":"av1","profile":"Main","video_streams":1,"audio_streams":0,
        "frames":proof["frames"],"clock":proof["clock"],
        "comparison_reference_sha256":proof["mirror"]["independent_sha256"],
        "comparison":"independent_cpu_decoded_horizontal_mirror",
        "requires_packaged_device_run":true,"requires_codec_specific_lossy_acceptance":true,
        "owner_must_close":true,
    });
    validate_encode_profile(&recipe, profile)?;
    let input = json!({
        "identities_sha256":sha256(&serde_json::to_vec(identities)?),
        "policy_sha256":sha256(&serde_json::to_vec(case)?),
        "fixture_record_sha256":sha256(&serde_json::to_vec(fixture)?),
        "cpu_control_sha256":sha256(&serde_json::to_vec(proof)?),
    });
    let binding = json!({"input_sha256":sha256(&serde_json::to_vec(&input)?)});
    PreparedEncode::new(
        control.case_id,
        PRODUCT_VERSION,
        control.recipe_scope,
        &binding,
        recipe,
    )
}

pub(crate) fn reviewed_recipe(control: Control) -> Value {
    let mut settings = packaged_nvenc::settings(None);
    settings["codec"] = json!(VideoCodec::Av1);
    settings["compute"]["profile"] = json!(control.encoder_profile);
    let pairs = reviewed_argument_pairs(control);
    json!({
        "command":{"id":"media.encode","version":1},"settings":settings,
        "device_selection":"verified_owner_nvidia_device","reviewed_argument_pairs":pairs,
        "required_flag":packaged_nvenc::REQUIRED_FLAG,"excluded_encoders":["libsvtav1","libaom-av1"],
    })
}

pub(crate) fn reviewed_argument_pairs(control: Control) -> Vec<[String; 2]> {
    let surface = control.preview_profile.decoded_surface();
    let upload = format!(
        "hflip,setsar=1/1:max=65535,format={},hwupload",
        surface.download_pixel_format()
    );
    let mut pairs = packaged_nvenc::REQUIRED_ARGUMENTS
        .iter()
        .filter_map(|pair| match *pair {
            ["-c:0", "h264"] => Some(["-c:0", "libdav1d"]),
            ["-c:v", "h264_nvenc"] => Some(["-c:v", "av1_nvenc"]),
            ["-profile:v" | "-qp", _] => None,
            ["-filter:v", _] => Some(["-filter:v", upload.as_str()]),
            other => Some(other),
        })
        .map(|pair| pair.map(str::to_owned))
        .collect::<Vec<_>>();
    let qindex = QINDEX.to_string();
    pairs.extend(
        [
            ["-b:v", "0"],
            ["-highbitdepth", "0"],
            ["-init_qpI", qindex.as_str()],
            ["-init_qpP", qindex.as_str()],
            ["-init_qpB", qindex.as_str()],
        ]
        .map(|pair| pair.map(str::to_owned)),
    );
    pairs
}
