//! Parser-only fixtures for the hosted self-check.

use super::{PackagedNvdecCase, decode_report, selection, validate_observation, validate_report};
use crate::owner_preflight::sha256;
use anyhow::{Context, Result, ensure};
use serde_json::{Value, json};

const PIXELS: &str = "1111111111111111111111111111111111111111111111111111111111111111";
const PLANAR: &str = "2222222222222222222222222222222222222222222222222222222222222222";
const SNAPSHOT: &str = "3333333333333333333333333333333333333333333333333333333333333333";
const OTHER: &str = "4444444444444444444444444444444444444444444444444444444444444444";

fn report(case: &PackagedNvdecCase, observation: &Value, component: &Value) -> Result<Value> {
    Ok(json!({
        "schema_version": 1,
        "scope": "packaged_application_nvdec_observation",
        "case_id": case.case_id,
        "identities": {
            "candidate_sha256": OTHER,
            "bundle_manifest_sha256": OTHER,
            "owner_preflight_receipt_sha256": OTHER,
            "owner_preflight_report_sha256": PLANAR,
            "harness_sha256": OTHER,
            "fixtures_sha256": OTHER,
            "device_sha256": PIXELS,
            "device_policy_sha256": OTHER,
            "package_sha256": PLANAR,
            "package_verification_sha256": SNAPSHOT,
            "source_sha": "5555555555555555555555555555555555555555",
            "application_sha256": OTHER,
            "profile_sha256": OTHER,
        },
        "fixture_id": case.fixture_id,
        "fixture_sha256": OTHER,
        "component_decode_case_id": case.fixture_id,
        "component_decode_case_sha256": sha256(&serde_json::to_vec(component)?),
        "ffmpeg_sha256": OTHER,
        "ffprobe_sha256": OTHER,
        "recorded_epoch_seconds": 105,
        "observation": observation,
        "qualifies_release": false,
    }))
}

fn base_observation(component_passed: bool, status: &str) -> Value {
    json!({
        "status": status,
        "cpu": {"bytes": 57_600, "rgba_sha256": PIXELS, "legacy_wire": true},
        "source_clock": {"stream_index": 0, "frame_index": 0, "time_base": "1/1000",
            "decoded_timestamps": [0, 42, 83, 125, 167, 208], "selected_timestamp": 0},
        "same_packaged_owner_session": true,
        "component_decode_passed": component_passed,
        "scoped_required_error_code": "PERMISSION_DENIED",
        "nonfirst_required_error_code": "INVALID_RANGE",
    })
}

fn check_decoding(document: &Value) -> Result<()> {
    let bytes = serde_json::to_vec(document)?;
    let digest = sha256(&bytes);
    ensure!(
        decode_report(&bytes, &digest)? == *document,
        "The selected NVDEC report did not round-trip"
    );
    ensure!(
        decode_report(&bytes, OTHER).is_err(),
        "A different report digest was accepted"
    );
    let mut replacement = bytes.clone();
    replacement.push(b' ');
    ensure!(
        decode_report(&replacement, &digest).is_err(),
        "Changed report bytes kept the original digest"
    );
    replacement.resize(16 * 1024 + 1, b' ');
    ensure!(
        decode_report(&replacement, &sha256(&replacement)).is_err(),
        "A report beyond the byte budget was accepted"
    );
    let source = std::str::from_utf8(&bytes)?;
    for (field, repeated) in [
        (
            r#""schema_version":1"#,
            r#""schema_version":0,"schema_version":1"#,
        ),
        (
            r#""legacy_wire":true"#,
            r#""legacy_wire":false,"legacy_wire":true"#,
        ),
    ] {
        let duplicate = source.replacen(field, repeated, 1);
        ensure!(duplicate != source, "Missing NVDEC duplicate-field fixture");
        ensure!(
            decode_report(duplicate.as_bytes(), &sha256(duplicate.as_bytes())).is_err(),
            "A duplicate NVDEC report field was accepted"
        );
    }
    Ok(())
}

fn check_custody(case: &PackagedNvdecCase, document: &Value, component: &Value) -> Result<()> {
    let preflight = json!({
        "source_sha": "5555555555555555555555555555555555555555",
        "candidate_sha256": OTHER,
        "application_sha256": OTHER,
        "profile_sha256": OTHER,
        "harness_sha256": OTHER,
        "bundle_manifest_sha256": OTHER,
        "owner_receipt_sha256": OTHER,
        "owner_report_sha256": PLANAR,
        "decode_fixtures_sha256": OTHER,
        "device_sha256": PIXELS,
        "device_policy_sha256": OTHER,
        "owner_case_inputs_sha256": SNAPSHOT,
        "recorded_epoch_seconds": 100,
    });
    let owner = json!({"cases": [component], "ffmpeg": {"sha256": OTHER},
        "ffprobe": {"sha256": OTHER}});
    let candidate = json!({"release_tag": "v1.0.0", "assets": [
        {"name": "numera-wiz-1.0.0-windows-x64.zip", "sha256": PLANAR},
        {"name": "numera-wiz-1.0.0-windows-x64-verification.json", "sha256": SNAPSHOT},
    ]});
    let corpus = json!({"fixtures": [{"id": case.fixture_id, "encoded": {"sha256": OTHER}}]});
    let validate = |report: &Value, inputs: &Value| {
        validate_report(
            case, report, &preflight, &owner, &candidate, &corpus, inputs,
        )
    };
    validate(document, &Value::Null)?;
    let other_fixture = if case.fixture_id == "h264_8bit" {
        "hevc_8bit"
    } else {
        "h264_8bit"
    };
    for (field, value) in [
        ("/identities/device_sha256", json!(SNAPSHOT)),
        ("/identities/package_sha256", json!(SNAPSHOT)),
        ("/identities/package_verification_sha256", json!(PLANAR)),
        ("/identities/owner_preflight_report_sha256", json!(OTHER)),
        ("/fixture_id", json!(other_fixture)),
        ("/fixture_sha256", json!(PIXELS)),
        ("/component_decode_case_sha256", json!(PLANAR)),
        ("/recorded_epoch_seconds", json!(100 + 12 * 60 + 1)),
        ("/qualifies_release", json!(true)),
    ] {
        let mut invalid = document.clone();
        *invalid
            .pointer_mut(field)
            .context("Missing NVDEC custody field")? = value;
        ensure!(
            validate(&invalid, &Value::Null).is_err(),
            "The NVDEC parser accepted altered custody at {field}"
        );
    }

    let fixture = &corpus["fixtures"][0];
    let inputs = json!({
        "packaged_nvdec_inputs":{(case.product_case_id):{
            "input_sha256":PLANAR,"input":{"fixture":{
                "id":case.fixture_id, "record_sha256":sha256(&serde_json::to_vec(fixture)?),
                "encoded_sha256":OTHER,
            }},
        }},
        "product_plan_preparation":{"prepared_cases":[{
            "id":case.product_case_id,"scope":"packaged_application","input_sha256":PLANAR,
        }]},
    });
    let mut bound = document.clone();
    bound["product_case"] = json!({
        "id":case.product_case_id,"scope":"packaged_application","input_sha256":PLANAR,
        "owner_case_inputs_sha256":SNAPSHOT,
    });
    validate(&bound, &inputs)?;
    validate(document, &inputs)?;
    ensure!(
        validate(&bound, &Value::Null).is_err(),
        "An unprepared NVDEC observation asserted a product binding"
    );
    let mut failed = bound.clone();
    failed["observation"] =
        json!({"status":"supported_but_failed","reason":super::GENERIC_FAILURE});
    ensure!(
        validate(&failed, &inputs).is_err(),
        "The NVDEC product binding requires a retained case observation"
    );
    for (field, value) in [
        ("id", json!("unrelated_case")),
        ("scope", json!("component_preflight")),
        ("input_sha256", json!(OTHER)),
        ("owner_case_inputs_sha256", json!(OTHER)),
        ("qualifies_release", json!(true)),
    ] {
        let mut invalid = bound.clone();
        invalid["product_case"][field] = value;
        ensure!(
            validate(&invalid, &inputs).is_err(),
            "The NVDEC product binding accepted altered {field}"
        );
    }
    Ok(())
}

fn check_case(
    fixture: &str,
    filename: &str,
    codec: &str,
    depth: u8,
    profile: &str,
    graph: &str,
) -> Result<()> {
    let input = format!("{fixture}:{OTHER}");
    let (case, selected_sha) = selection(&input)?;
    ensure!(
        case.fixture_id == fixture && case.report == filename && selected_sha == OTHER,
        "The NVDEC selection chose a different report"
    );
    let (label, planar_format, decoded_bytes, surface, other_surface) = if depth == 10 {
        (
            if codec == "av1" { "Main" } else { "Main 10" },
            "yuv420p10le",
            1_179_648,
            "cuda_p010le",
            "cuda_nv12",
        )
    } else {
        ("Main", "yuv420p", 589_824, "cuda_nv12", "cuda_p010le")
    };
    let component = json!({
        "id": fixture, "status": "supported_and_passed", "codec": codec, "bit_depth": depth,
        "stream": {"codec_name": codec, "codec_type": "video", "profile": label,
            "width": 256, "height": 256, "pix_fmt": planar_format, "avg_frame_rate": "24/1",
            "nb_read_packets": "6", "color_range": "tv", "color_space": "bt709",
            "color_transfer": "bt709", "color_primaries": "bt709"},
        "native_preview_rgba_sha256": PIXELS, "cpu_reference_sha256": PLANAR,
        "cuda_frame_sha256": PLANAR, "decoded_bytes": decoded_bytes,
        "software_surface_rejected": true, "cuda_command_plan_sha256": OTHER,
        "fixture_sha256": OTHER, "elapsed_ms": 1,
    });
    let mut passed = base_observation(true, "supported_and_passed");
    passed["gpu"] = json!({
        "bytes": 57_600, "rgba_sha256": PIXELS, "profile": profile,
        "decoded_surface": surface, "device_snapshot_sha256": SNAPSHOT,
        "native_closure": {"observation_id": "12345678-1234-4321-8123-123456789abc",
            "graph_sha256": graph, "active_processes": 0, "outputs_joined": true,
            "coordinator_joined": true, "reservation_released": true},
    });
    validate_observation(case, &passed, &component)?;
    let report = report(case, &passed, &component)?;
    check_decoding(&report)?;
    check_custody(case, &report, &component)?;
    let other_profile = if codec == "h264" {
        "hevc_nvdec_main_8bit_matroska"
    } else {
        "h264_nvdec_8bit_matroska"
    };
    for (field, value) in [
        ("/gpu/rgba_sha256", json!(OTHER)),
        ("/gpu/device_snapshot_sha256", json!("malformed")),
        ("/gpu/native_closure/graph_sha256", json!(OTHER)),
        ("/gpu/native_closure/active_processes", json!(1)),
        ("/gpu/native_closure/reservation_released", json!(false)),
        ("/gpu/profile", json!(other_profile)),
        ("/gpu/decoded_surface", json!("software_nv12")),
        ("/gpu/decoded_surface", json!(other_surface)),
        ("/cpu/rgba_sha256", json!(OTHER)),
        ("/source_clock/selected_timestamp", json!(42)),
        ("/component_decode_passed", json!(false)),
    ] {
        let mut invalid = passed.clone();
        *invalid
            .pointer_mut(field)
            .context("Missing NVDEC fixture field")? = value;
        ensure!(
            validate_observation(case, &invalid, &component).is_err(),
            "The NVDEC parser accepted substituted evidence at {field}"
        );
    }
    let mut wrong_reference = component.clone();
    wrong_reference["native_preview_rgba_sha256"] = json!(OTHER);
    ensure!(
        validate_observation(case, &passed, &wrong_reference).is_err(),
        "The NVDEC parser accepted a substituted component reference"
    );

    if depth == 10 {
        for (field, value) in [
            ("/bit_depth", json!(8)),
            (
                "/stream/profile",
                json!(if codec == "av1" { "High" } else { "Main" }),
            ),
            ("/stream/pix_fmt", json!("yuv420p")),
        ] {
            let mut invalid = component.clone();
            *invalid
                .pointer_mut(field)
                .context("Missing Main 10 component field")? = value;
            ensure!(
                validate_observation(case, &passed, &invalid).is_err(),
                "The Main 10 parser accepted a mismatched component at {field}"
            );
        }
    }

    let generic = json!({"status": "supported_but_failed",
        "reason": "Packaged preview, refusal, clock or native owner settlement did not match"});
    validate_observation(case, &generic, &component)?;
    let mut refused = base_observation(true, "supported_but_failed");
    refused["reason"] =
        json!("The packaged owner could not admit the selected NVIDIA decode route");
    refused["owner_required_error_code"] = json!("GPU_ROUTE_UNAVAILABLE");
    validate_observation(case, &refused, &component)?;
    let mut not_run = base_observation(false, "not_run");
    not_run["reason"] = json!("Independent component decode did not pass");
    let failed_component = json!({"id": fixture, "status": "supported_but_failed",
        "reason": "Parser fixture", "fixture_sha256": OTHER, "elapsed_ms": 1});
    validate_observation(case, &not_run, &failed_component)?;
    ensure!(
        validate_observation(case, &not_run, &component).is_err(),
        "A not-run NVDEC observation accepted a passed component"
    );
    refused["reason"] = json!("Independent component decode did not pass");
    ensure!(
        validate_observation(case, &refused, &component).is_err(),
        "The NVDEC parser accepted a prerequisite reason for a route refusal"
    );
    Ok(())
}

pub(super) fn self_check() -> Result<()> {
    check_case(
        "h264_8bit",
        "owner-application-nvdec-observation.json",
        "h264",
        8,
        "h264_nvdec_8bit_matroska",
        "116836157d6062c5f8d410fd8b679caf81eef6be73fc26486dc883f28720e81c",
    )?;
    check_case(
        "hevc_8bit",
        "owner-application-nvdec-hevc-observation.json",
        "hevc",
        8,
        "hevc_nvdec_main_8bit_matroska",
        "460b49a48a409547d07a7cc8dfd8eda26fb80552cc1ea0896bab489d276bd183",
    )?;
    check_case(
        "av1_8bit",
        "owner-application-nvdec-av1-observation.json",
        "av1",
        8,
        "av1_nvdec_main_8bit_matroska",
        "7fe7529b361359978a862c24dca2736193c3f23f26cabd9a5eb9fdb97b962c9f",
    )?;
    check_case(
        "hevc_10bit",
        "owner-application-nvdec-hevc-main10-observation.json",
        "hevc",
        10,
        "hevc_nvdec_main10_10bit_matroska",
        "a64e4ca7bd3ee98ce2aee165e470a498e1b8f5c7100926a9d95144b20dacec6d",
    )?;
    check_case(
        "av1_10bit",
        "owner-application-nvdec-av1-main10-observation.json",
        "av1",
        10,
        "av1_nvdec_main_10bit_matroska",
        "c58898e49be29878692b1726c4f3e955e6311bd9a4dc242f010bde45ec0bd2b1",
    )?;
    for fixture in ["av1_12bit", "../h264_8bit", "h264_8bit,hevc_8bit"] {
        ensure!(
            selection(&format!("{fixture}:{OTHER}")).is_err(),
            "The NVDEC import accepted an unsupported fixture selector"
        );
    }
    for digest in [
        "",
        "1234",
        &"0".repeat(64),
        &"A".repeat(64),
        &format!("{OTHER}:{OTHER}"),
    ] {
        ensure!(
            selection(&format!("h264_8bit:{digest}")).is_err(),
            "The NVDEC import accepted an invalid digest selector"
        );
    }
    Ok(())
}
