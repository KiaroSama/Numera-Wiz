"use client";

import React, { useState } from "react";
import { Menu } from "lucide-react";
import { useStudio } from "@/lib/store";

const DB_MARKS = [
  0, -3, -6, -9, -12, -15, -18, -21, -24, -27, -30, -33, -36, -39, -42, -45, -48, -51, -54, -57,
];

export const AudioMeters = React.memo(function AudioMeters() {
  const s = useStudio();
  const [soloL, setSoloL] = useState(false);
  const [soloR, setSoloR] = useState(false);
  const phase = (s.playheadFrame % 24) / 24;
  const levelL = s.playing && !soloR ? Math.round(62 + Math.sin(phase * Math.PI * 2) * 18) : 0;
  const levelR = s.playing && !soloL ? Math.round(58 + Math.cos(phase * Math.PI * 2) * 20) : 0;

  return (
    <aside
      aria-label="Audio Meters"
      className="flex w-[116px] shrink-0 flex-col border"
      style={{
        backgroundColor: "var(--nw-surface-1)",
        borderColor: "var(--nw-border)",
      }}
    >
      <div
        className="flex h-[28px] shrink-0 items-center gap-1.5 border-b px-2 text-[12px] font-medium whitespace-nowrap"
        style={{ borderColor: "var(--nw-border)", color: "var(--nw-text)" }}
      >
        <Menu
          className="h-3.5 w-3.5 shrink-0"
          style={{ color: "var(--nw-muted)" }}
          aria-hidden="true"
        />
        <span>Audio Meters</span>
      </div>

      <div className="flex min-h-0 flex-1 items-stretch gap-1.5 px-2 pt-2 pb-1">
        <div className="flex flex-1 gap-1">
          {[
            { ch: "L", pct: levelL, solo: soloL, toggle: () => setSoloL((v) => !v) },
            { ch: "R", pct: levelR, solo: soloR, toggle: () => setSoloR((v) => !v) },
          ].map((meter) => (
            <div key={meter.ch} className="flex flex-1 flex-col items-center gap-1">
              <div
                className="relative w-full flex-1 overflow-hidden border"
                style={{
                  backgroundColor: "#0a0a0c",
                  borderColor: "var(--nw-border)",
                }}
              >
                <div
                  className="absolute inset-x-0 bottom-0 transition-[height] duration-75"
                  style={{
                    height: `${meter.pct}%`,
                    background:
                      "linear-gradient(to top, #22c55e 0%, #22c55e 68%, #eab308 84%, #ef4444 100%)",
                  }}
                />
              </div>
              <button
                type="button"
                aria-label={`Solo ${meter.ch}`}
                aria-pressed={meter.solo}
                onClick={meter.toggle}
                className="h-4 w-4 cursor-pointer rounded-sm text-[9px] font-bold hover:bg-[var(--nw-hover)]"
                style={{
                  backgroundColor: meter.solo ? "#eab308" : "transparent",
                  color: meter.solo ? "#000000" : "var(--nw-muted)",
                }}
              >
                S
              </button>
            </div>
          ))}
        </div>

        <div className="flex flex-col items-end justify-between pb-5 text-right font-mono text-[9px] leading-none">
          {DB_MARKS.map((db) => (
            <div
              key={db}
              className="flex items-center gap-0.5"
              style={{ color: "var(--nw-muted)" }}
            >
              <span className="h-px w-1 bg-[#686870]" aria-hidden="true" />
              <span>{db}</span>
            </div>
          ))}
          <span className="mt-0.5 text-[8px]" style={{ color: "var(--nw-muted)" }}>
            dB
          </span>
        </div>
      </div>

      <div
        className="space-y-0.5 border-t px-2 py-1 font-mono text-[9px] leading-tight"
        style={{ borderColor: "var(--nw-border)", color: "var(--nw-muted)" }}
      >
        <div className="flex justify-between">
          <span>M</span>
          <span>{s.playing ? "-14.2" : "-"} LUFS</span>
        </div>
        <div className="flex justify-between">
          <span>S</span>
          <span>{s.playing ? "-15.1" : "-"} LUFS</span>
        </div>
        <div className="flex justify-between">
          <span>I</span>
          <span>{s.playing ? "-14.8" : "-"} LUFS</span>
        </div>
        <div className="flex justify-between">
          <span>TP</span>
          <span style={{ color: s.playing ? "var(--nw-cyan)" : "var(--nw-muted)" }}>
            {s.playing ? "-1.8" : "-"} dBTP
          </span>
        </div>
      </div>
    </aside>
  );
});
