"use client";

import React from "react";
import { useStudio } from "@/lib/store";

const DB_MARKS = [0, -3, -6, -9, -12, -18, -24, -36, -48, -60];

export const AudioMeters = React.memo(function AudioMeters() {
  const s = useStudio();
  const phase = (s.playheadFrame % 24) / 24;
  const levelL = s.playing ? Math.round(62 + Math.sin(phase * Math.PI * 2) * 18) : 0;
  const levelR = s.playing ? Math.round(58 + Math.cos(phase * Math.PI * 2) * 20) : 0;

  return (
    <aside
      aria-label="Audio Meters"
      className="flex w-[112px] shrink-0 flex-col border-l"
      style={{
        backgroundColor: "var(--nw-surface-1)",
        borderColor: "var(--nw-border)",
      }}
    >
      {/* Full unclipped header closes V170-UI-AUD-HEADER-001 */}
      <div
        className="flex h-[28px] shrink-0 items-center justify-center border-b px-2 text-[12px] font-medium whitespace-nowrap"
        style={{ borderColor: "var(--nw-border)", color: "var(--nw-text)" }}
      >
        Audio Meters
      </div>

      <div className="flex min-h-0 flex-1 items-stretch justify-center gap-2 px-2 py-2">
        <div className="flex flex-1 gap-1.5">
          {[
            { ch: "L", pct: levelL },
            { ch: "R", pct: levelR },
          ].map((meter) => (
            <div key={meter.ch} className="flex flex-1 flex-col items-center gap-1">
              <div
                className="relative w-full flex-1 overflow-hidden rounded-sm border"
                style={{
                  backgroundColor: "var(--nw-canvas)",
                  borderColor: "var(--nw-border)",
                }}
              >
                <div
                  className="absolute inset-x-0 bottom-0 transition-[height] duration-75"
                  style={{
                    height: `${meter.pct}%`,
                    background:
                      "linear-gradient(to top, #22c55e 0%, #22c55e 65%, #eab308 82%, #ef4444 100%)",
                  }}
                />
              </div>
              <span className="text-[11px]" style={{ color: "var(--nw-muted)" }}>
                {meter.ch}
              </span>
            </div>
          ))}
        </div>

        <div
          className="flex flex-col justify-between pb-5 text-right font-mono text-[10px]"
          style={{ color: "var(--nw-muted)" }}
        >
          {DB_MARKS.map((db) => (
            <span key={db}>{db}</span>
          ))}
        </div>
      </div>

      <div
        className="space-y-0.5 border-t px-2 py-1.5 font-mono text-[10px]"
        style={{ borderColor: "var(--nw-border)", color: "var(--nw-muted)" }}
      >
        <div className="flex justify-between">
          <span>M</span>
          <span>{s.playing ? "-14.2" : "--"} LUFS</span>
        </div>
        <div className="flex justify-between">
          <span>S</span>
          <span>{s.playing ? "-15.1" : "--"} LUFS</span>
        </div>
        <div className="flex justify-between">
          <span>TP</span>
          <span style={{ color: s.playing ? "var(--nw-accent)" : "var(--nw-muted)" }}>
            {s.playing ? "-1.8" : "--"} dBTP
          </span>
        </div>
      </div>
    </aside>
  );
});
