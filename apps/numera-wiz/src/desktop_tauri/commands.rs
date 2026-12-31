//! Typed Tauri v2 IPC commands connecting `apps/studio-web` to the Rust core engine.

use std::path::Path;
use std::sync::Arc;

use nw_gpu::{ColorGrade, DisplayMode, GpuSurfaceStatus, SurfaceBackend, ViewportRect};
use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Manager, State};

use crate::client::NativeClient;
use crate::desktop_tauri::gpu_host::GpuHostState;

pub struct AppState {
    pub client: NativeClient,
    pub gpu: Arc<GpuHostState>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FfmpegStatusDto {
    pub available: bool,
    pub ffmpeg: Option<String>,
    pub ffprobe: Option<String>,
    pub source: String,
    pub version: Option<String>,
}

fn to_ffmpeg_dto(found: Option<nw_platform::ffmpeg_discovery::DiscoveredTools>) -> FfmpegStatusDto {
    match found {
        Some(tools) => FfmpegStatusDto {
            available: true,
            ffmpeg: Some(tools.ffmpeg.display().to_string()),
            ffprobe: Some(tools.ffprobe.display().to_string()),
            source: tools.source,
            version: tools.version_line,
        },
        None => FfmpegStatusDto {
            available: false,
            ffmpeg: None,
            ffprobe: None,
            source: "missing".into(),
            version: None,
        },
    }
}

#[tauri::command]
pub fn get_gpu_surface_status(state: State<'_, AppState>) -> GpuSurfaceStatus {
    state.gpu.snapshot_status()
}

#[tauri::command]
pub fn set_gpu_backend(state: State<'_, AppState>, backend: SurfaceBackend) -> GpuSurfaceStatus {
    state.gpu.switch_backend(backend)
}

#[tauri::command]
pub fn set_viewport_rect(state: State<'_, AppState>, x: f32, y: f32, width: f32, height: f32) {
    state.gpu.set_viewport(ViewportRect {
        x,
        y,
        width,
        height,
    });
}

#[tauri::command]
pub fn set_preview_frame(state: State<'_, AppState>, scene: nw_gpu::DemoScene, time_sec: f32) {
    state.gpu.set_preview_frame(scene, time_sec);
}

#[tauri::command]
pub fn update_color_grade(
    state: State<'_, AppState>,
    grade: ColorGrade,
    display_mode: DisplayMode,
) {
    state.gpu.update_grade(grade, display_mode);
}

#[tauri::command]
pub fn get_ffmpeg_status(state: State<'_, AppState>) -> FfmpegStatusDto {
    let found =
        nw_platform::ffmpeg_discovery::discover(None, None, None, Some(&state.client.root), true);
    to_ffmpeg_dto(found)
}

#[tauri::command]
pub fn validate_ffmpeg_path(ffmpeg_path: String, ffprobe_path: String) -> FfmpegStatusDto {
    let ff = (!ffmpeg_path.trim().is_empty()).then_some(ffmpeg_path.trim());
    let fp = (!ffprobe_path.trim().is_empty()).then_some(ffprobe_path.trim());
    let found = nw_platform::ffmpeg_discovery::discover(None, ff, fp, None, ff.is_none());
    if let Some(mut tools) = found {
        if Path::new(&tools.ffmpeg).is_file()
            && let Ok(out) = std::process::Command::new(&tools.ffmpeg)
                .arg("-version")
                .output()
            && out.status.success()
        {
            tools.version_line = String::from_utf8_lossy(&out.stdout)
                .lines()
                .next()
                .map(|s| s.to_string());
        }
        to_ffmpeg_dto(Some(tools))
    } else {
        to_ffmpeg_dto(None)
    }
}

#[tauri::command]
pub async fn studio_command(
    state: State<'_, AppState>,
    command_id: String,
    payload: serde_json::Value,
) -> Result<serde_json::Value, String> {
    let request = nw_domain::commands::Request::query(&command_id, payload);
    let response = state
        .client
        .request(&request)
        .await
        .map_err(|e| e.to_string())?;
    serde_json::to_value(response).map_err(|e| e.to_string())
}

#[tauri::command]
pub fn save_preferences(
    state: State<'_, AppState>,
    prefs: serde_json::Value,
) -> Result<(), String> {
    let target = state.client.root.join("preferences-v2.json");
    let data = serde_json::to_vec_pretty(&prefs).map_err(|e| e.to_string())?;
    std::fs::write(&target, data).map_err(|e| e.to_string())
}

#[tauri::command]
pub fn is_window_maximized(app: AppHandle) -> bool {
    app.get_webview_window("main")
        .and_then(|win| win.is_maximized().ok())
        .unwrap_or(false)
}

#[tauri::command]
pub fn window_action(app: AppHandle, action: String) -> Result<(), String> {
    let Some(win) = app.get_webview_window("main") else {
        return Err("main window missing".into());
    };
    match action.as_str() {
        "minimize" => win.minimize().map_err(|e| e.to_string()),
        "toggle_maximize" => {
            let max = win.is_maximized().unwrap_or(false);
            if max {
                win.unmaximize().map_err(|e| e.to_string())
            } else {
                win.maximize().map_err(|e| e.to_string())
            }
        }
        "close" => win.close().map_err(|e| e.to_string()),
        "drag" => win.start_dragging().map_err(|e| e.to_string()),
        _ => Err(format!("unknown window action: {action}")),
    }
}

#[tauri::command]
pub fn open_external_url(url: String) -> Result<(), String> {
    if url.chars().any(|c| c.is_control() || c.is_whitespace()) {
        return Err("URL must not contain whitespace or control characters".into());
    }
    let parsed = reqwest::Url::parse(&url).map_err(|e| format!("Invalid URL: {e}"))?;
    if !matches!(parsed.scheme(), "http" | "https") {
        return Err("Only http/https URLs are permitted".into());
    }
    let clean = parsed.to_string();
    #[cfg(windows)]
    {
        std::process::Command::new("rundll32")
            .args(["url.dll,FileProtocolHandler", &clean])
            .spawn()
            .map_err(|e| e.to_string())?;
        Ok(())
    }
    #[cfg(not(windows))]
    {
        std::process::Command::new("xdg-open")
            .arg(&clean)
            .spawn()
            .map_err(|e| e.to_string())?;
        Ok(())
    }
}

#[tauri::command]
pub fn list_registry_commands() -> Vec<String> {
    nw_domain::commands::registry()
        .into_iter()
        .map(|entry| entry.id.to_string())
        .collect()
}
