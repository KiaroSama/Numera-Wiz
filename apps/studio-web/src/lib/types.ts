export type StudioMode = "home" | "import" | "edit" | "export";

export type WorkspacePreset =
  | "editing"
  | "assembly"
  | "color"
  | "effects"
  | "audio"
  | "captions"
  | "learning"
  | "review"
  | "all_panels";

export type SurfaceBackend = "auto" | "dx12" | "vulkan" | "gl";

export type StudioPaletteId =
  | "graphite"
  | "obsidian"
  | "midnight"
  | "slate"
  | "carbon"
  | "mocha"
  | "nord"
  | "ocean"
  | "forest"
  | "daylight"
  | "paper"
  | "silver"
  | "sand"
  | "custom";

export type ToolId =
  | "select"
  | "track_select"
  | "ripple"
  | "rolling"
  | "rate_stretch"
  | "razor"
  | "slip"
  | "slide"
  | "pen"
  | "rectangle"
  | "ellipse"
  | "polygon"
  | "hand"
  | "zoom"
  | "type";

export type DisplayMode = "composite" | "red" | "green" | "blue" | "alpha";

export type ScopeMode = "rgb_parade" | "waveform" | "histogram" | "vectorscope";

export type ImportToolTab =
  | "cleanup"
  | "quick_tools"
  | "probe"
  | "cut_join"
  | "audio"
  | "encode"
  | "subtitles"
  | "engine";

export type DialogKind =
  | null
  | "preferences"
  | "shortcuts"
  | "sequence_settings"
  | "project_settings"
  | "project_manager"
  | "speed_duration"
  | "audio_gain"
  | "audio_channels"
  | "add_tracks"
  | "delete_tracks"
  | "edit_marker"
  | "paste_attributes"
  | "remove_attributes"
  | "find"
  | "export_frame"
  | "system_report"
  | "donate"
  | "about"
  | "command_palette"
  | "unsaved_exit"
  | "new_project"
  | "new_sequence";

export interface LabelColorDef {
  id: string;
  name: string;
  hex: string;
}

export interface TimelineClip {
  id: number;
  name: string;
  trackId: string;
  kind: "video" | "audio";
  startFrame: number;
  durationFrames: number;
  labelHex: string;
  scene: "ocean_sunset" | "aurora" | "city_night" | "desert_dunes" | "misty_forest" | "neon_loop";
  enabled: boolean;
  linkedClipId?: number;
  grouped: boolean;
  hasTransitionIn: boolean;
  hasEffects: boolean;
  scale: number;
  opacity: number;
  gainDb: number;
  speedPct: number;
  reverse: boolean;
}

export interface TimelineTrack {
  id: string;
  label: string;
  kind: "video" | "audio";
  targeted: boolean;
  mutedOrHidden: boolean;
  solo: boolean;
  locked: boolean;
  volumeDb: number;
  pan: number;
}

export interface StudioMarker {
  id: number;
  frame: number;
  name: string;
  comment: string;
  kind: "Comment" | "Chapter" | "Segmentation";
  color: string;
  durationFrames: number;
}

export interface GraphicsLayer {
  id: number;
  kind: "text" | "rectangle" | "ellipse" | "polygon";
  name: string;
  text: string;
  x: number;
  y: number;
  size: number;
  color: string;
  visible: boolean;
}

export interface CaptionSegment {
  id: number;
  startFrame: number;
  endFrame: number;
  text: string;
  speaker: string;
}

export interface ColorGrade {
  enabled: boolean;
  inputLut: string;
  temperature: number;
  tint: number;
  exposure: number;
  contrast: number;
  highlights: number;
  shadows: number;
  whites: number;
  blacks: number;
  saturation: number;
  fadedFilm: number;
  sharpen: number;
  vibrance: number;
  gamma: number;
  shadowsTint: [number, number, number];
  midtonesTint: [number, number, number];
  highlightsTint: [number, number, number];
  vignetteAmount: number;
  vignetteMidpoint: number;
}

export interface ExportQueueItem {
  id: number;
  fileName: string;
  presetName: string;
  format: string;
  location: string;
  status: "queued" | "running" | "done" | "error";
}

export interface StudioPreferences {
  palette: StudioPaletteId;
  accentHex: string;
  brightness: number;
  customBgHex: string;
  customPanelHex: string;
  customTextHex: string;
  customBorderHex: string;
  fontSize: number;
  reducedMotion: boolean;
  confirmUnsavedExit: boolean;
  showRulers: boolean;
  showGuides: boolean;
  lockGuides: boolean;
  snapToGuides: boolean;
  safeMargins: boolean;
  gpuBackend: SurfaceBackend;
  ffmpegPath: string;
  ffprobePath: string;
  cacheDir: string;
  tempDir: string;
}

export interface AdapterSummary {
  name: string;
  backend: string;
  device_type: string;
  driver: string;
  driver_info: string;
}

export interface GpuSurfaceStatus {
  active: boolean;
  active_backend: string;
  active_adapter: string;
  requested_backend: SurfaceBackend;
  available_adapters: Array<AdapterSummary>;
  present_count: number;
  fallback_reason: string | null;
}

export interface FfmpegStatus {
  available: boolean;
  ffmpeg: string | null;
  ffprobe: string | null;
  source: string;
  version: string | null;
}

export interface HistoryEntry {
  label: string;
  snapshot: string;
}

export interface GuideLine {
  id: number;
  axis: "h" | "v";
  pct: number;
}
