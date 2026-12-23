//! Record private, candidate-bound Windows startup observations.
use crate::{
    case_inputs,
    desktop_cpu_observation::WINDOW_REPORT,
    owner_case_inputs,
    proof_files::{hash_bytes, hash_file},
    windows::write_report,
};
use anyhow::{Result, ensure};
use nw_platform::{
    files::{DirectoryStamp, SourceStamp},
    process::{NativeWindowObservation, observe_native_window},
    security::write_private,
};
use serde_json::{Value, json};
use std::{
    ffi::OsStr,
    io::{Read, Write},
    path::Path,
};

const FRAME_FILE: &str = "owner-application-native-renderer-readback.json";
const FRAME_SCOPE: &str = "packaged_windows_x64_native_renderer_readback";
const FOOTPRINT_FILE: &str = "owner-application-native-ready-working-set.json";
const FOOTPRINT_LIMIT: u64 = 16 * 1024;

pub(super) struct Observed {
    window: Value,
    renderer: Value,
    footprint: Value,
}

fn unavailable_footprint(reason: &str) -> Value {
    json!({"status":"unavailable","reason":reason,"peak_sampled_working_set_bytes":null})
}

fn unavailable(window: Value) -> Observed {
    Observed {
        window,
        renderer: json!({"status":"not_run","reason":"owned_window_startup_and_closure_unverified"}),
        footprint: unavailable_footprint("owned_window_startup_and_closure_unverified"),
    }
}

pub(super) fn observe(
    executable: &Path,
    expected: &[u8; 32],
    output: &Path,
    observe_readback: bool,
) -> Observed {
    match observe_native_window(executable, expected, output, observe_readback) {
        Ok(NativeWindowObservation::WindowAndJobClosed {
            startup_ms,
            closure_ms,
            readback,
            ready_owner_job,
            ready_footprint,
        }) => {
            let mut window = json!({
                "status":"supported_and_passed",
                "same_owned_visible_top_level_window_twice":true,
                "initial_owner_command":"assets.list",
                "initial_owner_command_code":"OK",
                "primary_signaled":true,
                "active_processes":0,
                "owned_visible_window_absent_after_closure":true,
                "closure_method":"private_windows_job",
                "graceful_shutdown_exercised":false,
                "startup_ms":startup_ms,"closure_ms":closure_ms,
            });
            if let Some(job) = ready_owner_job {
                window["ready_owner_job"] = json!({
                    "active_processes_in_ready_window":job.active_processes,
                    "total_processes_through_closure":job.total_processes,
                    "observed_ms":job.observed_ms,
                });
            }
            Observed {
                window,
                footprint: match ready_footprint {
                    Some(Ok(ready)) => json!({
                        "status":"observed",
                        "sample_interval_ms":ready.sample_interval_ms,
                        "max_sample_skew_ms":ready.max_sample_skew_ms,
                        "observed_span_ms":ready.samples.last().map(|sample| sample.0),
                        "active_processes_per_sample":2,
                        "cumulative_processes_through_closure":2,
                        "peak_sampled_working_set_bytes":ready.samples.iter().map(|sample| sample.1).max(),
                        "samples":ready.samples,
                    }),
                    Some(Err(reason)) => unavailable_footprint(reason),
                    None => unavailable_footprint("prepared_ready_window_not_requested"),
                },
                renderer: match readback {
                    Some(frame) => json!({
                        "status":"observed",
                        "readback":"egui_glow_root_viewport_rgba",
                        "width":frame.width,"height":frame.height,"rgba_sha256":frame.rgba_sha256,
                        "window_and_readback_observed_ms":frame.observed_ms,
                    }),
                    None => {
                        json!({"status":"not_run","reason":"bounded_owned_readback_unavailable"})
                    }
                },
            }
        }
        Ok(NativeWindowObservation::NoInteractiveDesktop) => {
            unavailable(json!({"status":"not_run","reason":"no_active_interactive_desktop"}))
        }
        Ok(NativeWindowObservation::DesktopBecameUnavailable) => unavailable(
            json!({"status":"not_run","reason":"interactive_desktop_became_unavailable"}),
        ),
        Ok(NativeWindowObservation::NoOwnedWindow) => unavailable(
            json!({"status":"not_run","reason":"no_owned_window_within_startup_budget"}),
        ),
        Ok(NativeWindowObservation::NoInitialOwnerCommand) => unavailable(
            json!({"status":"supported_but_failed","reason":"owned_editor_window_without_initial_owner_command"}),
        ),
        Ok(NativeWindowObservation::ApplicationExited) => {
            unavailable(json!({"status":"not_run","reason":"application_exited_before_window"}))
        }
        Err(error) => {
            eprintln!("Native window qualification failed ({})", error.code);
            unavailable(
                json!({"status":"supported_but_failed","reason":"qualification_or_owned_closure_failed"}),
            )
        }
    }
}

fn original(root: &DirectoryStamp, name: &str, expected: &Value) -> Result<(SourceStamp, String)> {
    let stamp = root.open_child_source(OsStr::new(name))?;
    let mut actual = Vec::new();
    stamp
        .try_clone_file()?
        .take(FOOTPRINT_LIMIT + 1)
        .read_to_end(&mut actual)?;
    let mut recorded = serde_json::to_vec_pretty(expected)?;
    recorded.push(b'\n');
    ensure!(
        actual.len() as u64 <= FOOTPRINT_LIMIT && actual == recorded,
        "Ready working-set source report changed after recording"
    );
    stamp.revalidate()?;
    Ok((stamp, hash_bytes(&actual)))
}

fn write_footprint(
    output: &Path,
    (window, renderer): (&Value, &Value),
    observation: Value,
) -> Result<()> {
    let root = DirectoryStamp::capture_resolved(output)?;
    let (window_source, window_sha256) = original(&root, WINDOW_REPORT, window)?;
    let (renderer_source, renderer_sha256) = original(&root, FRAME_FILE, renderer)?;
    let mut bytes = serde_json::to_vec_pretty(&json!({
        "schema_version":1,
        "scope":"packaged_windows_x64_native_ready_workspace_working_set",
        "source_sha":renderer["source_sha"],
        "candidate_sha256":renderer["candidate_sha256"],
        "bundle_manifest_sha256":renderer["bundle_manifest_sha256"],
        "application_sha256":renderer["application_sha256"],
        "profile_sha256":renderer["profile_sha256"],
        "harness_sha256":renderer["harness_sha256"],
        "owner_preflight_receipt_sha256":renderer["owner_preflight_receipt_sha256"],
        "owner_preflight_report_sha256":renderer["owner_preflight_report_sha256"],
        "owner_case_inputs_sha256":renderer["owner_case_inputs_sha256"],
        "window_case_input_sha256":window["case_input_sha256"],
        "renderer_case_input_sha256":renderer["case_input_sha256"],
        "window_report_sha256":window_sha256,
        "renderer_report_sha256":renderer_sha256,
        "workload":"native_editor_ready_empty_workspace",
        "metric":"sum_of_same_job_members_current_working_set_bytes",
        "shared_pages_counted_per_process":true,
        "sample_columns":["elapsed_ms","working_set_bytes"],
        "preview_seek_cancel_measured":false,
        "quiescence_measured":false,
        "peak_vram_bytes":null,
        "qualification_case_complete":false,
        "release_qualified":false,
        "observation":observation
    }))?;
    bytes.push(b'\n');
    ensure!(
        bytes.len() as u64 <= FOOTPRINT_LIMIT,
        "Ready working-set report exceeds its byte limit"
    );
    window_source.revalidate()?;
    renderer_source.revalidate()?;
    root.revalidate()?;
    write_private(&root.path().join(FOOTPRINT_FILE), &bytes, false)?;
    Ok(())
}

pub(super) fn record(
    output: &Path,
    observed: Observed,
    family: &Value,
    bundle: &Value,
    inputs: &Value,
) -> Result<Value> {
    let mut window =
        case_inputs::bind(family.clone(), bundle, inputs, "supplemental_native_window");
    window["schema_version"] = json!(1);
    window["scope"] = json!("packaged_windows_x64_native_window_observation");
    window["case_id"] = json!("application_windows_x64_native_window_startup_owned_closure");
    window["qualifies_release"] = json!(false);
    window["observation"] = observed.window;
    let window_path = output.join(WINDOW_REPORT);
    write_report(&window_path, &window)?;
    if inputs.get(owner_case_inputs::NATIVE_FRAME_INPUT).is_none() {
        return Ok(window);
    }

    let mut renderer = case_inputs::bind(
        family.clone(),
        bundle,
        inputs,
        owner_case_inputs::NATIVE_FRAME_INPUT,
    );
    renderer["schema_version"] = json!(1);
    renderer["scope"] = json!(FRAME_SCOPE);
    renderer["case_id"] = json!(owner_case_inputs::NATIVE_FRAME_CASE);
    renderer["qualifies_release"] = json!(false);
    renderer["window_case_input_sha256"] = window["case_input_sha256"].clone();
    renderer["window_observation_sha256"] = json!(hash_file(&window_path)?.1);
    renderer["observation"] = observed.renderer;
    write_report(&output.join(FRAME_FILE), &renderer)?;
    if write_footprint(output, (&window, &renderer), observed.footprint).is_err() {
        let _ = writeln!(
            std::io::stderr(),
            "Unable to retain the supplemental ready-window working-set observation."
        );
    }
    Ok(window)
}
