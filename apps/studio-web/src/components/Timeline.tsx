"use client";

import React, { useMemo, useRef, useState } from "react";
import {
  Eye,
  EyeOff,
  Link2,
  Lock,
  Magnet,
  Menu,
  Mic,
  Scissors,
  Unlock,
  Volume2,
  VolumeX,
  Wrench,
} from "lucide-react";
import { formatTimecode } from "@/lib/presets";
import { useStudio } from "@/lib/store";
import type { TimelineClip, TimelineTrack } from "@/lib/types";

const BASE_PX_PER_SEC = 28;
const TOTAL_SECONDS = 80;

function clipBodyColor(clip: TimelineClip): string {
  if (clip.kind === "audio") {
    return clip.trackId === "A2" ? "#2e5c2c" : "#1f4e5f";
  }
  switch (clip.scene) {
    case "misty_forest":
      return "#6b4728";
    default:
      return "#205568";
  }
}

const WAVEFORM_PATH =
  "M0,20 L0,13 L4,9 L8,14 L12,6 L16,12 L20,8 L24,15 L28,5 L32,11 L36,7 L40,14 L44,8 L48,13 L52,4 L56,12 L60,9 L64,14 L68,7 L72,11 L76,6 L80,13 L84,9 L88,15 L92,7 L96,12 L100,8 L104,13 L108,6 L112,11 L116,9 L120,14 L120,20 Z";

const AudioWaveformSvg = React.memo(function AudioWaveformSvg({ fill }: { fill: string }) {
  return (
    <svg
      aria-hidden="true"
      viewBox="0 0 120 20"
      preserveAspectRatio="none"
      className="h-full w-full opacity-55"
    >
      <path d={WAVEFORM_PATH} fill={fill} />
    </svg>
  );
});

const TransitionHatch = React.memo(function TransitionHatch() {
  return (
    <span
      aria-hidden="true"
      className="absolute inset-y-0 left-0 flex w-3.5 items-center justify-center border-r border-white/40 text-[9px] font-bold text-white"
      style={{
        backgroundImage:
          "repeating-linear-gradient(135deg, rgba(160,165,175,0.55) 0px, rgba(160,165,175,0.55) 2px, rgba(40,45,55,0.75) 2px, rgba(40,45,55,0.75) 4px)",
      }}
    >
      ×
    </span>
  );
});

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
      return "repeating-linear-gradient(90deg, #1f2937 0px, #1f2937 3px, #94a3b8 3px, #94a3b8 5px)";
    case "neon_loop":
      return "linear-gradient(90deg, #ec4899 0%, #eab308 35%, #22c55e 65%, #3b82f6 100%)";
  }
}

export function Timeline() {
  const s = useStudio();
  const scrollRef = useRef<HTMLDivElement | null>(null);
  const [masterMix, setMasterMix] = useState(0);
  const [rangePos, setRangePos] = useState(0);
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
      className="flex min-h-0 min-w-0 flex-1 flex-col border"
      style={{
        backgroundColor: "var(--nw-surface-1)",
        borderColor: "var(--nw-border)",
      }}
    >
      {/* Tab Header matching reference */}
      <div
        className="flex h-[28px] shrink-0 items-center justify-between border-b px-1.5"
        style={{ borderColor: "var(--nw-border)" }}
      >
        <div className="flex items-center gap-1">
          <Menu
            className="mr-1 h-3.5 w-3.5 shrink-0"
            style={{ color: "var(--nw-muted)" }}
            aria-hidden="true"
          />
          <span
            className="rounded-t px-2 py-1 text-[12px] font-medium"
            style={{
              color: "var(--nw-text)",
              borderBottom: "2px solid var(--nw-accent)",
            }}
          >
            Main Edit
          </span>
          <span className="px-2 py-1 text-[12px]" style={{ color: "var(--nw-muted)" }}>
            Timeline
          </span>
        </div>

        <button
          type="button"
          aria-label="Sequence settings"
          onClick={() => s.setDialog("sequence_settings")}
          className="flex h-5 w-5 cursor-pointer items-center justify-center rounded hover:bg-[var(--nw-hover)]"
          style={{ color: "var(--nw-muted)" }}
        >
          <Wrench className="h-3 w-3" />
        </button>
      </div>

      <div className="flex min-h-0 flex-1 overflow-hidden">
        {/* Track Header Column */}
        <div
          className="flex w-[144px] shrink-0 flex-col border-r"
          style={{
            backgroundColor: "var(--nw-surface-1)",
            borderColor: "var(--nw-border)",
          }}
        >
          {/* Cyan timecode + compact toolbar stacked above tracks */}
          <div
            className="flex h-[48px] shrink-0 flex-col justify-between border-b px-2 py-1"
            style={{ borderColor: "var(--nw-border)" }}
          >
            <span
              className="font-mono text-[13px] font-semibold leading-none"
              style={{ color: "var(--nw-cyan)" }}
            >
              {formatTimecode(s.playheadFrame)}
            </span>
            <div className="flex items-center gap-1">
              <button
                type="button"
                aria-pressed={s.snapEnabled}
                aria-label="Toggle snapping"
                title="Snap in timeline (S)"
                onClick={() => s.setSnapEnabled((v) => !v)}
                className="flex h-5 w-5 cursor-pointer items-center justify-center rounded hover:bg-[var(--nw-hover)]"
                style={{
                  backgroundColor: s.snapEnabled ? "var(--nw-accent)" : "transparent",
                  color: s.snapEnabled ? "#ffffff" : "var(--nw-muted)",
                }}
              >
                <Magnet className="h-3 w-3" />
              </button>
              <button
                type="button"
                aria-pressed={s.linkedSelection}
                aria-label="Linked selection"
                title="Linked selection"
                onClick={() => s.setLinkedSelection((v) => !v)}
                className="flex h-5 w-5 cursor-pointer items-center justify-center rounded hover:bg-[var(--nw-hover)]"
                style={{
                  backgroundColor: s.linkedSelection ? "var(--nw-surface-2)" : "transparent",
                  color: s.linkedSelection ? "var(--nw-text)" : "var(--nw-muted)",
                }}
              >
                <Link2 className="h-3 w-3" />
              </button>
              <button
                type="button"
                aria-label="Add edit at playhead"
                title="Add edit at playhead (Ctrl+K)"
                onClick={s.splitAtPlayhead}
                className="flex h-5 w-5 cursor-pointer items-center justify-center rounded hover:bg-[var(--nw-hover)]"
                style={{ color: "var(--nw-muted)" }}
              >
                <Scissors className="h-3 w-3" />
              </button>
            </div>
          </div>

          <div className="min-h-0 flex-1 overflow-hidden">
            {s.tracks.map((track) => (
              <div
                key={track.id}
                className="flex h-[44px] items-center justify-between border-b px-1 text-[10px]"
                style={{ borderColor: "var(--nw-border)" }}
              >
                <div className="flex items-center gap-1">
                  <button
                    type="button"
                    aria-label={track.locked ? `Unlock ${track.label}` : `Lock ${track.label}`}
                    onClick={() => toggleTrack(track.id, "locked")}
                    className="cursor-pointer rounded p-0.5 hover:bg-[var(--nw-hover)]"
                    style={{ color: "var(--nw-muted)" }}
                  >
                    {track.locked ? (
                      <Lock className="h-3 w-3" />
                    ) : (
                      <Unlock className="h-3 w-3 opacity-55" />
                    )}
                  </button>
                  {/* Tall slim 18×34 blue track badge */}
                  <button
                    type="button"
                    aria-label={`Target ${track.label}`}
                    onClick={() => toggleTrack(track.id, "targeted")}
                    className="flex h-[34px] w-[20px] cursor-pointer items-center justify-center rounded-[2px] text-[10px] font-semibold text-white"
                    style={{
                      backgroundColor: track.targeted ? "#2f6bdf" : "#2f3542",
                    }}
                  >
                    {track.id}
                  </button>
                </div>

                <div className="flex flex-1 items-center justify-between pl-1.5 pr-1">
                  <span className="truncate text-[10px]" style={{ color: "var(--nw-muted)" }}>
                    {track.label}
                  </span>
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
                          <EyeOff className="h-3 w-3 opacity-60" />
                        ) : (
                          <Eye className="h-3 w-3" />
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
                            <VolumeX className="h-3 w-3" />
                          ) : (
                            <Volume2 className="h-3 w-3" />
                          )}
                        </button>
                        <button
                          type="button"
                          aria-label={`Solo ${track.label}`}
                          onClick={() => toggleTrack(track.id, "solo")}
                          className="h-3.5 w-3.5 cursor-pointer rounded text-[9px] font-bold hover:bg-[var(--nw-hover)]"
                          style={{
                            backgroundColor: track.solo ? "#eab308" : "transparent",
                            color: track.solo ? "#000000" : "var(--nw-muted)",
                          }}
                        >
                          S
                        </button>
                        <Mic className="h-3 w-3 opacity-55" aria-hidden="true" />
                      </>
                    )}
                  </div>
                </div>
              </div>
            ))}
          </div>

          <div
            className="flex h-[24px] shrink-0 items-center justify-between border-t px-2 text-[10px]"
            style={{ borderColor: "var(--nw-border)", color: "var(--nw-muted)" }}
          >
            <span>Mix</span>
            <span className="font-mono" style={{ color: "var(--nw-cyan)" }}>
              {masterMix.toFixed(1)}
            </span>
          </div>
        </div>

        {/* Scrollable Ruler + Render Bar + Track Lanes */}
        <div className="flex min-h-0 min-w-0 flex-1 flex-col">
          <div
            ref={scrollRef}
            onWheel={onWheel}
            className="relative min-h-0 flex-1 overflow-auto"
            style={{ backgroundColor: "var(--nw-canvas)", contain: "layout paint" }}
          >
            <div style={{ width: `${totalWidth}px` }} className="relative">
              {/* Timecode Ruler + yellow/green render bar */}
              <div
                onClick={(e) => {
                  const rect = e.currentTarget.getBoundingClientRect();
                  s.setPlayheadFrame(xToFrame(e.clientX, rect));
                }}
                className="relative h-[48px] cursor-ew-resize select-none border-b"
                style={{
                  backgroundColor: "var(--nw-surface-1)",
                  borderColor: "var(--nw-border)",
                }}
              >
                {ticks.map((sec) => (
                  <div
                    key={sec}
                    className="pointer-events-none absolute top-4 bottom-1 border-l pl-1 font-mono text-[10px] whitespace-nowrap"
                    style={{
                      left: `${sec * pxPerSec}px`,
                      borderColor: "var(--nw-border)",
                      color: "var(--nw-muted)",
                    }}
                  >
                    {formatTimecode(sec * 24)}
                  </div>
                ))}
                {/* Continuous 2px yellow/green render bar */}
                <div
                  aria-hidden="true"
                  className="pointer-events-none absolute inset-x-0 bottom-0 flex h-[2px]"
                >
                  <div className="h-full w-[420px] bg-[#eab308]" />
                  <div className="h-full w-[300px] bg-[#22c55e]" />
                </div>
                {s.markers.map((m) => (
                  <div
                    key={m.id}
                    title={`${m.name} (${formatTimecode(m.frame)})`}
                    className="pointer-events-none absolute top-1 h-2.5 w-2 -translate-x-1/2 rounded-t-[1px]"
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
                      const width = Math.max(28, frameToX(clip.durationFrames));
                      const bodyBg = clipBodyColor(clip);
                      return (
                        <button
                          key={clip.id}
                          type="button"
                          onClick={() => s.setSelectedClipId(clip.id)}
                          className="absolute top-[2px] bottom-[2px] flex cursor-pointer flex-col overflow-hidden rounded-[2px] border text-left"
                          style={{
                            left: `${left}px`,
                            width: `${width}px`,
                            borderColor: selected ? "#e5e7eb" : "rgba(255,255,255,0.16)",
                            opacity: clip.enabled ? 1 : 0.45,
                            backgroundColor: bodyBg,
                          }}
                        >
                          <div className="flex h-[13px] w-full shrink-0 items-center justify-between bg-black/25 px-1 text-[9px] font-medium text-white">
                            <span className="truncate">{clip.name}</span>
                            {clip.hasEffects ? (
                              <span className="ml-1 shrink-0 text-[8px] opacity-85">fx</span>
                            ) : null}
                          </div>

                          {clip.kind === "video" ? (
                            <div className="relative flex flex-1 w-full items-stretch">
                              {/* Single left head-frame thumbnail matching reference */}
                              <div
                                aria-hidden="true"
                                className="h-full w-[38px] shrink-0 border-r border-black/30"
                                style={{ background: clipThumbBackground(clip.scene) }}
                              />
                              <div className="flex-1" style={{ backgroundColor: bodyBg }} />
                              {clip.hasTransitionIn ? <TransitionHatch /> : null}
                            </div>
                          ) : (
                            <div className="relative flex flex-1 w-full items-end overflow-hidden">
                              <AudioWaveformSvg
                                fill={
                                  clip.trackId === "A2"
                                    ? "rgba(134, 239, 172, 0.55)"
                                    : "rgba(125, 211, 252, 0.5)"
                                }
                              />
                              {clip.hasTransitionIn ? <TransitionHatch /> : null}
                            </div>
                          )}
                        </button>
                      );
                    })}
                </div>
              ))}

              {/* CTI Playhead */}
              <div
                aria-hidden="true"
                className="pointer-events-none absolute top-0 bottom-0 w-px bg-[#38bdf8]"
                style={{ left: `${frameToX(s.playheadFrame)}px` }}
              >
                <div className="h-2.5 w-2 -translate-x-1/2 rounded-b-[2px] bg-[#38bdf8]" />
              </div>
            </div>
          </div>

          {/* Bottom Range Slider + Mix control */}
          <div
            className="flex h-[24px] shrink-0 items-center gap-3 border-t px-3"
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
              className="nw-range-circle w-28 cursor-pointer"
            />
            <input
              type="range"
              aria-label="Timeline scroll range"
              min={0}
              max={100}
              value={rangePos}
              onChange={(e) => {
                const v = Number(e.target.value);
                setRangePos(v);
                if (scrollRef.current) {
                  scrollRef.current.scrollLeft = (v / 100) * Math.max(0, totalWidth - 600);
                }
              }}
              className="nw-range-circle flex-1 cursor-pointer"
            />
          </div>
        </div>
      </div>
    </section>
  );
}
