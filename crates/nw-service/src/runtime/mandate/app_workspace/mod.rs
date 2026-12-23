//! Service-layer dispatch and atomic durable JSON persistence for Mandate Wave 2A.

use std::fs::{self, File};
use std::io::Write;
use std::path::{Path, PathBuf};

use nw_domain::{
    DomainError, Result,
    mandate::app_workspace::{AppWorkspaceState, apply_operation, lookup},
};
use serde_json::Value;

#[cfg(test)]
mod tests;

/// Durable state filename stored inside `--data-dir`.
pub const STATE_FILE: &str = "mandate-app-state.json";

/// Resolve the durable JSON state path under `data_dir`.
pub fn state_path(data_dir: &Path) -> PathBuf {
    data_dir.join(STATE_FILE)
}

/// Dispatch one canonical Wave 2A operation against `state`.
pub fn dispatch(state: &mut AppWorkspaceState, id: &str, params: Value) -> Result<Value> {
    if lookup(id).is_none() {
        return Err(DomainError::new(
            "UNKNOWN_COMMAND",
            format!("Command '{id}' is not registered in mandate::app_workspace"),
        ));
    }
    apply_operation(state, id, &params)
}

/// Load `AppWorkspaceState` from disk, returning defaults if the file does not exist yet.
pub fn load_json(path: &Path) -> Result<AppWorkspaceState> {
    if !path.exists() {
        return Ok(AppWorkspaceState::default());
    }
    let bytes = fs::read(path).map_err(|err| {
        DomainError::new(
            "IO_ERROR",
            format!(
                "Failed to read app workspace state '{}': {err}",
                path.display()
            ),
        )
    })?;
    serde_json::from_slice(&bytes).map_err(|err| {
        DomainError::new(
            "INVALID_RECORD",
            format!(
                "Failed to parse app workspace state '{}': {err}",
                path.display()
            ),
        )
    })
}

/// Atomically persist `AppWorkspaceState` via temporary file, `sync_all`, and rename.
pub fn save_json(path: &Path, state: &AppWorkspaceState) -> Result<()> {
    let parent = path.parent().ok_or_else(|| {
        DomainError::new(
            "VALIDATION_ERROR",
            "State path must have a parent directory",
        )
    })?;
    fs::create_dir_all(parent).map_err(|err| {
        DomainError::new(
            "IO_ERROR",
            format!(
                "Failed to create state directory '{}': {err}",
                parent.display()
            ),
        )
    })?;
    let bytes = serde_json::to_vec_pretty(state).map_err(|err| {
        DomainError::new(
            "VALIDATION_ERROR",
            format!("Failed to serialize app workspace state: {err}"),
        )
    })?;
    let tmp_name = format!(
        ".{}.tmp-{}",
        path.file_name()
            .and_then(|n| n.to_str())
            .unwrap_or(STATE_FILE),
        std::process::id()
    );
    let tmp_path = parent.join(tmp_name);
    {
        let mut file = File::create(&tmp_path).map_err(|err| {
            DomainError::new(
                "IO_ERROR",
                format!(
                    "Failed to create temp state file '{}': {err}",
                    tmp_path.display()
                ),
            )
        })?;
        file.write_all(&bytes).map_err(|err| {
            DomainError::new(
                "IO_ERROR",
                format!(
                    "Failed to write temp state file '{}': {err}",
                    tmp_path.display()
                ),
            )
        })?;
        file.sync_all().map_err(|err| {
            DomainError::new(
                "IO_ERROR",
                format!(
                    "Failed to sync temp state file '{}': {err}",
                    tmp_path.display()
                ),
            )
        })?;
    }
    if path.exists() {
        let _ = fs::remove_file(path);
    }
    fs::rename(&tmp_path, path).map_err(|err| {
        let _ = fs::remove_file(&tmp_path);
        DomainError::new(
            "IO_ERROR",
            format!("Failed to commit state file '{}': {err}", path.display()),
        )
    })
}
