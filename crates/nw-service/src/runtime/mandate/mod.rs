//! Durable runtime owner for all Wave 2 mandate domain slices (`CD01`–`CD34`).
pub mod app_workspace;
pub mod audio_captions;
pub mod editorial_visual;
mod media_lowering;

use nw_domain::{
    DomainError, Result,
    mandate::{
        MandateSlice, app_workspace::AppWorkspaceState, audio_captions::AudioCaptionsState,
        editorial_visual::EditorialVisualState, parse_params_object, slice_for,
    },
};
use serde_json::Value;
use std::path::{Path, PathBuf};

/// Durable in-memory + atomic JSON-backed runtime state for mandate domains.
pub struct MandateRuntime {
    app_path: PathBuf,
    audio_path: PathBuf,
    visual_path: PathBuf,
    app: Box<AppWorkspaceState>,
    audio: Box<AudioCaptionsState>,
    visual: Box<EditorialVisualState>,
}

impl MandateRuntime {
    /// Open or initialize durable mandate state files under the owner data root.
    pub fn open(data_dir: &Path) -> Self {
        let app_path = app_workspace::state_path(data_dir);
        let audio_path = data_dir.join("mandate-audio-state.json");
        let visual_path = data_dir.join("mandate-visual-state.json");
        let app = Box::new(app_workspace::load_json(&app_path).unwrap_or_default());
        let audio = Box::new(audio_captions::load_state(&audio_path).unwrap_or_default());
        let visual = Box::new(editorial_visual::load_state(&visual_path).unwrap_or_default());
        Self {
            app_path,
            audio_path,
            visual_path,
            app,
            audio,
            visual,
        }
    }

    /// Dispatch a canonical mandate command and persist mutated state atomically.
    pub fn dispatch(&mut self, command_id: &str, params: Value, persist: bool) -> Result<Value> {
        let params = parse_params_object(params)?;
        let Some(slice) = slice_for(command_id) else {
            return Err(DomainError::new(
                "UNKNOWN_COMMAND",
                format!("Unregistered mandate command: {command_id}"),
            ));
        };
        match slice {
            MandateSlice::AppWorkspace => {
                let result = app_workspace::dispatch(&mut self.app, command_id, params)?;
                if persist {
                    let _ = app_workspace::save_json(&self.app_path, &self.app);
                }
                Ok(result)
            }
            MandateSlice::AudioCaptions => {
                let mut result = audio_captions::dispatch(&mut self.audio, command_id, &params)?;
                if let Value::Object(ref mut map) = result {
                    media_lowering::attach_ffmpeg_plan(command_id, &params, map);
                }
                if persist {
                    let _ = audio_captions::save_state_atomic(&self.audio_path, &self.audio);
                }
                Ok(result)
            }
            MandateSlice::EditorialVisual => {
                let mut result = editorial_visual::dispatch(&mut self.visual, command_id, &params)?;
                if let Value::Object(ref mut map) = result {
                    media_lowering::attach_ffmpeg_plan(command_id, &params, map);
                }
                if persist {
                    let _ = editorial_visual::save_state(&self.visual_path, &self.visual);
                }
                Ok(result)
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn mandate_runtime_dispatches_and_persists_all_three_slices() {
        let dir = tempfile::tempdir().expect("tempdir");
        let mut rt = MandateRuntime::open(dir.path());

        let about = rt.dispatch("app.about", Value::Null, false).expect("about");
        assert!(about.is_object());

        rt.dispatch(
            "settings.update",
            json!({"changes": {"timeline.snap": false}}),
            true,
        )
        .expect("settings update");
        rt.dispatch(
            "captions.add",
            json!({"track_id": "t1", "start_ms": 0, "end_ms": 1000, "text": "test"}),
            true,
        )
        .expect("captions add");
        rt.dispatch(
            "assets.luts.import",
            json!({"input_asset_id": "a1", "name": "Grade", "format": "cube"}),
            true,
        )
        .expect("lut import");

        let err = rt
            .dispatch("does.not.exist", json!({}), false)
            .expect_err("unknown command");
        assert_eq!(err.code, "UNKNOWN_COMMAND");

        let mut reloaded = MandateRuntime::open(dir.path());
        let snap = reloaded
            .dispatch("settings.get", json!({"keys": ["timeline.snap"]}), false)
            .expect("reloaded setting");
        assert_eq!(snap["values"]["timeline.snap"], json!(false));
        assert_eq!(reloaded.audio.captions.len(), 1);
        assert_eq!(reloaded.visual.luts.len(), 1);
    }
}
