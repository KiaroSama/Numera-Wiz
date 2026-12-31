import { DEFAULT_PREFS } from "./themes";
import type {
  CaptionSegment,
  ColorGrade,
  DialogKind,
  DisplayMode,
  ExportQueueItem,
  FfmpegStatus,
  GpuSurfaceStatus,
  GraphicsLayer,
  GuideLine,
  HistoryEntry,
  ImportToolTab,
  ScopeMode,
  StudioMarker,
  StudioMode,
  StudioPreferences,
  SurfaceBackend,
  TimelineClip,
  TimelineTrack,
  ToolId,
  WorkspacePreset,
} from "./types";
import type { PaletteTokens } from "./themes";

export interface SnapshotData {
  clips: Array<TimelineClip>;
  markers: Array<StudioMarker>;
  layers: Array<GraphicsLayer>;
  captions: Array<CaptionSegment>;
}

export interface StudioContextValue {
  projectTitle: string;
  setProjectTitle: (title: string) => void;
  dirty: boolean;
  status: string;
  setStatus: (msg: string) => void;
  mode: StudioMode;
  setMode: (m: StudioMode) => void;
  workspace: WorkspacePreset;
  setWorkspace: (w: WorkspacePreset) => void;
  importTab: ImportToolTab;
  setImportTab: (t: ImportToolTab) => void;
  activeTool: ToolId;
  setActiveTool: (t: ToolId) => void;
  altHeld: boolean;
  prefs: StudioPreferences;
  tokens: PaletteTokens;
  updatePrefs: (patch: Partial<StudioPreferences>, userThemeToggle?: boolean) => void;
  toggleTheme: () => void;
  tracks: Array<TimelineTrack>;
  setTracks: React.Dispatch<React.SetStateAction<Array<TimelineTrack>>>;
  clips: Array<TimelineClip>;
  selectedClipId: number | null;
  setSelectedClipId: (id: number | null) => void;
  updateClip: (id: number, patch: Partial<TimelineClip>, label?: string) => void;
  splitAtPlayhead: () => void;
  deleteSelectedClip: () => void;
  duplicateSelectedClip: () => void;
  setSelectedClipLabel: (hex: string) => void;
  addTracks: (videoCount: number, audioCount: number) => void;
  deleteEmptyTracks: () => void;
  playheadFrame: number;
  setPlayheadFrame: (f: number) => void;
  inFrame: number | null;
  outFrame: number | null;
  setInFrame: (f: number | null) => void;
  setOutFrame: (f: number | null) => void;
  playing: boolean;
  setPlaying: React.Dispatch<React.SetStateAction<boolean>>;
  timelineZoom: number;
  setTimelineZoom: React.Dispatch<React.SetStateAction<number>>;
  snapEnabled: boolean;
  setSnapEnabled: React.Dispatch<React.SetStateAction<boolean>>;
  linkedSelection: boolean;
  setLinkedSelection: React.Dispatch<React.SetStateAction<boolean>>;
  markers: Array<StudioMarker>;
  addMarker: (kind?: StudioMarker["kind"], name?: string, comment?: string) => void;
  removeMarker: (id: number) => void;
  exportMarkersCsv: () => string;
  layers: Array<GraphicsLayer>;
  selectedLayerId: number | null;
  setSelectedLayerId: (id: number | null) => void;
  addLayer: (kind: GraphicsLayer["kind"]) => void;
  updateLayer: (id: number, patch: Partial<GraphicsLayer>) => void;
  removeLayer: (id: number) => void;
  captions: Array<CaptionSegment>;
  showCaptions: boolean;
  setShowCaptions: React.Dispatch<React.SetStateAction<boolean>>;
  addCaptionAtPlayhead: () => void;
  captionsFromTranscript: () => void;
  updateCaption: (id: number, text: string) => void;
  removeCaption: (id: number) => void;
  exportCaptions: (fmt: "srt" | "vtt") => string;
  grade: ColorGrade;
  updateGrade: (patch: Partial<ColorGrade>) => void;
  resetGrade: () => void;
  displayMode: DisplayMode;
  setDisplayMode: (m: DisplayMode) => void;
  scopeMode: ScopeMode;
  setScopeMode: (m: ScopeMode) => void;
  clampSignal: boolean;
  setClampSignal: React.Dispatch<React.SetStateAction<boolean>>;
  guides: Array<GuideLine>;
  addGuide: (axis: "h" | "v") => void;
  clearGuides: () => void;
  history: Array<HistoryEntry>;
  historyIndex: number;
  canUndo: boolean;
  canRedo: boolean;
  undo: () => void;
  redo: () => void;
  jumpHistory: (idx: number) => void;
  exportQueue: Array<ExportQueueItem>;
  enqueueExport: (fileName: string, presetName: string, format: string, location: string) => void;
  clearExportQueue: () => void;
  dialog: DialogKind;
  setDialog: (d: DialogKind) => void;
  quickExportOpen: boolean;
  setQuickExportOpen: React.Dispatch<React.SetStateAction<boolean>>;
  leftTopTab: string;
  setLeftTopTab: (t: string) => void;
  midTopTab: string;
  setMidTopTab: (t: string) => void;
  rightTopTab: string;
  setRightTopTab: (t: string) => void;
  leftBotTab: string;
  setLeftBotTab: (t: string) => void;
  gpuStatus: GpuSurfaceStatus;
  switchGpuBackend: (backend: SurfaceBackend) => Promise<void>;
  ffmpegStatus: FfmpegStatus;
  refreshFfmpegStatus: () => Promise<void>;
  requestExit: () => void;
  markSaved: () => void;
}

export const INITIAL_GPU_STATUS: GpuSurfaceStatus = {
  active: false,
  active_backend: "DX12",
  active_adapter: "Initializing…",
  requested_backend: "dx12",
  available_adapters: [],
  present_count: 0,
  fallback_reason: null,
};

export const INITIAL_FFMPEG_STATUS: FfmpegStatus = {
  available: false,
  ffmpeg: null,
  ffprobe: null,
  source: "pending",
  version: null,
};

export function parseSnapshotData(raw: string): SnapshotData | null {
  try {
    const parsed: unknown = JSON.parse(raw);
    if (typeof parsed !== "object" || parsed === null) {
      return null;
    }
    const obj = parsed as {
      clips?: Array<TimelineClip>;
      markers?: Array<StudioMarker>;
      layers?: Array<GraphicsLayer>;
      captions?: Array<CaptionSegment>;
    };
    if (
      !Array.isArray(obj.clips) ||
      !Array.isArray(obj.markers) ||
      !Array.isArray(obj.layers) ||
      !Array.isArray(obj.captions)
    ) {
      return null;
    }
    return {
      clips: obj.clips,
      markers: obj.markers,
      layers: obj.layers,
      captions: obj.captions,
    };
  } catch {
    return null;
  }
}

export function loadInitialPrefs(): StudioPreferences {
  if (typeof window === "undefined") {
    return DEFAULT_PREFS;
  }
  try {
    const raw = localStorage.getItem("numera-wiz-prefs-v2");
    if (!raw) {
      return DEFAULT_PREFS;
    }
    const parsed: unknown = JSON.parse(raw);
    if (typeof parsed !== "object" || parsed === null) {
      return DEFAULT_PREFS;
    }
    return { ...DEFAULT_PREFS, ...(parsed as Partial<StudioPreferences>) };
  } catch {
    return DEFAULT_PREFS;
  }
}

export function splitClipsAtFrame(
  clips: Array<TimelineClip>,
  playheadFrame: number,
  allocId: () => number,
): { next: Array<TimelineClip>; splitCount: number } {
  let splitCount = 0;
  const next: Array<TimelineClip> = [];
  for (const clip of clips) {
    if (
      playheadFrame > clip.startFrame + 2 &&
      playheadFrame < clip.startFrame + clip.durationFrames - 2
    ) {
      const leftDur = playheadFrame - clip.startFrame;
      const rightDur = clip.durationFrames - leftDur;
      next.push(
        { ...clip, durationFrames: leftDur },
        {
          ...clip,
          id: 1000 + allocId(),
          startFrame: playheadFrame,
          durationFrames: rightDur,
          hasTransitionIn: false,
        },
      );
      splitCount += 1;
    } else {
      next.push(clip);
    }
  }
  return { next, splitCount };
}

export function appendTracks(
  prev: Array<TimelineTrack>,
  videoCount: number,
  audioCount: number,
): Array<TimelineTrack> {
  const vExisting = prev.filter((t) => t.kind === "video").length;
  const aExisting = prev.filter((t) => t.kind === "audio").length;
  const newV: Array<TimelineTrack> = Array.from({ length: videoCount }, (_, i) => ({
    id: `V${vExisting + i + 1}`,
    label: `Video ${vExisting + i + 1}`,
    kind: "video" as const,
    targeted: false,
    mutedOrHidden: false,
    solo: false,
    locked: false,
    volumeDb: 0,
    pan: 0,
  })).reverse();
  const newA: Array<TimelineTrack> = Array.from({ length: audioCount }, (_, i) => ({
    id: `A${aExisting + i + 1}`,
    label: `Audio ${aExisting + i + 1}`,
    kind: "audio" as const,
    targeted: false,
    mutedOrHidden: false,
    solo: false,
    locked: false,
    volumeDb: 0,
    pan: 0,
  }));
  return [...newV, ...prev, ...newA];
}

function csvEsc(s: string): string {
  return `"${s.replaceAll('"', '""')}"`;
}

export function formatMarkersCsv(markers: Array<StudioMarker>): string {
  const rows = ["Name,Time,Duration,Type,Comment"];
  for (const m of markers) {
    rows.push(
      `${csvEsc(m.name)},${(m.frame / 24).toFixed(3)},${(m.durationFrames / 24).toFixed(3)},${m.kind},${csvEsc(m.comment)}`,
    );
  }
  return rows.join("\n");
}

export function formatCaptionsOutput(captions: Array<CaptionSegment>, fmt: "srt" | "vtt"): string {
  const sep = fmt === "srt" ? "," : ".";
  const ts = (f: number) => {
    const msTotal = Math.round((f / 24) * 1000);
    const ms = msTotal % 1000;
    const s = Math.floor(msTotal / 1000) % 60;
    const m = Math.floor(msTotal / 60_000) % 60;
    const h = Math.floor(msTotal / 3_600_000);
    return `${String(h).padStart(2, "0")}:${String(m).padStart(2, "0")}:${String(s).padStart(2, "0")}${sep}${String(ms).padStart(3, "0")}`;
  };
  const body = captions
    .map((c, i) => `${i + 1}\n${ts(c.startFrame)} --> ${ts(c.endFrame)}\n${c.text}`)
    .join("\n\n");
  return fmt === "vtt" ? `WEBVTT\n\n${body}\n` : `${body}\n`;
}
