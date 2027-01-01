import type {
  ColorGrade,
  DisplayMode,
  FfmpegStatus,
  GpuSurfaceStatus,
  StudioPreferences,
  SurfaceBackend,
} from "./types";

declare global {
  interface Window {
    __TAURI_INTERNALS__?: unknown;
  }
}

export function isTauriRuntime(): boolean {
  return typeof window !== "undefined" && Boolean(window.__TAURI_INTERNALS__);
}

async function tauriInvoke<T>(
  cmd: string,
  args?: {
    backend?: SurfaceBackend;
    x?: number;
    y?: number;
    width?: number;
    height?: number;
    scene?: string;
    timeSec?: number;
    grade?: ColorGrade;
    displayMode?: DisplayMode;
    prefs?: StudioPreferences;
    action?: "minimize" | "toggle_maximize" | "close" | "drag";
    url?: string;
    ffmpegPath?: string;
    ffprobePath?: string;
    commandId?: string;
    payload?: {
      fileName?: string;
      presetName?: string;
      format?: string;
      location?: string;
    };
  },
): Promise<T | null> {
  if (!isTauriRuntime()) {
    return null;
  }
  try {
    const { invoke } = await import("@tauri-apps/api/core");
    return await invoke<T>(cmd, args);
  } catch {
    return null;
  }
}

export async function getGpuStatus(): Promise<GpuSurfaceStatus> {
  const res = await tauriInvoke<GpuSurfaceStatus>("get_gpu_surface_status");
  if (res) {
    return res;
  }
  return {
    active: false,
    active_backend: "WebCanvas",
    active_adapter: "Browser Renderer",
    requested_backend: "auto",
    available_adapters: [],
    present_count: 0,
    fallback_reason: isTauriRuntime() ? "GPU surface unavailable" : "Running in browser mode",
  };
}

export async function setGpuBackend(backend: SurfaceBackend): Promise<GpuSurfaceStatus> {
  const res = await tauriInvoke<GpuSurfaceStatus>("set_gpu_backend", { backend });
  return res ?? (await getGpuStatus());
}

export async function setViewportRect(
  x: number,
  y: number,
  width: number,
  height: number,
): Promise<void> {
  await tauriInvoke("set_viewport_rect", { x, y, width, height });
}

export async function setPreviewFrame(scene: string, timeSec: number): Promise<void> {
  await tauriInvoke("set_preview_frame", { scene, timeSec });
}

export async function syncColorGrade(grade: ColorGrade, mode: DisplayMode): Promise<void> {
  await tauriInvoke("update_color_grade", { grade, displayMode: mode });
}

export async function getFfmpegStatus(): Promise<FfmpegStatus> {
  const res = await tauriInvoke<FfmpegStatus>("get_ffmpeg_status");
  if (res) {
    return res;
  }
  return {
    available: false,
    ffmpeg: null,
    ffprobe: null,
    source: "browser",
    version: null,
  };
}

export async function validateFfmpegPath(
  ffmpegPath: string,
  ffprobePath = "",
): Promise<FfmpegStatus> {
  const res = await tauriInvoke<FfmpegStatus>("validate_ffmpeg_path", {
    ffmpegPath,
    ffprobePath,
  });
  return (
    res ?? {
      available: false,
      ffmpeg: null,
      ffprobe: null,
      source: "browser",
      version: null,
    }
  );
}

export async function studioCommand(
  commandId: string,
  payload: {
    fileName?: string;
    presetName?: string;
    format?: string;
    location?: string;
  } = {},
): Promise<boolean> {
  const res = await tauriInvoke<{ ok: boolean }>("studio_command", { commandId, payload });
  return res?.ok === true;
}

export async function savePreferences(prefs: StudioPreferences): Promise<void> {
  try {
    localStorage.setItem("numera-wiz-prefs-v2", JSON.stringify(prefs));
  } catch {
    // Ignore storage quota errors in restricted webviews.
  }
  await tauriInvoke("save_preferences", { prefs });
}

export async function windowAction(
  action: "minimize" | "toggle_maximize" | "close" | "drag",
): Promise<void> {
  await tauriInvoke("window_action", { action });
}

export async function isWindowMaximized(): Promise<boolean | null> {
  return await tauriInvoke<boolean>("is_window_maximized");
}

export async function openExternalUrl(url: string): Promise<void> {
  const handled = await tauriInvoke<boolean>("open_external_url", { url });
  if (handled === null) {
    window.open(url, "_blank", "noopener,noreferrer");
  }
}

export async function listRegistryCommands(): Promise<Array<string>> {
  const res = await tauriInvoke<Array<string>>("list_registry_commands");
  if (res && res.length > 0) {
    return res;
  }
  return [
    "file.new_project",
    "file.save",
    "file.export_studio",
    "edit.undo",
    "edit.redo",
    "edit.preferences",
    "edit.shortcuts",
    "edit.command_palette",
    "clip.speed_duration",
    "clip.audio_gain",
    "sequence.add_edit",
    "sequence.settings",
    "markers.add",
    "markers.export_csv",
    "graphics.new_text",
    "graphics.captions_from_transcript",
    "view.toggle_theme",
    "view.toggle_rulers",
    "view.toggle_guides",
    "window.workspace.editing",
    "window.workspace.color",
    "window.workspace.audio",
    "window.workspace.effects",
    "gpu.probe",
    "help.donate",
    "help.about",
  ];
}
