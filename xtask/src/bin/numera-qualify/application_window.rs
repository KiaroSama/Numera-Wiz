//! Record private, candidate-bound Windows startup observations.
use crate::{case_inputs, owner_case_inputs, proof_files::hash_file, windows::write_report};
use anyhow::Result;
use nw_platform::process::{NativeWindowObservation, observe_native_window};
use serde_json::{Value, json};
use std::path::Path;

const WINDOW_FILE: &str = "owner-application-native-window-observation.json";
const FRAME_FILE: &str = "owner-application-native-renderer-readback.json";
const FRAME_SCOPE: &str = "packaged_windows_x64_native_renderer_readback";

pub(super) struct Observed {
    window: Value,
    renderer: Value,
}

fn unavailable(window: Value) -> Observed {
    Observed {
        window,
        renderer: json!({"status":"not_run","reason":"owned_window_startup_and_closure_unverified"}),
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

pub(super) fn record(
    output: &Path,
    observed: Observed,
    family: &Value,
    bundle: &Value,
    inputs: &Value,
) -> Result<()> {
    let mut window =
        case_inputs::bind(family.clone(), bundle, inputs, "supplemental_native_window");
    window["schema_version"] = json!(1);
    window["scope"] = json!("packaged_windows_x64_native_window_observation");
    window["case_id"] = json!("application_windows_x64_native_window_startup_owned_closure");
    window["qualifies_release"] = json!(false);
    window["observation"] = observed.window;
    let window_path = output.join(WINDOW_FILE);
    write_report(&window_path, &window)?;
    if inputs.get(owner_case_inputs::NATIVE_FRAME_INPUT).is_none() {
        return Ok(());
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
    write_report(&output.join(FRAME_FILE), &renderer)
}
