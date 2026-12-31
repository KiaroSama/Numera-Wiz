"use client";

import React, { Suspense, lazy, useEffect, useMemo, useRef, useState } from "react";
import {
  Camera,
  ChevronLeft,
  ChevronRight,
  Flag,
  Layers,
  Menu,
  Pause,
  Play,
  Plus,
  SkipBack,
  SkipForward,
  Upload,
  Wrench,
} from "lucide-react";
import { drawDemoScene } from "@/lib/demoCanvas";
import { setPreviewFrame, setViewportRect } from "@/lib/ipc";
import { formatTimecode } from "@/lib/presets";
import { useStudio } from "@/lib/store";
import { tryRenderWebglFrame } from "@/lib/webglProgram";

const VideoScopesView = lazy(() =>
  import("./ColorScopesPanels").then((m) => ({ default: m.VideoScopesView })),
);

const TOTAL_FRAMES = 642; // 00:00:26:18

export function ProgramMonitor() {
  const s = useStudio();
  const [zoom, setZoom] = useState("Fit");
  const [res, setRes] = useState("1/2");
  const viewportRef = useRef<HTMLDivElement | null>(null);
  const canvasRef = useRef<HTMLCanvasElement | null>(null);

  const activeClip = useMemo(() => {
    const videoClips = s.clips.filter((c) => c.kind === "video" && c.enabled);
    const matching = videoClips.filter(
      (c) => s.playheadFrame >= c.startFrame && s.playheadFrame < c.startFrame + c.durationFrames,
    );
    return matching.at(-1) ?? videoClips[0] ?? null;
  }, [s.clips, s.playheadFrame]);

  const activeScene = activeClip?.scene ?? "ocean_sunset";
  const activeCaption = useMemo(
    () =>
      s.showCaptions
        ? (s.captions.find(
            (c) => s.playheadFrame >= c.startFrame && s.playheadFrame <= c.endFrame,
          ) ?? null)
        : null,
    [s.captions, s.playheadFrame, s.showCaptions],
  );

  useEffect(() => {
    const canvas = canvasRef.current;
    if (!canvas) {
      return;
    }
    const scale = res === "Full" ? 960 : res === "1/2" ? 640 : 320;
    const h = Math.round((scale * 9) / 16);
    if (canvas.width !== scale || canvas.height !== h) {
      canvas.width = scale;
      canvas.height = h;
    }
    const raf = window.requestAnimationFrame(() => {
      const rendered = tryRenderWebglFrame(
        canvas,
        activeScene,
        s.playheadFrame / 24,
        s.grade,
        s.displayMode,
      );
      if (rendered) {
        return;
      }
      const fallbackW = res === "Full" ? 480 : res === "1/2" ? 320 : 200;
      const fallbackH = Math.round((fallbackW * 9) / 16);
      if (canvas.width !== fallbackW || canvas.height !== fallbackH) {
        canvas.width = fallbackW;
        canvas.height = fallbackH;
      }
      const ctx = canvas.getContext("2d");
      if (!ctx) {
        return;
      }
      drawDemoScene(
        ctx,
        canvas.width,
        canvas.height,
        activeScene,
        s.playheadFrame / 24,
        s.grade,
        s.displayMode,
      );
    });
    return () => window.cancelAnimationFrame(raf);
  }, [activeScene, res, s.displayMode, s.grade, s.midTopTab, s.playheadFrame]);

  // Sync native DX12/Vulkan child HWND geometry; hide cleanly when occluded by overlays or dialogs.
  const hasVisibleLayer = s.layers.some((l) => l.visible);
  useEffect(() => {
    const el = viewportRef.current;
    if (!el || !s.gpuStatus.active) {
      return;
    }
    const send = () => {
      const covered =
        s.midTopTab !== "program" ||
        s.mode !== "edit" ||
        s.dialog !== null ||
        s.quickExportOpen ||
        s.prefs.showRulers ||
        s.prefs.safeMargins ||
        s.prefs.showGuides ||
        hasVisibleLayer ||
        activeCaption !== null;
      if (covered) {
        void setViewportRect(0, 0, 0, 0);
        return;
      }
      const r = el.getBoundingClientRect();
      const dpr = window.devicePixelRatio || 1;
      void setViewportRect(
        Math.round(r.left * dpr),
        Math.round(r.top * dpr),
        Math.round(r.width * dpr),
        Math.round(r.height * dpr),
      );
    };
    send();
    const ro = new ResizeObserver(send);
    ro.observe(el);
    window.addEventListener("resize", send);
    return () => {
      ro.disconnect();
      window.removeEventListener("resize", send);
      void setViewportRect(0, 0, 0, 0);
    };
  }, [
    activeCaption,
    hasVisibleLayer,
    s.dialog,
    s.gpuStatus.active,
    s.midTopTab,
    s.mode,
    s.prefs.safeMargins,
    s.prefs.showGuides,
    s.prefs.showRulers,
    s.quickExportOpen,
  ]);

  useEffect(() => {
    if (
      !s.gpuStatus.active ||
      s.midTopTab !== "program" ||
      s.dialog !== null ||
      s.quickExportOpen
    ) {
      return;
    }
    const raf = window.requestAnimationFrame(() => {
      void setPreviewFrame(activeScene, s.playheadFrame / 24);
    });
    return () => window.cancelAnimationFrame(raf);
  }, [activeScene, s.dialog, s.gpuStatus.active, s.midTopTab, s.playheadFrame, s.quickExportOpen]);

  const progressPct = Math.min(100, Math.max(0, (s.playheadFrame / TOTAL_FRAMES) * 100));

  return (
    <section
      aria-label="Program monitor"
      className="flex min-h-0 min-w-0 flex-1 flex-col border"
      style={{
        backgroundColor: "var(--nw-surface-1)",
        borderColor: "var(--nw-border)",
      }}
    >
      <div
        className="flex h-[28px] shrink-0 items-center justify-between border-b px-1.5"
        style={{ borderColor: "var(--nw-border)" }}
      >
        <div role="tablist" aria-label="Monitor tabs" className="flex items-center gap-0.5">
          <Menu
            className="mr-1 h-3.5 w-3.5 shrink-0"
            style={{ color: "var(--nw-muted)" }}
            aria-hidden="true"
          />
          {[
            { id: "program", label: "Program" },
            { id: "scopes", label: "Video Scopes" },
            { id: "color_ref", label: "Color Grading" },
            { id: "reference", label: "Reference" },
          ].map((t) => {
            const active = s.midTopTab === t.id;
            return (
              <button
                key={t.id}
                type="button"
                role="tab"
                aria-selected={active}
                onClick={() => s.setMidTopTab(t.id)}
                className="cursor-pointer rounded-t px-2.5 py-1 text-[12px] font-medium transition-colors hover:bg-[var(--nw-hover)]"
                style={{
                  color: active ? "var(--nw-text)" : "var(--nw-muted)",
                  borderBottom: active ? "2px solid var(--nw-accent)" : "2px solid transparent",
                }}
              >
                {t.label}
              </button>
            );
          })}
        </div>

        <select
          aria-label="Display mode"
          value={s.displayMode}
          onChange={(e) => {
            const val = e.target.value;
            if (
              val === "composite" ||
              val === "red" ||
              val === "green" ||
              val === "blue" ||
              val === "alpha"
            ) {
              s.setDisplayMode(val);
            }
          }}
          className="h-5 cursor-pointer rounded border px-1.5 text-[11px] outline-none"
          style={{
            backgroundColor: "var(--nw-surface-2)",
            borderColor: "var(--nw-border)",
            color: "var(--nw-text)",
          }}
        >
          <option value="composite">Composite</option>
          <option value="red">Red channel</option>
          <option value="green">Green channel</option>
          <option value="blue">Blue channel</option>
          <option value="alpha">Alpha</option>
        </select>
      </div>

      {s.midTopTab === "scopes" ? (
        <Suspense fallback={null}>
          <VideoScopesView scene={activeScene} />
        </Suspense>
      ) : (
        <div
          className="relative flex min-h-0 flex-1 flex-col items-center justify-center overflow-hidden p-2"
          style={{ backgroundColor: "var(--nw-canvas)" }}
        >
          <div
            ref={viewportRef}
            className="relative aspect-video max-h-full w-full max-w-[1040px] overflow-hidden"
            style={{ backgroundColor: "#0a0a0c" }}
          >
            <canvas
              id="canvas"
              ref={canvasRef}
              width={640}
              height={360}
              aria-label="Program video frame"
              className="block h-full w-full object-contain"
              style={{ opacity: 1 }}
            />

            {s.prefs.showRulers ? (
              <>
                <div
                  aria-hidden="true"
                  className="pointer-events-none absolute inset-x-0 top-0 h-3 border-b bg-black/50 text-[8px]"
                  style={{ borderColor: "var(--nw-border)", color: "var(--nw-muted)" }}
                />
                <div
                  aria-hidden="true"
                  className="pointer-events-none absolute inset-y-0 left-0 w-3 border-r bg-black/50"
                  style={{ borderColor: "var(--nw-border)" }}
                />
              </>
            ) : null}

            {s.prefs.safeMargins ? (
              <div
                aria-hidden="true"
                className="pointer-events-none absolute inset-[10%] border border-dashed border-white/35"
              >
                <div className="h-full w-full border border-dashed border-white/20" />
              </div>
            ) : null}

            {s.prefs.showGuides
              ? s.guides.map((g) => (
                  <div
                    key={g.id}
                    aria-hidden="true"
                    className="pointer-events-none absolute bg-cyan-400/75"
                    style={
                      g.axis === "h"
                        ? { left: 0, right: 0, top: `${g.pct}%`, height: "1px" }
                        : { top: 0, bottom: 0, left: `${g.pct}%`, width: "1px" }
                    }
                  />
                ))
              : null}

            {s.layers
              .filter((l) => l.visible)
              .map((layer) => (
                <div
                  key={layer.id}
                  onClick={() => s.setSelectedLayerId(layer.id)}
                  className="pointer-events-auto absolute -translate-x-1/2 -translate-y-1/2 cursor-pointer select-none"
                  style={{ left: `${layer.x * 100}%`, top: `${layer.y * 100}%` }}
                >
                  {layer.kind === "text" ? (
                    <span
                      className="font-semibold drop-shadow-[0_2px_6px_rgba(0,0,0,0.85)]"
                      style={{
                        color: layer.color,
                        fontSize: `${Math.max(12, layer.size * 0.5)}px`,
                      }}
                    >
                      {layer.text}
                    </span>
                  ) : (
                    <div
                      style={{
                        width: `${Math.max(24, layer.size * 0.45)}px`,
                        height: `${Math.max(24, layer.size * 0.45)}px`,
                        backgroundColor: layer.color,
                        opacity: 0.85,
                        borderRadius: layer.kind === "ellipse" ? "9999px" : "2px",
                        clipPath:
                          layer.kind === "polygon"
                            ? "polygon(50% 0%, 100% 38%, 82% 100%, 18% 100%, 0% 38%)"
                            : undefined,
                      }}
                    />
                  )}
                </div>
              ))}

            {activeCaption ? (
              <div className="pointer-events-none absolute inset-x-0 bottom-5 flex justify-center px-6">
                <div className="rounded bg-black/75 px-3 py-1 text-center text-[13px] text-white shadow">
                  {activeCaption.text}
                </div>
              </div>
            ) : null}

            {s.midTopTab === "color_ref" ? (
              <div className="pointer-events-none absolute top-2 left-2 rounded bg-black/70 px-2 py-0.5 text-[11px] text-white">
                Reference frame · {activeClip?.name ?? "None"}
              </div>
            ) : null}
          </div>
        </div>
      )}

      {/* Timecode + Scrubber Ruler + 12 Flat White Transport Icons */}
      <div
        className="shrink-0 border-t px-3 pt-1.5 pb-1.5"
        style={{
          backgroundColor: "var(--nw-surface-1)",
          borderColor: "var(--nw-border)",
        }}
      >
        <div className="mb-1 flex items-center justify-between gap-2 text-[12px]">
          <div className="flex items-center gap-2">
            <span
              className="font-mono text-[13px] font-semibold"
              style={{ color: "var(--nw-cyan)" }}
            >
              {formatTimecode(s.playheadFrame)}
            </span>
            <select
              aria-label="Monitor zoom"
              value={zoom}
              onChange={(e) => setZoom(e.target.value)}
              className="h-5 cursor-pointer rounded-sm border px-1.5 text-[11px]"
              style={{
                backgroundColor: "var(--nw-surface-2)",
                borderColor: "var(--nw-border)",
                color: "var(--nw-text)",
              }}
            >
              <option>Fit</option>
              <option>50%</option>
              <option>100%</option>
              <option>200%</option>
            </select>
          </div>
          <div className="flex items-center gap-2">
            <select
              aria-label="Playback resolution"
              value={res}
              onChange={(e) => setRes(e.target.value)}
              className="h-5 cursor-pointer rounded-sm border px-1.5 text-[11px]"
              style={{
                backgroundColor: "var(--nw-surface-2)",
                borderColor: "var(--nw-border)",
                color: "var(--nw-text)",
              }}
            >
              <option>Full</option>
              <option>1/2</option>
              <option>1/4</option>
            </select>
            <button
              type="button"
              aria-label="Monitor settings"
              title="Monitor settings"
              onClick={() => s.setDialog("preferences")}
              className="flex h-5 w-5 cursor-pointer items-center justify-center rounded hover:bg-[var(--nw-hover)]"
              style={{ color: "var(--nw-muted)" }}
            >
              <Wrench className="h-3 w-3" />
            </button>
            <span className="font-mono text-[12px]" style={{ color: "var(--nw-text)" }}>
              {formatTimecode(TOTAL_FRAMES)}
            </span>
          </div>
        </div>

        {/* Tick-marked scrub ruler + hollow circle range bar */}
        <div className="relative mb-1 flex h-5 flex-col justify-end">
          <div
            aria-hidden="true"
            className="pointer-events-none absolute inset-x-0 top-0 h-2.5 opacity-35"
            style={{
              backgroundImage:
                "repeating-linear-gradient(90deg, #9ca3af 0px, #9ca3af 1px, transparent 1px, transparent 12px)",
            }}
          />
          {s.markers.map((m) => (
            <button
              key={m.id}
              type="button"
              title={`${m.name} (${formatTimecode(m.frame)})`}
              aria-label={`Jump to ${m.name}`}
              onClick={() => s.setPlayheadFrame(m.frame)}
              className="absolute top-0 h-2.5 w-1.5 -translate-x-1/2 cursor-pointer rounded-t-[1px]"
              style={{
                left: `${Math.min(100, (m.frame / TOTAL_FRAMES) * 100)}%`,
                backgroundColor: m.color,
              }}
            />
          ))}
          <input
            type="range"
            aria-label="Program scrubber"
            min={0}
            max={TOTAL_FRAMES}
            value={s.playheadFrame}
            onChange={(e) => s.setPlayheadFrame(Number(e.target.value))}
            className="nw-range-circle relative z-10 w-full cursor-pointer"
          />
          <div
            aria-hidden="true"
            className="pointer-events-none sr-only"
            style={{ width: `${progressPct}%` }}
          />
        </div>

        {/* 12 crisp flat white centered transport icons + right '+' */}
        <div className="relative flex items-center justify-center gap-1 pt-0.5">
          <button
            type="button"
            title="Add marker (M)"
            aria-label="Add marker"
            onClick={() => s.addMarker()}
            className="flex h-6 w-6 cursor-pointer items-center justify-center rounded hover:bg-[var(--nw-hover)]"
          >
            <Flag className="h-3.5 w-3.5" />
          </button>
          <button
            type="button"
            title="Mark in (I)"
            aria-label="Mark in"
            onClick={() => s.setInFrame(s.playheadFrame)}
            className="h-6 cursor-pointer rounded px-1.5 font-mono text-[12px] hover:bg-[var(--nw-hover)]"
          >
            {"{"}
          </button>
          <button
            type="button"
            title="Mark out (O)"
            aria-label="Mark out"
            onClick={() => s.setOutFrame(s.playheadFrame)}
            className="h-6 cursor-pointer rounded px-1.5 font-mono text-[12px] hover:bg-[var(--nw-hover)]"
          >
            {"}"}
          </button>
          <button
            type="button"
            title="Go to in"
            aria-label="Go to in"
            onClick={() => s.setPlayheadFrame(s.inFrame ?? 0)}
            className="flex h-6 w-6 cursor-pointer items-center justify-center rounded hover:bg-[var(--nw-hover)]"
          >
            <SkipBack className="h-3.5 w-3.5" />
          </button>
          <button
            type="button"
            title="Step back 1 frame"
            aria-label="Step back"
            onClick={() => s.setPlayheadFrame(Math.max(0, s.playheadFrame - 1))}
            className="flex h-6 w-6 cursor-pointer items-center justify-center rounded hover:bg-[var(--nw-hover)]"
          >
            <ChevronLeft className="h-3.5 w-3.5" />
          </button>
          <button
            type="button"
            title={s.playing ? "Pause (Space)" : "Play (Space)"}
            aria-label={s.playing ? "Pause" : "Play"}
            onClick={() => s.setPlaying((p) => !p)}
            className="flex h-6 w-6 cursor-pointer items-center justify-center rounded hover:bg-[var(--nw-hover)]"
          >
            {s.playing ? (
              <Pause className="h-3.5 w-3.5 fill-current" />
            ) : (
              <Play className="h-3.5 w-3.5 fill-current" />
            )}
          </button>
          <button
            type="button"
            title="Step forward 1 frame"
            aria-label="Step forward"
            onClick={() => s.setPlayheadFrame(Math.min(TOTAL_FRAMES, s.playheadFrame + 1))}
            className="flex h-6 w-6 cursor-pointer items-center justify-center rounded hover:bg-[var(--nw-hover)]"
          >
            <ChevronRight className="h-3.5 w-3.5" />
          </button>
          <button
            type="button"
            title="Go to out"
            aria-label="Go to out"
            onClick={() => s.setPlayheadFrame(s.outFrame ?? TOTAL_FRAMES)}
            className="flex h-6 w-6 cursor-pointer items-center justify-center rounded hover:bg-[var(--nw-hover)]"
          >
            <SkipForward className="h-3.5 w-3.5" />
          </button>
          <button
            type="button"
            title="Insert edit"
            aria-label="Insert edit"
            onClick={() => s.splitAtPlayhead()}
            className="flex h-6 w-6 cursor-pointer items-center justify-center rounded hover:bg-[var(--nw-hover)]"
          >
            <Layers className="h-3.5 w-3.5" />
          </button>
          <button
            type="button"
            title="Export frame"
            aria-label="Export frame"
            onClick={() => s.setDialog("export_frame")}
            className="flex h-6 w-6 cursor-pointer items-center justify-center rounded hover:bg-[var(--nw-hover)]"
          >
            <Camera className="h-3.5 w-3.5" />
          </button>
          <button
            type="button"
            title="Export media"
            aria-label="Export media"
            onClick={() => s.setMode("export")}
            className="flex h-6 w-6 cursor-pointer items-center justify-center rounded hover:bg-[var(--nw-hover)]"
          >
            <Upload className="h-3.5 w-3.5" />
          </button>
          <button
            type="button"
            title="Button editor"
            aria-label="Button editor"
            onClick={() => s.setDialog("command_palette")}
            className="absolute right-0 flex h-5 w-5 cursor-pointer items-center justify-center rounded hover:bg-[var(--nw-hover)]"
            style={{ color: "var(--nw-muted)" }}
          >
            <Plus className="h-3.5 w-3.5" />
          </button>
        </div>
      </div>
    </section>
  );
}
