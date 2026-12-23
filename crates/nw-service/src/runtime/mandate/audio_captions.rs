//! Thin service dispatch and atomic JSON persistence for Wave 2B
//! audio, mixer, automation, keyframes, captions, transcripts, narration, and components.
use nw_domain::{
    DomainError, Result,
    mandate::audio_captions::{AudioCaptionsState, apply_operation},
};
use serde_json::Value;
use std::{
    fs::{self, File},
    io::Write,
    path::Path,
};

const MAX_STATE_BYTES: u64 = 32 * 1024 * 1024;

/// Return all 65 canonical Wave 2B command specifications.
#[cfg(test)]
pub fn specs() -> &'static [nw_domain::mandate::audio_captions::MandateCommandSpec] {
    nw_domain::mandate::audio_captions::SPECS
}

/// Dispatch one Wave 2B command against `state`.
pub fn dispatch(state: &mut AudioCaptionsState, command_id: &str, params: &Value) -> Result<Value> {
    apply_operation(state, command_id, params)
}

/// Load persisted `AudioCaptionsState` from UTF-8 JSON, returning default state if absent.
pub fn load_state(path: &Path) -> Result<AudioCaptionsState> {
    match fs::metadata(path) {
        Ok(meta) => {
            if meta.len() > MAX_STATE_BYTES {
                return Err(DomainError::new(
                    "RESOURCE_LIMIT",
                    "audio_captions state file exceeds 32 MiB limit",
                ));
            }
        }
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
            return Ok(AudioCaptionsState::new());
        }
        Err(err) => {
            return Err(DomainError::new(
                "IO_ERROR",
                format!("failed to stat audio_captions state: {err}"),
            ));
        }
    }
    let bytes = fs::read(path).map_err(|err| {
        DomainError::new(
            "IO_ERROR",
            format!("failed to read audio_captions state: {err}"),
        )
    })?;
    serde_json::from_slice(&bytes).map_err(|err| {
        DomainError::new(
            "INVALID_STATE",
            format!("failed to parse audio_captions state JSON: {err}"),
        )
    })
}

/// Persist `AudioCaptionsState` atomically via temp file + sync + rename in the same directory.
pub fn save_state_atomic(path: &Path, state: &AudioCaptionsState) -> Result<()> {
    let parent = path.parent().ok_or_else(|| {
        DomainError::new(
            "VALIDATION_ERROR",
            "state path must have a parent directory",
        )
    })?;
    fs::create_dir_all(parent).map_err(|err| {
        DomainError::new(
            "IO_ERROR",
            format!("failed to create state directory: {err}"),
        )
    })?;
    let payload = serde_json::to_vec_pretty(state).map_err(|err| {
        DomainError::new(
            "INTERNAL_ERROR",
            format!("failed to serialize audio_captions state: {err}"),
        )
    })?;
    let tmp_name = format!(
        ".{}.tmp",
        path.file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("audio_captions")
    );
    let tmp_path = parent.join(tmp_name);
    let mut file = File::create(&tmp_path).map_err(|err| {
        DomainError::new(
            "IO_ERROR",
            format!("failed to create temp state file: {err}"),
        )
    })?;
    file.write_all(&payload).map_err(|err| {
        DomainError::new(
            "IO_ERROR",
            format!("failed to write temp state file: {err}"),
        )
    })?;
    file.sync_all().map_err(|err| {
        DomainError::new("IO_ERROR", format!("failed to sync temp state file: {err}"))
    })?;
    drop(file);
    fs::rename(&tmp_path, path).map_err(|err| {
        let _ = fs::remove_file(&tmp_path);
        DomainError::new("IO_ERROR", format!("failed to replace state file: {err}"))
    })?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn dispatch_and_atomic_persistence_round_trip() {
        let dir = tempfile::tempdir().unwrap();
        let state_path = dir.path().join("audio_captions.json");
        let mut state = load_state(&state_path).unwrap();
        assert_eq!(specs().len(), 65);
        dispatch(
            &mut state,
            "captions.add",
            &json!({"track_id": "t1", "start_ms": 0, "end_ms": 2000, "text": "سلام"}),
        )
        .unwrap();
        save_state_atomic(&state_path, &state).unwrap();
        let reloaded = load_state(&state_path).unwrap();
        assert_eq!(reloaded.captions.len(), 1);
        assert_eq!(reloaded.captions.values().next().unwrap().text, "سلام");
    }
}
