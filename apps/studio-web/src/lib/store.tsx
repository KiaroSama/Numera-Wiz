"use client";

import type React from "react";
import {
  createContext,
  useCallback,
  useContext,
  useEffect,
  useMemo,
  useRef,
  useState,
} from "react";
import { DEFAULT_GRADE } from "./demoCanvas";
import {
  getFfmpegStatus,
  getGpuStatus,
  setGpuBackend as ipcSetGpuBackend,
  savePreferences,
  syncColorGrade,
  windowAction,
} from "./ipc";
import {
  DEFAULT_TRANSCRIPT,
  EXPORT_PRESETS,
  INITIAL_CLIPS,
  INITIAL_MARKERS,
  INITIAL_TRACKS,
  formatTimecode,
} from "./presets";
import { CODE_TO_TOOL } from "./shortcuts";
import {
  INITIAL_FFMPEG_STATUS,
  INITIAL_GPU_STATUS,
  appendTracks,
  formatCaptionsOutput,
  formatMarkersCsv,
  loadInitialPrefs,
  parseSnapshotData,
  splitClipsAtFrame,
} from "./storeState";
import type { SnapshotData, StudioContextValue } from "./storeState";
import { applyTokensToDocument, resolveTokens } from "./themes";
import type { PaletteTokens } from "./themes";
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

export type { StudioContextValue } from "./storeState";

const StudioContext = createContext<StudioContextValue | null>(null);

export function StudioProvider({ children }: { children: React.ReactNode }) {
  const [projectTitle, setProjectTitle] = useState("Numera Wiz – Demo Project");
  const [dirty, setDirty] = useState(false);
  const [status, setStatus] = useState("Ready");
  const [mode, setMode] = useState<StudioMode>("edit");
  const [workspace, setWorkspaceRaw] = useState<WorkspacePreset>("editing");
  const [importTab, setImportTab] = useState<ImportToolTab>("cleanup");
  const [activeTool, setActiveTool] = useState<ToolId>("select");
  const [altHeld, setAltHeld] = useState(false);

  const [prefs, setPrefs] = useState<StudioPreferences>(() => loadInitialPrefs());
  const [tokens, setTokens] = useState<PaletteTokens>(() => resolveTokens(loadInitialPrefs()));
  const [tracks, setTracks] = useState<Array<TimelineTrack>>(INITIAL_TRACKS);
  const [clips, setClips] = useState<Array<TimelineClip>>(INITIAL_CLIPS);
  const [selectedClipId, setSelectedClipId] = useState<number | null>(null);
  const [playheadFrame, setPlayheadFrame] = useState(102);
  const [inFrame, setInFrame] = useState<number | null>(null);
  const [outFrame, setOutFrame] = useState<number | null>(null);
  const [playing, setPlaying] = useState(false);
  const [timelineZoom, setTimelineZoom] = useState(1);
  const [snapEnabled, setSnapEnabled] = useState(true);
  const [linkedSelection, setLinkedSelection] = useState(true);
  const [markers, setMarkers] = useState<Array<StudioMarker>>(INITIAL_MARKERS);
  const [layers, setLayers] = useState<Array<GraphicsLayer>>([]);
  const [selectedLayerId, setSelectedLayerId] = useState<number | null>(null);
  const [captions, setCaptions] = useState<Array<CaptionSegment>>([]);
  const [showCaptions, setShowCaptions] = useState(true);
  const [grade, setGrade] = useState<ColorGrade>(DEFAULT_GRADE);
  const [displayMode, setDisplayMode] = useState<DisplayMode>("composite");
  const [scopeMode, setScopeMode] = useState<ScopeMode>("rgb_parade");
  const [clampSignal, setClampSignal] = useState(true);
  const [guides, setGuides] = useState<Array<GuideLine>>([]);
  const [exportQueue, setExportQueue] = useState<Array<ExportQueueItem>>([]);
  const [dialog, setDialog] = useState<DialogKind>(null);
  const [quickExportOpen, setQuickExportOpen] = useState(false);

  const [leftTopTab, setLeftTopTab] = useState("source");
  const [midTopTab, setMidTopTab] = useState("program");
  const [rightTopTab, setRightTopTab] = useState("properties");
  const [leftBotTab, setLeftBotTab] = useState("project");

  const [gpuStatus, setGpuStatus] = useState<GpuSurfaceStatus>(INITIAL_GPU_STATUS);
  const [ffmpegStatus, setFfmpegStatus] = useState<FfmpegStatus>(INITIAL_FFMPEG_STATUS);

  const nextIdRef = useRef(1);
  const layerCountersRef = useRef<Record<string, number>>({
    text: 0,
    rectangle: 0,
    ellipse: 0,
    polygon: 0,
  });

  const initialSnap = useMemo(
    () =>
      JSON.stringify({
        clips: INITIAL_CLIPS,
        markers: INITIAL_MARKERS,
        layers: [],
        captions: [],
      } satisfies SnapshotData),
    [],
  );
  const [history, setHistory] = useState<Array<HistoryEntry>>([
    { label: "Open Demo Project", snapshot: initialSnap },
  ]);
  const [historyIndex, setHistoryIndex] = useState(0);

  const pushHistory = useCallback(
    (
      label: string,
      nextClips: Array<TimelineClip>,
      nextMarkers: Array<StudioMarker>,
      nextLayers: Array<GraphicsLayer>,
      nextCaptions: Array<CaptionSegment>,
    ) => {
      const snap = JSON.stringify({
        clips: nextClips,
        markers: nextMarkers,
        layers: nextLayers,
        captions: nextCaptions,
      } satisfies SnapshotData);
      setHistory((prev) => {
        const sliced = prev.slice(0, historyIndex + 1);
        const appended = [...sliced, { label, snapshot: snap }];
        return appended.length > 100 ? appended.slice(appended.length - 100) : appended;
      });
      setHistoryIndex((i) => Math.min(99, i + 1));
      setDirty(true);
    },
    [historyIndex],
  );

  const restoreSnapshot = useCallback((raw: string) => {
    const parsed = parseSnapshotData(raw);
    if (!parsed) {
      return;
    }
    setClips(parsed.clips);
    setMarkers(parsed.markers);
    setLayers(parsed.layers);
    setCaptions(parsed.captions);
  }, []);

  const undo = useCallback(() => {
    if (historyIndex <= 0) {
      return;
    }
    const target = historyIndex - 1;
    const entry = history[target];
    if (!entry) {
      return;
    }
    restoreSnapshot(entry.snapshot);
    setHistoryIndex(target);
    setStatus(`Undid: ${history[historyIndex]?.label ?? "action"}`);
  }, [history, historyIndex, restoreSnapshot]);

  const redo = useCallback(() => {
    if (historyIndex >= history.length - 1) {
      return;
    }
    const target = historyIndex + 1;
    const entry = history[target];
    if (!entry) {
      return;
    }
    restoreSnapshot(entry.snapshot);
    setHistoryIndex(target);
    setStatus(`Redid: ${entry.label}`);
  }, [history, historyIndex, restoreSnapshot]);

  const jumpHistory = useCallback(
    (idx: number) => {
      const entry = history[idx];
      if (!entry) {
        return;
      }
      restoreSnapshot(entry.snapshot);
      setHistoryIndex(idx);
      setStatus(`Jumped to: ${entry.label}`);
    },
    [history, restoreSnapshot],
  );

  // Zero startup right-to-left sweep: apply initial palette with transitions disabled.
  useEffect(() => {
    applyTokensToDocument(loadInitialPrefs(), false);
    void getGpuStatus().then(setGpuStatus);
    void getFfmpegStatus().then(setFfmpegStatus);
  }, []);

  const updatePrefs = useCallback((patch: Partial<StudioPreferences>, userThemeToggle = false) => {
    setPrefs((prev) => {
      const next = { ...prev, ...patch };
      setTokens(applyTokensToDocument(next, userThemeToggle));
      void savePreferences(next);
      return next;
    });
  }, []);

  const toggleTheme = useCallback(() => {
    const nextPalette = tokens.dark ? "daylight" : "graphite";
    updatePrefs({ palette: nextPalette }, true);
    setStatus(`Switched to ${nextPalette === "daylight" ? "Light" : "Dark"} theme`);
  }, [tokens.dark, updatePrefs]);

  const setWorkspace = useCallback((w: WorkspacePreset) => {
    setWorkspaceRaw(w);
    setMode("edit");
    if (w === "color") {
      setMidTopTab("scopes");
      setRightTopTab("color");
      setLeftTopTab("effect_controls");
    } else if (w === "audio") {
      setLeftTopTab("audio_mixer");
      setMidTopTab("program");
    } else if (w === "captions") {
      setRightTopTab("text");
      setMidTopTab("program");
    } else if (w === "effects") {
      setLeftBotTab("effects");
      setLeftTopTab("effect_controls");
    } else {
      setLeftTopTab("source");
      setMidTopTab("program");
      setRightTopTab("properties");
    }
    setStatus(`Workspace: ${w}`);
  }, []);

  const updateClip = useCallback(
    (id: number, patch: Partial<TimelineClip>, label = "Edit Clip") => {
      const next = clips.map((c) => (c.id === id ? { ...c, ...patch } : c));
      setClips(next);
      pushHistory(label, next, markers, layers, captions);
    },
    [clips, markers, layers, captions, pushHistory],
  );

  const splitAtPlayhead = useCallback(() => {
    const { next, splitCount } = splitClipsAtFrame(clips, playheadFrame, () => nextIdRef.current++);
    if (splitCount > 0) {
      setClips(next);
      pushHistory("Add Edit at Playhead", next, markers, layers, captions);
      setStatus(`Split ${splitCount} clip(s) at ${formatTimecode(playheadFrame)}`);
    }
  }, [clips, playheadFrame, markers, layers, captions, pushHistory]);

  const deleteSelectedClip = useCallback(() => {
    if (selectedClipId === null) {
      return;
    }
    const next = clips.filter((c) => c.id !== selectedClipId);
    setClips(next);
    setSelectedClipId(null);
    pushHistory("Delete Clip", next, markers, layers, captions);
  }, [selectedClipId, clips, markers, layers, captions, pushHistory]);

  const duplicateSelectedClip = useCallback(() => {
    const src = clips.find((c) => c.id === selectedClipId);
    if (!src) {
      return;
    }
    const copy: TimelineClip = {
      ...src,
      id: 2000 + nextIdRef.current++,
      startFrame: src.startFrame + src.durationFrames,
    };
    const next = [...clips, copy];
    setClips(next);
    setSelectedClipId(copy.id);
    pushHistory("Duplicate Clip", next, markers, layers, captions);
  }, [clips, selectedClipId, markers, layers, captions, pushHistory]);

  const setSelectedClipLabel = useCallback(
    (hex: string) => {
      if (selectedClipId === null) {
        return;
      }
      updateClip(selectedClipId, { labelHex: hex }, "Change Label Color");
    },
    [selectedClipId, updateClip],
  );

  const addTracks = useCallback((videoCount: number, audioCount: number) => {
    setTracks((prev) => appendTracks(prev, videoCount, audioCount));
    setDirty(true);
    setStatus(`Added ${videoCount} video and ${audioCount} audio track(s)`);
  }, []);

  const deleteEmptyTracks = useCallback(() => {
    const used = new Set(clips.map((c) => c.trackId));
    setTracks((prev) => prev.filter((t) => used.has(t.id)));
    setDirty(true);
    setStatus("Removed empty tracks");
  }, [clips]);

  const addMarker = useCallback(
    (kind: StudioMarker["kind"] = "Comment", name = "Marker", comment = "") => {
      const m: StudioMarker = {
        id: 3000 + nextIdRef.current++,
        frame: playheadFrame,
        name,
        comment,
        kind,
        color: kind === "Chapter" ? "#ef4444" : "#22c55e",
        durationFrames: 0,
      };
      const next = [...markers, m].sort((a, b) => a.frame - b.frame);
      setMarkers(next);
      pushHistory("Add Marker", clips, next, layers, captions);
    },
    [playheadFrame, markers, clips, layers, captions, pushHistory],
  );

  const removeMarker = useCallback(
    (id: number) => {
      const next = markers.filter((m) => m.id !== id);
      setMarkers(next);
      pushHistory("Delete Marker", clips, next, layers, captions);
    },
    [markers, clips, layers, captions, pushHistory],
  );

  const exportMarkersCsv = useCallback(() => formatMarkersCsv(markers), [markers]);

  const addLayer = useCallback(
    (kind: GraphicsLayer["kind"]) => {
      const count = (layerCountersRef.current[kind] ?? 0) + 1;
      layerCountersRef.current[kind] = count;
      const prefix = kind.charAt(0).toUpperCase() + kind.slice(1);
      const layer: GraphicsLayer = {
        id: 4000 + nextIdRef.current++,
        kind,
        name: `${prefix} ${count}`,
        text: kind === "text" ? "Sample Title" : "",
        x: 0.5,
        y: 0.5,
        size: kind === "text" ? 32 : 120,
        color: "#ffffff",
        visible: true,
      };
      const next = [...layers, layer];
      setLayers(next);
      setSelectedLayerId(layer.id);
      pushHistory(`New ${prefix} Layer`, clips, markers, next, captions);
    },
    [layers, clips, markers, captions, pushHistory],
  );

  const updateLayer = useCallback((id: number, patch: Partial<GraphicsLayer>) => {
    setLayers((prev) => prev.map((l) => (l.id === id ? { ...l, ...patch } : l)));
    setDirty(true);
  }, []);

  const removeLayer = useCallback(
    (id: number) => {
      const next = layers.filter((l) => l.id !== id);
      setLayers(next);
      if (selectedLayerId === id) {
        setSelectedLayerId(null);
      }
      pushHistory("Delete Layer", clips, markers, next, captions);
    },
    [layers, selectedLayerId, clips, markers, captions, pushHistory],
  );

  const addCaptionAtPlayhead = useCallback(() => {
    const cap: CaptionSegment = {
      id: 5000 + nextIdRef.current++,
      startFrame: playheadFrame,
      endFrame: playheadFrame + 72,
      text: "New caption line",
      speaker: "Speaker 1",
    };
    const next = [...captions, cap];
    setCaptions(next);
    pushHistory("Add Caption", clips, markers, layers, next);
  }, [playheadFrame, captions, clips, markers, layers, pushHistory]);

  const captionsFromTranscript = useCallback(() => {
    const created: Array<CaptionSegment> = DEFAULT_TRANSCRIPT.map((cue) => ({
      id: 5000 + nextIdRef.current++,
      ...cue,
    }));
    setCaptions(created);
    pushHistory("Captions from Transcript", clips, markers, layers, created);
  }, [clips, markers, layers, pushHistory]);

  const updateCaption = useCallback((id: number, text: string) => {
    setCaptions((prev) => prev.map((c) => (c.id === id ? { ...c, text } : c)));
    setDirty(true);
  }, []);

  const removeCaption = useCallback(
    (id: number) => {
      const next = captions.filter((c) => c.id !== id);
      setCaptions(next);
      pushHistory("Delete Caption", clips, markers, layers, next);
    },
    [captions, clips, markers, layers, pushHistory],
  );

  const exportCaptions = useCallback(
    (fmt: "srt" | "vtt") => formatCaptionsOutput(captions, fmt),
    [captions],
  );

  const updateGrade = useCallback(
    (patch: Partial<ColorGrade>) => {
      setGrade((prev) => {
        const next = { ...prev, ...patch };
        void syncColorGrade(next, displayMode);
        return next;
      });
      setDirty(true);
    },
    [displayMode],
  );

  const resetGrade = useCallback(() => {
    setGrade(DEFAULT_GRADE);
    void syncColorGrade(DEFAULT_GRADE, displayMode);
    setStatus("Color grade reset");
  }, [displayMode]);

  const addGuide = useCallback(
    (axis: "h" | "v") => {
      setGuides((prev) => [...prev, { id: 6000 + nextIdRef.current++, axis, pct: 50 }]);
      updatePrefs({ showGuides: true });
    },
    [updatePrefs],
  );

  const clearGuides = useCallback(() => setGuides([]), []);

  const enqueueExport = useCallback(
    (fileName: string, presetName: string, format: string, location: string) => {
      const preset = EXPORT_PRESETS.find((p) => p.name === presetName);
      setExportQueue((prev) => [
        ...prev,
        {
          id: 7000 + nextIdRef.current++,
          fileName,
          presetName,
          format: format || preset?.format || "MP4",
          location,
          status: "queued",
        },
      ]);
      setStatus(`Queued export: ${fileName}`);
    },
    [],
  );

  const clearExportQueue = useCallback(() => setExportQueue([]), []);

  const switchGpuBackend = useCallback(
    async (backend: SurfaceBackend) => {
      updatePrefs({ gpuBackend: backend });
      const st = await ipcSetGpuBackend(backend);
      setGpuStatus(st);
      setStatus(`GPU backend: ${st.active_backend} (${st.active_adapter})`);
    },
    [updatePrefs],
  );

  const refreshFfmpegStatus = useCallback(async () => {
    const st = await getFfmpegStatus();
    setFfmpegStatus(st);
    setStatus(st.available ? `FFmpeg ready: ${st.ffmpeg}` : "FFmpeg not found");
  }, []);

  const requestExit = useCallback(() => {
    if (dirty && prefs.confirmUnsavedExit) {
      setDialog("unsaved_exit");
      return;
    }
    void windowAction("close");
  }, [dirty, prefs.confirmUnsavedExit]);

  const markSaved = useCallback(() => {
    setDirty(false);
    setStatus("Project saved");
  }, []);

  useEffect(() => {
    if (!playing) {
      return;
    }
    const id = window.setInterval(() => {
      setPlayheadFrame((f) => (f >= 600 ? 0 : f + 1));
    }, 42);
    return () => window.clearInterval(id);
  }, [playing]);

  // EN + Persian physical-key (`event.code`) shortcuts
  useEffect(() => {
    const onKeyDown = (e: KeyboardEvent) => {
      if (e.key === "Alt") {
        setAltHeld(true);
      }
      const target = e.target;
      const tag =
        target !== null && "tagName" in target && typeof target.tagName === "string"
          ? target.tagName
          : undefined;
      if (tag === "INPUT" || tag === "TEXTAREA" || tag === "SELECT") {
        if (e.key === "Escape") {
          setDialog(null);
        }
        return;
      }
      if (e.ctrlKey && e.altKey && e.code === "KeyK") {
        e.preventDefault();
        setDialog("shortcuts");
        return;
      }
      if (e.ctrlKey && e.code === "KeyK") {
        e.preventDefault();
        setDialog((d) => (d === "command_palette" ? null : "command_palette"));
        return;
      }
      if (e.ctrlKey && e.code === "Comma") {
        e.preventDefault();
        setDialog((d) => (d === "preferences" ? null : "preferences"));
        return;
      }
      if (e.ctrlKey && e.code === "KeyZ") {
        e.preventDefault();
        if (e.shiftKey) {
          redo();
        } else {
          undo();
        }
        return;
      }
      if (e.ctrlKey && e.code === "KeyS") {
        e.preventDefault();
        markSaved();
        return;
      }
      if (e.ctrlKey && e.code === "KeyM") {
        e.preventDefault();
        setMode("export");
        return;
      }
      if (e.key === "Escape") {
        setDialog(null);
        setQuickExportOpen(false);
        return;
      }
      if (e.ctrlKey || e.metaKey) {
        return;
      }
      if (e.code === "Space") {
        e.preventDefault();
        setPlaying((p) => !p);
        return;
      }
      if (e.code === "KeyM") {
        addMarker();
        return;
      }
      if (e.code === "KeyI") {
        setInFrame(playheadFrame);
        return;
      }
      if (e.code === "KeyO") {
        setOutFrame(playheadFrame);
        return;
      }
      if (e.code === "KeyS") {
        setSnapEnabled((s) => !s);
        return;
      }
      const tool = CODE_TO_TOOL[e.code];
      if (tool) {
        setActiveTool(tool);
      }
    };
    const onKeyUp = (e: KeyboardEvent) => {
      if (e.key === "Alt") {
        setAltHeld(false);
      }
    };
    window.addEventListener("keydown", onKeyDown);
    window.addEventListener("keyup", onKeyUp);
    return () => {
      window.removeEventListener("keydown", onKeyDown);
      window.removeEventListener("keyup", onKeyUp);
    };
  }, [addMarker, markSaved, playheadFrame, redo, undo]);

  const value: StudioContextValue = {
    projectTitle,
    setProjectTitle,
    dirty,
    status,
    setStatus,
    mode,
    setMode,
    workspace,
    setWorkspace,
    importTab,
    setImportTab,
    activeTool,
    setActiveTool,
    altHeld,
    prefs,
    tokens,
    updatePrefs,
    toggleTheme,
    tracks,
    setTracks,
    clips,
    selectedClipId,
    setSelectedClipId,
    updateClip,
    splitAtPlayhead,
    deleteSelectedClip,
    duplicateSelectedClip,
    setSelectedClipLabel,
    addTracks,
    deleteEmptyTracks,
    playheadFrame,
    setPlayheadFrame,
    inFrame,
    outFrame,
    setInFrame,
    setOutFrame,
    playing,
    setPlaying,
    timelineZoom,
    setTimelineZoom,
    snapEnabled,
    setSnapEnabled,
    linkedSelection,
    setLinkedSelection,
    markers,
    addMarker,
    removeMarker,
    exportMarkersCsv,
    layers,
    selectedLayerId,
    setSelectedLayerId,
    addLayer,
    updateLayer,
    removeLayer,
    captions,
    showCaptions,
    setShowCaptions,
    addCaptionAtPlayhead,
    captionsFromTranscript,
    updateCaption,
    removeCaption,
    exportCaptions,
    grade,
    updateGrade,
    resetGrade,
    displayMode,
    setDisplayMode,
    scopeMode,
    setScopeMode,
    clampSignal,
    setClampSignal,
    guides,
    addGuide,
    clearGuides,
    history,
    historyIndex,
    canUndo: historyIndex > 0,
    canRedo: historyIndex < history.length - 1,
    undo,
    redo,
    jumpHistory,
    exportQueue,
    enqueueExport,
    clearExportQueue,
    dialog,
    setDialog,
    quickExportOpen,
    setQuickExportOpen,
    leftTopTab,
    setLeftTopTab,
    midTopTab,
    setMidTopTab,
    rightTopTab,
    setRightTopTab,
    leftBotTab,
    setLeftBotTab,
    gpuStatus,
    switchGpuBackend,
    ffmpegStatus,
    refreshFfmpegStatus,
    requestExit,
    markSaved,
  };

  return <StudioContext.Provider value={value}>{children}</StudioContext.Provider>;
}

export function useStudio(): StudioContextValue {
  const ctx = useContext(StudioContext);
  if (!ctx) {
    throw new Error("useStudio must be used inside StudioProvider");
  }
  return ctx;
}
