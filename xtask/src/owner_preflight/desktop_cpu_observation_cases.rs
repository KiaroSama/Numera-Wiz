//! Check the derived manifest without creating or importing hardware evidence.
use super::{desktop_cpu_import::verify_pair, sha256};
use crate::desktop_cpu_observation::{self as paired, Leaf};
use anyhow::{Result, ensure};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use uuid::Uuid;

fn wire(report: &Value) -> Result<Vec<u8>> {
    let mut bytes = serde_json::to_vec_pretty(report)?;
    bytes.push(b'\n');
    Ok(bytes)
}

pub(super) fn self_check() -> Result<()> {
    let invocation = Uuid::parse_str("2ffd6cf9-ae2e-4b72-9d52-b6cfa487c1d5")?;
    let family = json!({
        "source_sha":"1".repeat(40), "candidate_sha256":"2".repeat(64),
        "application_sha256":"3".repeat(64), "profile_sha256":"4".repeat(64),
        "harness_sha256":"5".repeat(64), "bundle_manifest_sha256":"6".repeat(64),
        "owner_preflight_receipt_sha256":"7".repeat(64), "owner_preflight_report_sha256":"8".repeat(64),
        "owner_case_inputs_sha256":"9".repeat(64), "decode_fixtures_sha256":"a".repeat(64),
        "device_policy_sha256":"b".repeat(64), "device_sha256":"c".repeat(64),
    });
    let input_window = json!("d".repeat(64));
    let input_cpu = json!("e".repeat(64));
    let report = |scope: &str, case: &str, input: &Value| {
        let mut leaf = family.clone();
        if let Some(fields) = leaf.as_object_mut() {
            for field in [
                "decode_fixtures_sha256",
                "device_policy_sha256",
                "device_sha256",
            ] {
                fields.remove(field);
            }
        }
        leaf["schema_version"] = json!(1);
        leaf["scope"] = json!(scope);
        leaf["case_id"] = json!(case);
        leaf["case_input_sha256"] = input.clone();
        leaf["qualifies_release"] = json!(false);
        leaf["observation"] = json!({"status":"supported_and_passed"});
        leaf
    };
    let mut window = report(
        "packaged_windows_x64_native_window_observation",
        "application_windows_x64_native_window_startup_owned_closure",
        &input_window,
    );
    let mut cpu = report(
        "packaged_windows_x64_cpu_reference_observation",
        "application_cpu_only_reference",
        &input_cpu,
    );
    cpu["recorded_epoch_seconds"] = json!(1010);
    window["observation"] = json!({
        "status":"supported_and_passed",
        "same_owned_visible_top_level_window_twice":true,
        "initial_owner_command":"assets.list",
        "initial_owner_command_code":"OK",
        "primary_signaled":true,
        "active_processes":0,
        "owned_visible_window_absent_after_closure":true,
        "closure_method":"private_windows_job",
        "graceful_shutdown_exercised":false,
        "startup_ms":100,
        "closure_ms":5000,
        "ready_owner_job":{
            "active_processes_in_ready_window":2,
            "total_processes_through_closure":2,
            "observed_ms":301
        }
    });
    let cpu_bytes = wire(&cpu)?;
    let encode = |window: &Value, bytes: &[u8], expected: &Value| {
        paired::encode(
            invocation,
            &family,
            Leaf {
                original: window,
                bytes,
                input_sha256: expected,
            },
            Leaf {
                original: &cpu,
                bytes: &cpu_bytes,
                input_sha256: &input_cpu,
            },
        )
    };

    let window_bytes = wire(&window)?;
    let composite =
        nw_domain::commands::decode_json(&encode(&window, &window_bytes, &input_window)?)?;
    ensure!(
        paired::REPORT == "owner-application-desktop-cpu-baseline-observation.json"
            && composite["invocation_id"] == invocation.simple().to_string()
            && composite["identity"] == family
            && composite["qualifies_release"] == false
            && composite["members"]["native_window"]["name"] == paired::WINDOW_REPORT
            && composite["members"]["native_window"]["bytes"] == window_bytes.len()
            && composite["members"]["native_window"]["sha256"]
                == hex::encode(Sha256::digest(&window_bytes))
            && composite["members"]["cpu_reference"]["name"] == paired::CPU_REPORT
            && composite["members"]["cpu_reference"]["bytes"] == cpu_bytes.len()
            && composite["members"]["cpu_reference"]["sha256"]
                == hex::encode(Sha256::digest(&cpu_bytes)),
        "Derived desktop CPU observation lost exact raw leaf identity"
    );
    let mut preflight = family.clone();
    preflight["recorded_epoch_seconds"] = json!(1000);
    preflight["owner_receipt_sha256"] = family["owner_preflight_receipt_sha256"].clone();
    preflight["owner_report_sha256"] = family["owner_preflight_report_sha256"].clone();
    preflight["supplemental_native_window_input_sha256"] = input_window.clone();
    preflight["cpu_reference_input_sha256"] = input_cpu.clone();
    let verify = |manifest: &[u8], window: &[u8], preflight: &Value| {
        verify_pair(
            [manifest, window, &cpu_bytes],
            &hex::encode(Sha256::digest(manifest)),
            preflight,
            None,
            60,
        )
    };
    let exact = encode(&window, &window_bytes, &input_window)?;
    verify(&exact, &window_bytes, &preflight)?;
    check_invocation(&preflight, &window, &cpu, invocation)?;
    let mut wrong_device = preflight.clone();
    wrong_device["device_sha256"] = json!("9".repeat(64));
    let mut changed_member = composite.clone();
    changed_member["members"]["cpu_reference"]["bytes"] = json!(cpu_bytes.len() + 1);
    let duplicate = format!(
        "{{\"schema_version\":1,{}",
        &std::str::from_utf8(&exact)?[1..]
    );
    ensure!(
        verify(&exact, &window_bytes, &wrong_device).is_err()
            && verify(&wire(&changed_member)?, &window_bytes, &preflight).is_err()
            && verify(duplicate.as_bytes(), &window_bytes, &preflight).is_err(),
        "The private desktop import accepted a mixed device, wrong byte count or repeated member"
    );
    for (pointer, invalid) in [
        ("/observation/startup_ms", json!(99)),
        ("/observation/closure_ms", json!(5001)),
        ("/observation/primary_signaled", json!(false)),
        ("/observation/active_processes", json!(1)),
        ("/observation/ready_owner_job/observed_ms", json!(99)),
        (
            "/observation/ready_owner_job/total_processes_through_closure",
            json!(3),
        ),
    ] {
        let mut wrong = window.clone();
        *wrong.pointer_mut(pointer).expect("fixture field") = invalid;
        let bytes = wire(&wrong)?;
        let rebound = encode(&wrong, &bytes, &input_window)?;
        ensure!(
            verify(&rebound, &bytes, &preflight).is_err(),
            "A hash-authenticated but unsupported Window report passed: {pointer}"
        );
    }

    let mut rewritten = window_bytes.clone();
    rewritten.push(b'\n');
    ensure!(
        encode(&window, &rewritten, &input_window).is_err()
            && encode(&window, &window_bytes, &input_cpu).is_err()
            && encode(&cpu, &cpu_bytes, &input_cpu).is_err(),
        "Derived desktop CPU observation accepted rewritten bytes or a swapped leaf"
    );
    let mut changed = window.clone();
    changed["owner_preflight_receipt_sha256"] = json!("f".repeat(64));
    ensure!(
        encode(&changed, &wire(&changed)?, &input_window).is_err(),
        "Derived desktop CPU observation accepted a different preflight receipt"
    );
    window["observation"]["status"] = json!("not_run");
    ensure!(
        !paired::both_passed(&window, &cpu)
            && encode(&window, &wire(&window)?, &input_window).is_err(),
        "Derived desktop CPU observation accepted an unobserved native window"
    );
    Ok(())
}

fn check_invocation(preflight: &Value, window: &Value, cpu: &Value, id: Uuid) -> Result<()> {
    let another_id = Uuid::parse_str("2ffd6cf9ae2e4b729d52b6cfa487c1d6")?;
    let bind = |id: Uuid| -> Result<(Value, Value, Value)> {
        let report = wire(&json!({
            "schema_version": 2,
            "invocation_id": id.simple().to_string(),
            "measured": "same test observation",
        }))?;
        let receipt = wire(&json!({
            "schema_version": 2,
            "invocation_id": id.simple().to_string(),
            "report": { "bytes": report.len(), "sha256": sha256(&report) },
        }))?;
        let mut origin = preflight.clone();
        let mut window = window.clone();
        let mut cpu = cpu.clone();
        for (parent, leaf, digest) in [
            (
                "owner_receipt_sha256",
                "owner_preflight_receipt_sha256",
                sha256(&receipt),
            ),
            (
                "owner_report_sha256",
                "owner_preflight_report_sha256",
                sha256(&report),
            ),
        ] {
            origin[parent] = json!(digest);
            origin[leaf] = origin[parent].clone();
            window[leaf] = origin[parent].clone();
            cpu[leaf] = origin[parent].clone();
        }
        Ok((origin, window, cpu))
    };
    let (origin, window, cpu) = bind(id)?;
    let (another_origin, _, another_cpu) = bind(another_id)?;
    let window_bytes = wire(&window)?;
    let cpu_bytes = wire(&cpu)?;
    let encode = |id, cpu: &Value, cpu_bytes: &[u8]| {
        paired::encode(
            id,
            &origin,
            Leaf {
                original: &window,
                bytes: &window_bytes,
                input_sha256: &origin["supplemental_native_window_input_sha256"],
            },
            Leaf {
                original: cpu,
                bytes: cpu_bytes,
                input_sha256: &origin["cpu_reference_input_sha256"],
            },
        )
    };
    let verify = |manifest: &[u8], cpu: &[u8]| {
        verify_pair(
            [manifest, &window_bytes, cpu],
            &sha256(manifest),
            &origin,
            Some(id),
            60,
        )
    };
    let exact = encode(id, &cpu, &cpu_bytes)?;
    verify(&exact, &cpu_bytes)?;
    ensure!(
        origin["owner_report_sha256"] != another_origin["owner_report_sha256"]
            && origin["owner_receipt_sha256"] != another_origin["owner_receipt_sha256"]
            && verify(&encode(another_id, &cpu, &cpu_bytes)?, &cpu_bytes).is_err()
            && verify(&exact, &wire(&another_cpu)?).is_err(),
        "The desktop import accepted a rebound invocation or a leaf from another run"
    );
    for (epoch, accepted) in [(999, false), (1061, true), (1720, true), (1721, false)] {
        let mut timed_cpu = cpu.clone();
        timed_cpu["recorded_epoch_seconds"] = json!(epoch);
        let bytes = wire(&timed_cpu)?;
        let manifest = encode(id, &timed_cpu, &bytes)?;
        ensure!(
            verify(&manifest, &bytes).is_ok() == accepted
                && verify_pair(
                    [&manifest, &window_bytes, &bytes],
                    &sha256(&manifest),
                    &origin,
                    None,
                    60,
                )
                .is_err(),
            "The desktop CPU deadline did not respect its authenticated recording window"
        );
    }
    Ok(())
}
