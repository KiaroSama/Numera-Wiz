//! Thin service dispatch and atomic JSON persistence for the editorial visual mandate slice.

use nw_domain::{
    DomainError, Result,
    mandate::editorial_visual::{EditorialVisualState, apply_operation, lookup_spec},
};
use serde_json::Value;
use std::{
    fs::{self, File},
    io::Write,
    path::Path,
};

/// Check whether `command_id` belongs to the editorial visual mandate slice.
#[cfg(test)]
pub fn handles(command_id: &str) -> bool {
    lookup_spec(command_id).is_some()
}

/// Dispatch one editorial visual command against mutable state.
pub fn dispatch(
    state: &mut EditorialVisualState,
    command_id: &str,
    params: &Value,
) -> Result<Value> {
    if lookup_spec(command_id).is_none() {
        return Err(DomainError::new(
            "UNKNOWN_COMMAND",
            format!("Editorial visual mandate does not handle {command_id}"),
        ));
    }
    apply_operation(state, command_id, params)
}

/// Load persisted editorial visual state from JSON, returning default state if absent.
pub fn load_state(path: &Path) -> Result<EditorialVisualState> {
    if !path.exists() {
        return Ok(EditorialVisualState::default());
    }
    let bytes = fs::read(path).map_err(|err| {
        DomainError::new(
            "STORAGE_READ_FAILED",
            format!("Failed reading editorial visual state: {err}"),
        )
    })?;
    serde_json::from_slice(&bytes).map_err(|err| {
        DomainError::new(
            "INVALID_RECORD",
            format!("Corrupt editorial visual state JSON: {err}"),
        )
    })
}

/// Persist editorial visual state atomically (write sibling temp file, fsync, rename).
pub fn save_state(path: &Path, state: &EditorialVisualState) -> Result<()> {
    if let Some(parent) = path.parent().filter(|p| !p.as_os_str().is_empty()) {
        fs::create_dir_all(parent).map_err(|err| {
            DomainError::new(
                "STORAGE_WRITE_FAILED",
                format!("Failed creating state directory: {err}"),
            )
        })?;
    }
    let encoded = serde_json::to_vec_pretty(state)
        .map_err(|err| DomainError::new("SERIALIZATION_FAILED", err.to_string()))?;
    let tmp_name = format!(
        ".{}.tmp-{}",
        path.file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("editorial_visual"),
        uuid::Uuid::new_v4()
    );
    let tmp_path = path.with_file_name(tmp_name);
    let mut file = File::create(&tmp_path).map_err(|err| {
        DomainError::new(
            "STORAGE_WRITE_FAILED",
            format!("Failed creating temporary state file: {err}"),
        )
    })?;
    file.write_all(&encoded)
        .and_then(|()| file.sync_all())
        .map_err(|err| {
            let _ = fs::remove_file(&tmp_path);
            DomainError::new(
                "STORAGE_WRITE_FAILED",
                format!("Failed flushing editorial visual state: {err}"),
            )
        })?;
    drop(file);
    fs::rename(&tmp_path, path).map_err(|err| {
        let _ = fs::remove_file(&tmp_path);
        DomainError::new(
            "STORAGE_WRITE_FAILED",
            format!("Failed renaming editorial visual state: {err}"),
        )
    })
}

/// Dispatch one command against a durable JSON state file when `command_id` is handled.
#[cfg(test)]
pub fn dispatch_persisted(path: &Path, command_id: &str, params: &Value) -> Result<Value> {
    let mut state = load_state(path)?;
    let before_rev = state.revision;
    let output = dispatch(&mut state, command_id, params)?;
    if state.revision != before_rev {
        save_state(path, &state)?;
    }
    Ok(output)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn persisted_dispatch_saves_mutations_and_rejects_unknown() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("editorial_visual.json");

        assert!(handles("color.spaces.list"));
        assert!(!handles("does.not.exist"));

        let err = dispatch_persisted(&path, "does.not.exist", &json!({})).unwrap_err();
        assert_eq!(err.code, "UNKNOWN_COMMAND");

        let spaces = dispatch_persisted(&path, "color.spaces.list", &json!({})).expect("spaces");
        assert!(spaces["spaces"].as_array().is_some_and(|a| !a.is_empty()));
        assert!(!path.exists(), "read-only query should not create file");

        let imported = dispatch_persisted(
            &path,
            "assets.luts.import",
            &json!({
                "project_id": "proj-1",
                "expected_revision": 0,
                "input_asset_id": "asset-lut-1",
                "name": "Warm Film",
                "format": "cube"
            }),
        )
        .expect("import lut");
        assert!(path.exists());
        let lut_id = imported["lut"]["id"].as_str().expect("lut id").to_owned();

        let reloaded = load_state(&path).expect("reload");
        assert!(reloaded.luts.contains_key(&lut_id));
        assert!(reloaded.revision > 0);
    }
}
