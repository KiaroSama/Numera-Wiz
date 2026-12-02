//! Private re-entry of the already authenticated owner candidate harness.
pub(super) use nw_platform::process::wddm_probe::WORKER_MODE;
use nw_platform::process::wddm_probe::worker_frame;
use std::{ffi::OsString, io::Write, process::ExitCode};

pub(super) fn run(args: impl Iterator<Item = OsString>) -> ExitCode {
    match worker_frame(args) {
        Ok(frame) if std::io::stdout().lock().write_all(&frame).is_ok() => ExitCode::SUCCESS,
        _ => ExitCode::FAILURE,
    }
}
