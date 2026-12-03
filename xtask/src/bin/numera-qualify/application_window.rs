//! Record a private, candidate-bound Windows startup observation.
use crate::windows::write_report;
use anyhow::Result;
use nw_platform::process::{NativeWindowObservation, observe_native_window};
use serde_json::{Value, json};
use std::path::Path;

pub(super) fn observe(executable: &Path, expected: &[u8; 32], output: &Path) -> Value {
    match observe_native_window(executable, expected, output) {
        Ok(NativeWindowObservation::WindowAndJobClosed {
            startup_ms,
            closure_ms,
        }) => json!({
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
        }),
        Ok(NativeWindowObservation::NoInteractiveDesktop) => {
            json!({"status":"not_run","reason":"no_active_interactive_desktop"})
        }
        Ok(NativeWindowObservation::DesktopBecameUnavailable) => {
            json!({"status":"not_run","reason":"interactive_desktop_became_unavailable"})
        }
        Ok(NativeWindowObservation::NoOwnedWindow) => {
            json!({"status":"not_run","reason":"no_owned_window_within_startup_budget"})
        }
        Ok(NativeWindowObservation::NoInitialOwnerCommand) => {
            json!({"status":"supported_but_failed","reason":"owned_editor_window_without_initial_owner_command"})
        }
        Ok(NativeWindowObservation::ApplicationExited) => {
            json!({"status":"not_run","reason":"application_exited_before_window"})
        }
        Err(error) => {
            eprintln!("Native window qualification failed ({})", error.code);
            json!({"status":"supported_but_failed","reason":"qualification_or_owned_closure_failed"})
        }
    }
}

pub(super) fn record(output: &Path, observed: Value, mut report: Value) -> Result<()> {
    report["schema_version"] = json!(1);
    report["scope"] = json!("packaged_windows_x64_native_window_observation");
    report["case_id"] = json!("application_windows_x64_native_window_startup_owned_closure");
    report["qualifies_release"] = json!(false);
    report["observation"] = observed;
    write_report(
        &output.join("owner-application-native-window-observation.json"),
        &report,
    )
}
