"use client";

import React, { Suspense, lazy } from "react";
import { Menu } from "lucide-react";
import { useStudio } from "@/lib/store";
import type { TimelineTrack } from "@/lib/types";

const ColorGradingPanel = lazy(() =>
  import("./ColorScopesPanels").then((m) => ({ default: m.ColorGradingPanel })),
);
const CaptionsTextPanel = lazy(() =>
  import("./GraphicsTextPanels").then((m) => ({ default: m.CaptionsTextPanel })),
);
const EssentialGraphicsPanel = lazy(() =>
  import("./GraphicsTextPanels").then((m) => ({ default: m.EssentialGraphicsPanel })),
);

export function LeftTopInspector() {
  const s = useStudio();
  const selectedClip = s.clips.find((c) => c.id === s.selectedClipId) ?? null;
  const audioTracks = s.tracks.filter((t) => t.kind === "audio");

  const setTrackField = (id: string, patch: Partial<TimelineTrack>) => {
    s.setTracks((prev) => prev.map((t) => (t.id === id ? { ...t, ...patch } : t)));
  };

  return (
    <section
      aria-label="Source panel"
      className="flex min-h-0 min-w-0 flex-1 flex-col border"
      style={{
        backgroundColor: "var(--nw-surface-1)",
        borderColor: "var(--nw-border)",
      }}
    >
      <div
        role="tablist"
        aria-label="Source panel tabs"
        className="flex h-[28px] shrink-0 items-center gap-0.5 overflow-x-auto border-b px-1.5"
        style={{ borderColor: "var(--nw-border)" }}
      >
        <Menu
          className="mr-1 h-3.5 w-3.5 shrink-0"
          style={{ color: "var(--nw-muted)" }}
          aria-hidden="true"
        />
        {[
          { id: "source", label: "Source" },
          { id: "effect_controls", label: "Effect Controls" },
          { id: "audio_mixer", label: "Audio Clip Mixer" },
          { id: "metadata", label: "Metadata" },
        ].map((t) => {
          const active = s.leftTopTab === t.id;
          return (
            <button
              key={t.id}
              type="button"
              role="tab"
              aria-selected={active}
              onClick={() => s.setLeftTopTab(t.id)}
              className="shrink-0 cursor-pointer rounded-t px-2.5 py-1 text-[12px] font-medium hover:bg-[var(--nw-hover)]"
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

      <div className="flex min-h-0 flex-1 flex-col overflow-y-auto p-3 text-[12px]">
        {s.leftTopTab === "source" && (
          <div
            className="flex flex-1 items-center justify-center"
            style={{ color: "var(--nw-muted)" }}
          >
            {selectedClip ? `Loaded: ${selectedClip.name}` : "(no clips)"}
          </div>
        )}

        {s.leftTopTab === "effect_controls" && (
          <div className="space-y-2.5">
            {selectedClip ? (
              <>
                <div className="font-medium" style={{ color: "var(--nw-text)" }}>
                  {selectedClip.name}
                </div>
                <label className="flex items-center gap-2 text-[11px]">
                  <span className="w-16" style={{ color: "var(--nw-muted)" }}>
                    Scale
                  </span>
                  <input
                    type="range"
                    min={10}
                    max={300}
                    value={selectedClip.scale}
                    onChange={(e) =>
                      s.updateClip(
                        selectedClip.id,
                        { scale: Number(e.target.value) },
                        "Change Scale",
                      )
                    }
                    className="h-1 flex-1 cursor-pointer accent-[var(--nw-accent)]"
                  />
                  <span className="w-10 text-right font-mono">{selectedClip.scale}%</span>
                </label>
                <label className="flex items-center gap-2 text-[11px]">
                  <span className="w-16" style={{ color: "var(--nw-muted)" }}>
                    Opacity
                  </span>
                  <input
                    type="range"
                    min={0}
                    max={100}
                    value={selectedClip.opacity}
                    onChange={(e) =>
                      s.updateClip(
                        selectedClip.id,
                        { opacity: Number(e.target.value) },
                        "Change Opacity",
                      )
                    }
                    className="h-1 flex-1 cursor-pointer accent-[var(--nw-accent)]"
                  />
                  <span className="w-10 text-right font-mono">{selectedClip.opacity}%</span>
                </label>
                <label className="flex items-center gap-2 text-[11px]">
                  <span className="w-16" style={{ color: "var(--nw-muted)" }}>
                    Speed
                  </span>
                  <input
                    type="range"
                    min={25}
                    max={400}
                    value={selectedClip.speedPct}
                    onChange={(e) =>
                      s.updateClip(
                        selectedClip.id,
                        { speedPct: Number(e.target.value) },
                        "Change Speed",
                      )
                    }
                    className="h-1 flex-1 cursor-pointer accent-[var(--nw-accent)]"
                  />
                  <span className="w-10 text-right font-mono">{selectedClip.speedPct}%</span>
                </label>
              </>
            ) : (
              <p style={{ color: "var(--nw-muted)" }}>
                Select a clip in the timeline to adjust Motion and Opacity.
              </p>
            )}
          </div>
        )}

        {/* Aligned grid layout closes V170-UI-MIXER-001 */}
        {s.leftTopTab === "audio_mixer" && (
          <div className="grid grid-cols-3 gap-3">
            {audioTracks.map((track) => (
              <div
                key={track.id}
                className="flex flex-col items-center gap-2 rounded border p-2.5"
                style={{
                  backgroundColor: "var(--nw-surface-2)",
                  borderColor: "var(--nw-border)",
                }}
              >
                <div className="text-[11px] font-semibold" style={{ color: "var(--nw-text)" }}>
                  {track.id}
                </div>
                <div className="flex w-full items-center gap-1.5 text-[10px]">
                  <span className="shrink-0" style={{ color: "var(--nw-muted)" }}>
                    Pan
                  </span>
                  <input
                    type="range"
                    aria-label={`${track.label} pan`}
                    min={-100}
                    max={100}
                    value={track.pan}
                    onChange={(e) => setTrackField(track.id, { pan: Number(e.target.value) })}
                    className="h-1 min-w-0 flex-1 cursor-pointer accent-[var(--nw-accent)]"
                  />
                </div>
                <div className="flex h-24 items-center justify-center">
                  <input
                    type="range"
                    aria-label={`${track.label} volume`}
                    min={-48}
                    max={12}
                    step={0.5}
                    value={track.volumeDb}
                    onChange={(e) => setTrackField(track.id, { volumeDb: Number(e.target.value) })}
                    className="w-20 -rotate-90 cursor-pointer accent-[var(--nw-accent)]"
                  />
                </div>
                <div className="font-mono text-[10px]" style={{ color: "var(--nw-accent)" }}>
                  {track.volumeDb.toFixed(1)} dB
                </div>
                <div className="flex gap-1">
                  <button
                    type="button"
                    onClick={() => setTrackField(track.id, { mutedOrHidden: !track.mutedOrHidden })}
                    className="h-5 w-6 cursor-pointer rounded text-[10px] font-bold"
                    style={{
                      backgroundColor: track.mutedOrHidden ? "#ef4444" : "var(--nw-canvas)",
                      color: track.mutedOrHidden ? "#ffffff" : "var(--nw-muted)",
                    }}
                  >
                    M
                  </button>
                  <button
                    type="button"
                    onClick={() => setTrackField(track.id, { solo: !track.solo })}
                    className="h-5 w-6 cursor-pointer rounded text-[10px] font-bold"
                    style={{
                      backgroundColor: track.solo ? "#eab308" : "var(--nw-canvas)",
                      color: track.solo ? "#000000" : "var(--nw-muted)",
                    }}
                  >
                    S
                  </button>
                </div>
              </div>
            ))}
          </div>
        )}

        {s.leftTopTab === "metadata" && (
          <dl className="space-y-1 font-mono text-[11px]">
            <div className="flex justify-between">
              <dt style={{ color: "var(--nw-muted)" }}>Color Space</dt>
              <dd>Rec. 709 (SDR)</dd>
            </div>
            <div className="flex justify-between">
              <dt style={{ color: "var(--nw-muted)" }}>Audio Rate</dt>
              <dd>48000 Hz · Stereo</dd>
            </div>
            <div className="flex justify-between">
              <dt style={{ color: "var(--nw-muted)" }}>GPU Engine</dt>
              <dd>{s.gpuStatus.active_backend}</dd>
            </div>
          </dl>
        )}
      </div>
    </section>
  );
}

export function RightTopInspector() {
  const s = useStudio();
  const selectedClip = s.clips.find((c) => c.id === s.selectedClipId) ?? null;

  return (
    <section
      aria-label="Inspector panel"
      className="flex min-h-0 w-full flex-col border"
      style={{
        backgroundColor: "var(--nw-surface-1)",
        borderColor: "var(--nw-border)",
      }}
    >
      <div
        role="tablist"
        aria-label="Inspector tabs"
        className="flex h-[28px] shrink-0 items-center gap-0.5 overflow-x-auto border-b px-1.5"
        style={{ borderColor: "var(--nw-border)" }}
      >
        <Menu
          className="mr-1 h-3.5 w-3.5 shrink-0"
          style={{ color: "var(--nw-muted)" }}
          aria-hidden="true"
        />
        {[
          { id: "properties", label: "Properties" },
          { id: "color", label: "Color" },
          { id: "graphics", label: "Graphics" },
          { id: "text", label: "Text" },
        ].map((t) => {
          const active = s.rightTopTab === t.id;
          return (
            <button
              key={t.id}
              type="button"
              role="tab"
              aria-selected={active}
              onClick={() => s.setRightTopTab(t.id)}
              className="shrink-0 cursor-pointer rounded-t px-2.5 py-1 text-[12px] font-medium hover:bg-[var(--nw-hover)]"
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

      <div className="min-h-0 flex-1 overflow-y-auto p-3 text-[12px]">
        {s.rightTopTab === "properties" && (
          <div className="flex h-full flex-col gap-2">
            {selectedClip ? (
              <>
                <div className="font-medium" style={{ color: "var(--nw-text)" }}>
                  {selectedClip.name}
                </div>
                <dl className="space-y-1 font-mono text-[11px]">
                  <div className="flex justify-between">
                    <dt style={{ color: "var(--nw-muted)" }}>Track</dt>
                    <dd>{selectedClip.trackId}</dd>
                  </div>
                  <div className="flex justify-between">
                    <dt style={{ color: "var(--nw-muted)" }}>Start</dt>
                    <dd>{selectedClip.startFrame}f</dd>
                  </div>
                  <div className="flex justify-between">
                    <dt style={{ color: "var(--nw-muted)" }}>Duration</dt>
                    <dd>{selectedClip.durationFrames}f</dd>
                  </div>
                </dl>
                <label className="mt-1 flex cursor-pointer items-center gap-2 text-[11px]">
                  <input
                    type="checkbox"
                    checked={selectedClip.enabled}
                    onChange={(e) =>
                      s.updateClip(selectedClip.id, { enabled: e.target.checked }, "Toggle Clip")
                    }
                    className="cursor-pointer accent-[var(--nw-accent)]"
                  />
                  Enabled
                </label>
              </>
            ) : (
              <div
                className="flex flex-1 items-center justify-center"
                style={{ color: "var(--nw-muted)" }}
              >
                Select a clip to see its properties
              </div>
            )}
          </div>
        )}

        <Suspense fallback={null}>
          {s.rightTopTab === "color" && <ColorGradingPanel />}
          {s.rightTopTab === "graphics" && <EssentialGraphicsPanel />}
          {s.rightTopTab === "text" && <CaptionsTextPanel />}
        </Suspense>
      </div>
    </section>
  );
}
