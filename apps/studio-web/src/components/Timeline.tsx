"use client";

import React, { useMemo, useRef, useState } from "react";
import { Eye, EyeOff, Link2, Lock, Magnet, Scissors, Unlock, Volume2, VolumeX } from "lucide-react";
import { formatTimecode } from "@/lib/presets";
import { useStudio } from "@/lib/store";
import type { TimelineClip, TimelineTrack } from "@/lib/types";

const BASE_PX_PER_SEC = 28;
const TOTAL_SECONDS = 80;

function clipThumbBackground(scene: TimelineClip["scene"]): string {
  switch (scene) {
    case "ocean_sunset":
      return "linear-gradient(to bottom, #3b3054 0%, #ea7e44 58%, #201a36 100%)";
    case "aurora":
      return "linear-gradient(135deg, #0b192c 0%, #10b981 48%, #38bdf8 100%)";
    case "city_night":
      return "linear-gradient(to bottom, #0f172a 0%, #1e293b 65%, #f59e0b 100%)";
    case "desert_dunes":
      return "linear-gradient(to bottom, #60a5fa 0%, #d97706 55%, #78350f 100%)";
    case "misty_forest":
      return "linear-gradient(to bottom, #334155 0%, #64748b 45%, #14532d 100%)";
    case "neon_loop":
      return "linear-gradient(90deg, #ec4899 0%, #eab308 35%, #22c55e 65%, #3b82f6 100%)";
  }
}

export function Timeline() {
  const s = useStudio();
  const scrollRef = useRef<HTMLDivElement | null>(null);
  const [masterMix, setMasterMix] = useState(0);
  const pxPerSec = BASE_PX_PER_SEC * s.timelineZoom;
  const totalWidth = Math.round(TOTAL_SECONDS * pxPerSec);

  const frameToX = (frame: number) => (frame / 24) * pxPerSec;
  const xToFrame = (clientX: number, rect: DOMRect) => {
    const scrollLeft = scrollRef.current?.scrollLeft ?? 0;
    const raw = ((clientX - rect.left + scrollLeft) / pxPerSec) * 24;
    return Math.max(0, Math.min(TOTAL_SECONDS * 24, Math.round(raw)));
  };

  const toggleTrack = (id: string, field: "mutedOrHidden" | "solo" | "locked" | "targeted") => {
    s.setTracks((prev) =>
      prev.map((t: TimelineTrack) => (t.id === id ? { ...t, [field]: !t[field] } : t)),
    );
  };

  const tickStepSec = pxPerSec >= 40 ? 2 : pxPerSec >= 20 ? 5 : 10;
  const ticks = useMemo(() => {
    const out: Array<number> = [];
    for (let sec = 0; sec <= TOTAL_SECONDS; sec += tickStepSec) {
      out.push(sec);
    }
    return out;
  }, [tickStepSec]);

  const onWheel = (e: React.WheelEvent<HTMLDivElement>) => {
    if (e.ctrlKey || e.altKey) {
      e.preventDefault();
      s.setTimelineZoom((z) => {
        const next = e.deltaY < 0 ? z * 1.15 : z / 1.15;
        return Math.max(0.4, Math.min(5, Number(next.toFixed(2))));
      });
    }
  };

  return (
    <section
      aria-label="Timeline"
      className="flex min-h-0 min-w-0 flex-1 flex-col"
      style={{ backgroundColor: "var(--nw-surface-1)" }}
    >
      <div
        className="flex h-[28px] shrink-0 items-center justify-between border-b px-2"
        style={{ borderColor: "var(--nw-border)" }}
      >
        <div className="flex items-center gap-2">
          <span className="text-[12px] font-medium" style={{ color: "var(--nw-text)" }}>
            Main Edit · Timeline
          </span>
          <span
            className="font-mono text-[12px] font-semibold"
            style={{ color: "var(--nw-accent)" }}
          >
            {formatTimecode(s.playheadFrame)}
          </span>
        </div>

        <div className="flex items-center gap-1">
          <button
            type="button"
            aria-pressed={s.snapEnabled}
            title="Snap in Timeline (S)"
            onClick={() => s.setSnapEnabled((v) => !v)}
            className="flex h-5 cursor-pointer items-center gap-1 rounded px-1.5 text-[11px] hover:bg-[var(--nw-hover)]"
            style={{
              backgroundColor: s.snapEnabled ? "var(--nw-accent)" : "transparent",
              color: s.snapEnabled ? "#ffffff" : "var(--nw-muted)",
            }}
          >
            <Magnet className="h-3 w-3" />
            Snap
          </button>
          <button
            type="button"
            aria-pressed={s.linkedSelection}
            title="Linked Selection"
            onClick={() => s.setLinkedSelection((v) => !v)}
            className="flex h-5 cursor-pointer items-center gap-1 rounded px-1.5 text-[11px] hover:bg-[var(--nw-hover)]"
            style={{
              backgroundColor: s.linkedSelection ? "var(--nw-surface-2)" : "transparent",
              color: s.linkedSelection ? "var(--nw-text)" : "var(--nw-muted)",
            }}
          >
            <Link2 className="h-3 w-3" />
            Link
          </button>
          <button
            type="button"
            title="Add Edit at Playhead (Ctrl+K)"
            onClick={s.splitAtPlayhead}
            className="flex h-5 cursor-pointer items-center gap-1 rounded px-1.5 text-[11px] hover:bg-[var(--nw-hover)]"
            style={{ color: "var(--nw-text)" }}
          >
            <Scissors className="h-3 w-3" />
            Split
          </button>
          <input
            type="range"
            aria-label="Timeline zoom"
            min={0.4}
            max={4}
            step={0.1}
            value={s.timelineZoom}
            onChange={(e) => s.setTimelineZoom(Number(e.target.value))}
            className="ml-2 h-1 w-20 cursor-pointer accent-[var(--nw-accent)]"
          />
        </div>
      </div>

      <div className="flex min-h-0 flex-1 overflow-hidden">
        {/* Track Headers */}
        <div
          className="flex w-[148px] shrink-0 flex-col border-r"
          style={{
            backgroundColor: "var(--nw-surface-2)",
            borderColor: "var(--nw-border)",
          }}
        >
          <div
            className="flex h-[32px] shrink-0 items-center px-2 font-mono text-[10px]"
            style={{
              borderBottom: "1px solid var(--nw-border)",
              color: "var(--nw-muted)",
            }}
          >
            Tracks ({s.tracks.length})
          </div>
          <div className="min-h-0 flex-1 overflow-hidden">
            {s.tracks.map((track) => (
              <div
                key={track.id}
                className="flex h-[44px] items-center justify-between border-b px-1.5 text-[11px]"
                style={{ borderColor: "var(--nw-border)" }}
              >
                <div className="flex items-center gap-1">
                  <button
                    type="button"
                    aria-label={`Target ${track.label}`}
                    onClick={() => toggleTrack(track.id, "targeted")}
                    className="h-5 w-6 cursor-pointer rounded text-[10px] font-semibold text-white"
                    style={{
                      backgroundColor: track.targeted ? "var(--nw-accent)" : "#334155",
                    }}
                  >
                    {track.id}
                  </button>
                  <button
                    type="button"
                    aria-label={track.locked ? `Unlock ${track.label}` : `Lock ${track.label}`}
                    onClick={() => toggleTrack(track.id, "locked")}
                    className="cursor-pointer rounded p-0.5 hover:bg-[var(--nw-hover)]"
                  >
                    {track.locked ? (
                      <Lock className="h-3 w-3" />
                    ) : (
                      <Unlock className="h-3 w-3 opacity-50" />
                    )}
                  </button>
                </div>

                <div className="flex items-center gap-0.5">
                  {track.kind === "video" ? (
                    <button
                      type="button"
                      aria-label={
                        track.mutedOrHidden ? `Show ${track.label}` : `Hide ${track.label}`
                      }
                      onClick={() => toggleTrack(track.id, "mutedOrHidden")}
                      className="cursor-pointer rounded p-0.5 hover:bg-[var(--nw-hover)]"
                    >
                      {track.mutedOrHidden ? (
                        <EyeOff className="h-3.5 w-3.5 opacity-60" />
                      ) : (
                        <Eye className="h-3.5 w-3.5" />
                      )}
                    </button>
                  ) : (
                    <>
                      <button
                        type="button"
                        aria-label={`Mute ${track.label}`}
                        onClick={() => toggleTrack(track.id, "mutedOrHidden")}
                        className="cursor-pointer rounded p-0.5 hover:bg-[var(--nw-hover)]"
                        style={{ color: track.mutedOrHidden ? "#ef4444" : "var(--nw-text)" }}
                      >
                        {track.mutedOrHidden ? (
                          <VolumeX className="h-3.5 w-3.5" />
                        ) : (
                          <Volume2 className="h-3.5 w-3.5" />
                        )}
                      </button>
                      <button
                        type="button"
                        aria-label={`Solo ${track.label}`}
                        onClick={() => toggleTrack(track.id, "solo")}
                        className="h-4 w-4 cursor-pointer rounded text-[10px] font-bold hover:bg-[var(--nw-hover)]"
                        style={{
                          backgroundColor: track.solo ? "#eab308" : "transparent",
                          color: track.solo ? "#000000" : "var(--nw-muted)",
                        }}
                      >
                        S
                      </button>
                    </>
                  )}
                </div>
              </div>
            ))}
          </div>
          <div
            className="flex h-[26px] shrink-0 items-center justify-between border-t px-2 text-[11px]"
            style={{ borderColor: "var(--nw-border)", color: "var(--nw-muted)" }}
          >
            <span>Mix</span>
            <span className="font-mono" style={{ color: "var(--nw-accent)" }}>
              {masterMix.toFixed(1)} dB
            </span>
          </div>
        </div>

        {/* Scrollable Time Ruler + Lanes with pinned Master Mix footer */}
        <div className="flex min-h-0 min-w-0 flex-1 flex-col">
          <div
            ref={scrollRef}
            onWheel={onWheel}
            className="relative min-h-0 flex-1 overflow-auto"
            style={{ backgroundColor: "var(--nw-canvas)", contain: "layout paint" }}
          >
            <div style={{ width: `${totalWidth}px` }} className="relative">
              {/* Timecode Ruler (timestamps on top row, markers docked along bottom edge) */}
              <div
                onClick={(e) => {
                  const rect = e.currentTarget.getBoundingClientRect();
                  s.setPlayheadFrame(xToFrame(e.clientX, rect));
                }}
                className="relative h-[32px] cursor-ew-resize select-none border-b"
                style={{
                  backgroundColor: "var(--nw-surface-1)",
                  borderColor: "var(--nw-border)",
                }}
              >
                {ticks.map((sec) => (
                  <div
                    key={sec}
                    className="pointer-events-none absolute top-0 h-full border-l pl-1.5 pt-0.5 font-mono text-[10px] whitespace-nowrap"
                    style={{
                      left: `${sec * pxPerSec}px`,
                      borderColor: "var(--nw-border)",
                      color: "var(--nw-muted)",
                    }}
                  >
                    {formatTimecode(sec * 24)}
                  </div>
                ))}
                {s.markers.map((m) => (
                  <div
                    key={m.id}
                    title={`${m.name} (${formatTimecode(m.frame)})`}
                    className="pointer-events-none absolute bottom-0 h-2.5 w-2 -translate-x-1/2 rounded-t-sm"
                    style={{ left: `${frameToX(m.frame)}px`, backgroundColor: m.color }}
                  />
                ))}
              </div>

              {/* Track Lanes */}
              {s.tracks.map((track) => (
                <div
                  key={track.id}
                  className="relative h-[44px] border-b"
                  style={{ borderColor: "var(--nw-border)" }}
                >
                  {s.clips
                    .filter((c) => c.trackId === track.id)
                    .map((clip) => {
                      const selected = s.selectedClipId === clip.id;
                      const left = frameToX(clip.startFrame);
                      const width = Math.max(24, frameToX(clip.durationFrames));
                      return (
                        <button
                          key={clip.id}
                          type="button"
                          onClick={() => s.setSelectedClipId(clip.id)}
                          className="absolute top-[3px] bottom-[3px] flex cursor-pointer flex-col overflow-hidden rounded border text-left transition-shadow"
                          style={{
                            left: `${left}px`,
                            width: `${width}px`,
                            borderColor: selected ? "#ffffff" : clip.labelHex,
                            boxShadow: selected ? "0 0 0 1px var(--nw-accent)" : undefined,
                            opacity: clip.enabled ? 1 : 0.45,
                            backgroundColor: clip.labelHex,
                          }}
                        >
                          <div className="flex h-[15px] w-full shrink-0 items-center justify-between bg-black/35 px-1 text-[10px] font-medium text-white">
                            <span className="truncate">{clip.name}</span>
                            {clip.hasEffects ? (
                              <span className="ml-1 shrink-0 rounded bg-emerald-500/80 px-0.5 text-[8px]">
                                fx
                              </span>
                            ) : null}
                          </div>
                          {clip.kind === "video" ? (
                            <div
                              className="relative flex-1 w-full"
                              style={{ background: clipThumbBackground(clip.scene) }}
                            >
                              {clip.hasTransitionIn ? (
                                <span
                                  aria-hidden="true"
                                  className="absolute inset-y-0 left-0 flex w-3 items-center justify-center bg-white/25 text-[9px] text-white"
                                >
                                  ×
                                </span>
                              ) : null}
                            </div>
                          ) : (
                            <div
                              className="flex-1 w-full"
                              style={{
                                background:
                                  "repeating-linear-gradient(90deg, rgba(255,255,255,0.22) 0px, rgba(255,255,255,0.22) 2px, transparent 2px, transparent 5px)",
                              }}
                            />
                          )}
                        </button>
                      );
                    })}
                </div>
              ))}

              {/* CTI Playhead */}
              <div
                aria-hidden="true"
                className="pointer-events-none absolute top-0 bottom-0 w-px bg-[#3b82f6]"
                style={{ left: `${frameToX(s.playheadFrame)}px` }}
              >
                <div className="h-2.5 w-2.5 -translate-x-1/2 rounded-b-sm bg-[#3b82f6]" />
              </div>
            </div>
          </div>

          {/* Pinned Master Mix Slider footer aligned with track-header Mix row */}
          <div
            className="flex h-[26px] shrink-0 items-center border-t px-3"
            style={{
              backgroundColor: "var(--nw-surface-1)",
              borderColor: "var(--nw-border)",
            }}
          >
            <input
              type="range"
              aria-label="Master audio mix level"
              min={-48}
              max={12}
              step={0.5}
              value={masterMix}
              onChange={(e) => setMasterMix(Number(e.target.value))}
              className="h-1 w-56 cursor-pointer accent-[var(--nw-accent)]"
            />
          </div>
        </div>
      </div>
    </section>
  );
}
