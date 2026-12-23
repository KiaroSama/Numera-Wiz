//! Synthetic conformance inputs for the exact reviewed report parser.

use super::{
    CPU_FAILURE, FAILURE, GPU_REJECTION_CASE, GPU_REJECTION_INPUT, MAX_REPORT_BYTES,
    ReviewedRefusal, SKIPPED, cpu_reference, decode_report, owner_case_inputs, selection, sha256,
    validate_report,
};
use crate::preflight_contract::{FRAMES, HEIGHT, WIDTH, owner_observation::refusal_readiness};
use anyhow::{Result, ensure};
use serde_json::{Value, json};

fn paired_fixture() -> Result<(Value, Value, Value, Value)> {
    let candidate = json!({"schema_version":1,"owner_target":{
        "platform":"windows-x64","application_sha256":"a".repeat(64),"profile_sha256":"b".repeat(64)
    }});
    let corpus = json!({"schema_version":1,"candidate_sha256":"c".repeat(64),"fixtures":[{
        "id":"h264_8bit","encoded":{"sha256":"d".repeat(64),"bytes":123},
        "cpu_reference_sha256":"e".repeat(64),"decoded_bytes":FRAMES*WIDTH*HEIGHT*3/2
    }]});
    let mut preflight = json!({
        "candidate_sha256":"c".repeat(64),"harness_sha256":"f".repeat(64),
        "decode_fixtures_sha256":sha256(&serde_json::to_vec(&corpus)?),"device_policy_sha256":"9".repeat(64),
        "source_sha":"3".repeat(40),"bundle_manifest_sha256":"4".repeat(64),
        "application_sha256":"a".repeat(64),"profile_sha256":"b".repeat(64),"device_sha256":"5".repeat(64),
        "owner_receipt_sha256":"6".repeat(64),"owner_report_sha256":"7".repeat(64),"recorded_epoch_seconds":1000,
    });
    let plan = owner_case_inputs::build_legacy_preparation(&candidate, &preflight, &corpus)?;
    preflight["owner_case_inputs_sha256"] = json!(sha256(&serde_json::to_vec(&plan)?));
    preflight["cpu_reference_input_sha256"] = plan["cpu_reference"]["input_sha256"].clone();
    let planned = plan[GPU_REJECTION_INPUT].clone();
    let cpu =
        json!({"recorded_epoch_seconds":1070,"observation":{"status":"supported_and_passed"}});
    let report = json!({
        "schema_version":1,"scope":"packaged_application_required_gpu_rejection","case_id":GPU_REJECTION_CASE,
        "release_qualified":false,"source_sha":preflight["source_sha"],"candidate_sha256":preflight["candidate_sha256"],
        "bundle_manifest_sha256":preflight["bundle_manifest_sha256"],"application_sha256":preflight["application_sha256"],
        "profile_sha256":preflight["profile_sha256"],"harness_sha256":preflight["harness_sha256"],
        "device_sha256":preflight["device_sha256"],"device_policy_sha256":preflight["device_policy_sha256"],
        "decode_fixtures_sha256":preflight["decode_fixtures_sha256"],"owner_case_inputs_sha256":preflight["owner_case_inputs_sha256"],
        "case_input_sha256":planned["input_sha256"],"owner_preflight_receipt_sha256":preflight["owner_receipt_sha256"],
        "owner_preflight_report_sha256":preflight["owner_report_sha256"],"recorded_epoch_seconds":1070,
        "observation":{
            "status":"supported_and_passed","elapsed_ms":750,"request_id":planned["input"]["recipe"]["request_id"],
            "request_sha256":"1".repeat(64),"response_sha256":"2".repeat(64),"selected_device_review_sha256":"8".repeat(64),
            "refusal":planned["input"]["recipe"]["expected_refusal"],"jobs_before":0,"jobs_after":0,"output_published":false,
            "owner_job_closure":{"session_id":1,"child_spawned":true,"child_reaped":true,"outputs_joined":true,
                "namespace_cleaned":true,"coordinator_joined":true},
            "cpu_reference_observation_sha256":sha256(&serde_json::to_vec(&cpu["observation"])?),
            "unchanged_source":planned["input"]["fixture"]["encoded"],
        }
    });
    Ok((report, preflight, planned, cpu))
}

pub(super) fn self_check() -> Result<()> {
    let first = "a".repeat(64);
    let second = "b".repeat(64);
    let pair = format!("{first}:{second}");
    ensure!(
        selection(&pair)? == (first.as_str(), second.as_str()),
        "The selector must retain both exact digests"
    );
    for invalid in [
        first.clone(),
        format!("{pair}:a"),
        format!("{first}:{}", "0".repeat(64)),
        format!("{first}:{}", second.to_uppercase()),
    ] {
        ensure!(
            selection(&invalid).is_err(),
            "Invalid reviewed paired import selector accepted"
        );
    }

    let (report, preflight, planned, cpu) = paired_fixture()?;
    let bytes = serde_json::to_vec(&report)?;
    let repeat_key = br#"{"scope":"one","scope":"two"}"#;
    let oversized = vec![b' '; MAX_REPORT_BYTES as usize + 1];
    ensure!(
        decode_report(&bytes, &sha256(&bytes))? == report
            && decode_report(&bytes, &second).is_err()
            && decode_report(repeat_key, &sha256(repeat_key)).is_err()
            && decode_report(&oversized, &sha256(&oversized)).is_err(),
        "The strict refusal parser accepted unreviewed, duplicate or oversized input"
    );
    validate_report(&report, &preflight, &planned, &cpu)?;
    for (field, value) in [
        ("case_input_sha256", json!(first)),
        ("owner_case_inputs_sha256", json!(first)),
        ("owner_preflight_report_sha256", json!(first)),
        ("release_qualified", json!(true)),
        ("device_sha256", json!(first)),
        ("decode_fixtures_sha256", json!(first)),
        ("application_sha256", json!(second)),
        ("recorded_epoch_seconds", json!(999)),
        ("recorded_epoch_seconds", json!(1721)),
        ("recorded_epoch_seconds", json!(1071)),
    ] {
        let mut wrong = report.clone();
        wrong[field] = value;
        ensure!(
            validate_report(&wrong, &preflight, &planned, &cpu).is_err(),
            "Wrong refusal family accepted: {field}"
        );
    }
    ensure!(
        validate_report(&report, &preflight, &Value::Null, &cpu).is_err(),
        "An unprepared rejection case passed"
    );
    for (field, value) in [
        ("elapsed_ms", json!(-1)),
        ("request_id", json!("other")),
        ("selected_device_review_sha256", json!("other")),
        ("jobs_before", json!(1)),
        ("jobs_after", json!(1)),
        ("output_published", json!(true)),
        ("cpu_reference_observation_sha256", json!(first)),
        ("unchanged_source", json!({"sha256":first,"bytes":123})),
        (
            "refusal",
            json!({"code":"GPU_ROUTE_UNAVAILABLE","field":"settings.compute.profile","retryable":false}),
        ),
        ("peak_vram_bytes", json!(0)),
        ("peak_rss_bytes", json!(0)),
    ] {
        let mut wrong = report.clone();
        wrong["observation"][field] = value;
        ensure!(
            validate_report(&wrong, &preflight, &planned, &cpu).is_err(),
            "Invalid strict refusal claim accepted: {field}"
        );
    }
    let mut unsettled = report.clone();
    unsettled["observation"]["owner_job_closure"]["child_reaped"] = json!(false);
    ensure!(
        validate_report(&unsettled, &preflight, &planned, &cpu).is_err(),
        "An unsettled owner passed strict refusal import"
    );

    let mut failed = report.clone();
    failed["observation"] = json!({"status":"supported_but_failed","reason":FAILURE});
    validate_report(&failed, &preflight, &planned, &cpu)?;
    let mut skipped = report.clone();
    skipped["observation"] = json!({"status":"not_run","reason":SKIPPED});
    let failed_cpu = json!({"recorded_epoch_seconds":1070,"observation":{"status":"supported_but_failed","reason":CPU_FAILURE}});
    validate_report(&skipped, &preflight, &planned, &failed_cpu)?;
    ensure!(
        validate_report(&skipped, &preflight, &planned, &cpu).is_err()
            && validate_report(&failed, &preflight, &planned, &failed_cpu).is_err()
            && validate_report(&report, &preflight, &planned, &failed_cpu).is_err(),
        "Rejection result accepted a contradictory CPU prerequisite"
    );
    failed["observation"]["reason"] = json!("Other failure");
    ensure!(
        validate_report(&failed, &preflight, &planned, &cpu).is_err(),
        "An unrecognized refusal failure passed"
    );
    check_cpu_recording_windows(&report, &preflight, &planned, &cpu)
}

fn check_cpu_recording_windows(
    refusal: &Value,
    preflight: &Value,
    planned: &Value,
    cpu: &Value,
) -> Result<()> {
    let mut refusal = refusal.clone();
    refusal["recorded_epoch_seconds"] = json!(1020);
    let mut cpu = json!({
        "schema_version":1,"scope":"packaged_windows_x64_cpu_reference_observation",
        "case_id":owner_case_inputs::CPU_CASE,"qualifies_release":false,
        "source_sha":preflight["source_sha"],"candidate_sha256":preflight["candidate_sha256"],
        "bundle_manifest_sha256":preflight["bundle_manifest_sha256"],"application_sha256":preflight["application_sha256"],
        "profile_sha256":preflight["profile_sha256"],"harness_sha256":preflight["harness_sha256"],
        "owner_case_inputs_sha256":preflight["owner_case_inputs_sha256"],"case_input_sha256":preflight["cpu_reference_input_sha256"],
        "owner_preflight_receipt_sha256":preflight["owner_receipt_sha256"],"owner_preflight_report_sha256":preflight["owner_report_sha256"],
        "observation":cpu["observation"],
    });
    for (epoch, standalone, paired) in [
        (1060, true, true),
        (1061, false, true),
        (1720, false, true),
        (1721, false, false),
    ] {
        cpu["recorded_epoch_seconds"] = json!(epoch);
        let expected = sha256(&serde_json::to_vec(&cpu)?);
        let distinct = sha256(b"a different reviewed CPU reference");
        let pair = ReviewedRefusal(json!({"reviewed_cpu_reference":{"sha256":expected}}));
        for (evidence, digest, accepted) in [
            (None, expected.as_str(), standalone),
            (Some(&pair), distinct.as_str(), standalone),
            (Some(&pair), expected.as_str(), paired),
        ] {
            let window = cpu_reference::recording_window(evidence, digest);
            ensure!(
                cpu_reference::validate_reviewed_report(&cpu, preflight, window).is_ok()
                    == accepted,
                "CPU recording used the wrong authenticated window at epoch {epoch}"
            );
        }
        let authenticated = cpu_reference::authenticated_recording_window(
            Some(uuid::Uuid::from_u128(1)),
            cpu_reference::recording_window(None, &expected),
        );
        ensure!(
            cpu_reference::validate_reviewed_report(&cpu, preflight, authenticated).is_ok()
                == paired,
            "Standalone v2 CPU timing differs from its authenticated window at epoch {epoch}"
        );
        ensure!(
            validate_report(&refusal, preflight, planned, &cpu).is_ok() == paired,
            "The paired CPU and strict refusal disagree at epoch {epoch}"
        );
    }
    cpu["recorded_epoch_seconds"] = json!(1060);
    let readiness = refusal_readiness(&refusal, &cpu, preflight, planned)?;
    ensure!(
        readiness["id"] == GPU_REJECTION_CASE
            && readiness["observed_outcome"] == "observed_required_device_refusal"
            && readiness["qualification_case_complete"] == false
            && readiness["samples"]
                == json!({"elapsed_ms":750,"peak_rss_bytes":null,"peak_vram_bytes":null})
            && readiness["observed"]["request_sha256"] == refusal["observation"]["request_sha256"]
            && readiness["observed"]["selected_device_review_sha256"]
                == refusal["observation"]["selected_device_review_sha256"],
        "The readiness projection must bind the real request and omit unmeasured resources"
    );
    let mut failed = refusal.clone();
    failed["observation"] = json!({"status":"supported_but_failed","reason":FAILURE});
    let readiness = refusal_readiness(&failed, &cpu, preflight, planned)?;
    ensure!(
        readiness["observed_outcome"] == "observer_failed"
            && readiness["observed"].is_null()
            && readiness["samples"]["elapsed_ms"].is_null(),
        "An unsuccessful observation must not supply measured or accepted results"
    );
    cpu["recorded_epoch_seconds"] = json!(1061);
    cpu["case_input_sha256"] = json!("e".repeat(64));
    ensure!(
        refusal_readiness(&refusal, &cpu, preflight, planned).is_err(),
        "The readiness manifest accepted a different prepared CPU input"
    );
    ensure!(
        cpu_reference::validate_reviewed_report(&cpu, preflight, 720).is_err(),
        "The paired window cannot admit a different CPU case input"
    );
    Ok(())
}
