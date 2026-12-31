"use client";

import React, { useMemo, useState } from "react";
import { Folder, Search } from "lucide-react";
import { formatTimecode } from "@/lib/presets";
import { useStudio } from "@/lib/store";

const TABS = [
  { id: "project", label: "Project" },
  { id: "media", label: "Media" },
  { id: "libraries", label: "Libraries" },
  { id: "info", label: "Info" },
  { id: "effects", label: "Effects" },
  { id: "markers", label: "Markers" },
  { id: "history", label: "History" },
];

const BINS = [
  { name: "Footage", count: "6 items" },
  { name: "Audio", count: "1 item" },
  { name: "Graphics", count: "3 items" },
  { name: "Sequences", count: "2 items" },
];

const EFFECTS_LIST = [
  "Gaussian Blur",
  "Color Balance",
  "Hue / Saturation",
  "Curves",
  "Unsharp Mask",
  "Vignette",
  "Cross Dissolve",
  "Dip to Black",
  "Crop",
  "Transform",
  "Audio DeNoise",
  "Parametric EQ",
];

export function ProjectPanel() {
  const s = useStudio();
  const [query, setQuery] = useState("");
  const [selectedBin, setSelectedBin] = useState<string | null>(null);

  const filteredBins = useMemo(
    () => BINS.filter((b) => b.name.toLowerCase().includes(query.toLowerCase())),
    [query],
  );
  const filteredEffects = useMemo(
    () => EFFECTS_LIST.filter((ef) => ef.toLowerCase().includes(query.toLowerCase())),
    [query],
  );

  return (
    <section
      aria-label="Project panel"
      className="flex min-h-0 w-full flex-col border-r"
      style={{
        backgroundColor: "var(--nw-surface-1)",
        borderColor: "var(--nw-border)",
      }}
    >
      <div
        role="tablist"
        aria-label="Project panel tabs"
        className="flex h-[28px] shrink-0 items-center gap-0.5 overflow-x-auto border-b px-1"
        style={{ borderColor: "var(--nw-border)" }}
      >
        {TABS.map((t) => {
          const active = s.leftBotTab === t.id;
          return (
            <button
              key={t.id}
              type="button"
              role="tab"
              aria-selected={active}
              onClick={() => s.setLeftBotTab(t.id)}
              className="shrink-0 cursor-pointer rounded-t px-2 py-1 text-[11px] font-medium hover:bg-[var(--nw-hover)]"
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

      <div className="min-h-0 flex-1 overflow-y-auto p-2 text-[12px]">
        {(s.leftBotTab === "project" || s.leftBotTab === "effects") && (
          <>
            <div className="mb-2 flex items-center justify-between gap-2">
              <span className="truncate font-medium" style={{ color: "var(--nw-text)" }}>
                {s.projectTitle}.nwproj{selectedBin ? ` / ${selectedBin}` : ""}
              </span>
              {selectedBin ? (
                <button
                  type="button"
                  onClick={() => setSelectedBin(null)}
                  className="shrink-0 cursor-pointer text-[11px] hover:underline"
                  style={{ color: "var(--nw-accent)" }}
                >
                  Up
                </button>
              ) : null}
            </div>

            <div className="relative mb-2">
              <Search
                className="pointer-events-none absolute top-1/2 left-2 h-3.5 w-3.5 -translate-y-1/2"
                style={{ color: "var(--nw-muted)" }}
              />
              <input
                type="search"
                value={query}
                onChange={(e) => setQuery(e.target.value)}
                placeholder={s.leftBotTab === "effects" ? "Search effects…" : "Search project…"}
                className="h-7 w-full rounded border pr-2 pl-7 text-[12px] outline-none"
                style={{
                  backgroundColor: "var(--nw-surface-2)",
                  borderColor: "var(--nw-border)",
                  color: "var(--nw-text)",
                }}
              />
            </div>
          </>
        )}

        {s.leftBotTab === "project" && (
          <div className="grid grid-cols-2 gap-2">
            {filteredBins.map((bin) => (
              <button
                key={bin.name}
                type="button"
                onClick={() => setSelectedBin(bin.name)}
                className="flex cursor-pointer flex-col items-center gap-1 rounded border p-2.5 transition-colors hover:bg-[var(--nw-hover)]"
                style={{
                  backgroundColor: "var(--nw-surface-2)",
                  borderColor: "var(--nw-border)",
                }}
              >
                <Folder className="h-7 w-7 text-amber-500" />
                <span className="font-medium" style={{ color: "var(--nw-text)" }}>
                  {bin.name}
                </span>
                <span className="text-[10px]" style={{ color: "var(--nw-muted)" }}>
                  {bin.count}
                </span>
              </button>
            ))}
          </div>
        )}

        {s.leftBotTab === "media" && (
          <div className="space-y-1.5" style={{ color: "var(--nw-muted)" }}>
            <p className="font-medium" style={{ color: "var(--nw-text)" }}>
              Media Browser
            </p>
            <p>Browse local drives or open Import to inspect FFmpeg 9.1 formats.</p>
            <button
              type="button"
              onClick={() => s.setMode("import")}
              className="mt-1 cursor-pointer rounded px-2.5 py-1 text-[12px] text-white"
              style={{ backgroundColor: "var(--nw-accent)" }}
            >
              Open Import Workbench
            </button>
          </div>
        )}

        {s.leftBotTab === "libraries" && (
          <p style={{ color: "var(--nw-muted)" }}>
            Local templates and presets saved inside your project root.
          </p>
        )}

        {s.leftBotTab === "info" && (
          <dl className="space-y-1 font-mono text-[11px]">
            <div className="flex justify-between">
              <dt style={{ color: "var(--nw-muted)" }}>Sequence</dt>
              <dd>1920×1080 · 23.976 fps</dd>
            </div>
            <div className="flex justify-between">
              <dt style={{ color: "var(--nw-muted)" }}>Clips</dt>
              <dd>{s.clips.length}</dd>
            </div>
            <div className="flex justify-between">
              <dt style={{ color: "var(--nw-muted)" }}>GPU Surface</dt>
              <dd>{s.gpuStatus.active_backend}</dd>
            </div>
            <div className="flex justify-between">
              <dt style={{ color: "var(--nw-muted)" }}>FFmpeg</dt>
              <dd>{s.ffmpegStatus.available ? "Ready" : "Missing"}</dd>
            </div>
          </dl>
        )}

        {s.leftBotTab === "effects" && (
          <ul className="space-y-0.5">
            {filteredEffects.map((ef) => (
              <li key={ef}>
                <button
                  type="button"
                  onClick={() => s.setStatus(`Selected effect: ${ef}`)}
                  className="flex w-full cursor-pointer items-center justify-between rounded px-2 py-1 text-left hover:bg-[var(--nw-hover)]"
                  style={{ color: "var(--nw-text)" }}
                >
                  <span>{ef}</span>
                  <span className="text-[10px]" style={{ color: "var(--nw-accent)" }}>
                    GPU
                  </span>
                </button>
              </li>
            ))}
          </ul>
        )}

        {s.leftBotTab === "markers" && (
          <div className="space-y-1">
            {s.markers.length === 0 ? (
              <p style={{ color: "var(--nw-muted)" }}>No markers yet. Press M to add one.</p>
            ) : (
              s.markers.map((m) => (
                <div
                  key={m.id}
                  className="flex items-center justify-between rounded border px-2 py-1"
                  style={{ borderColor: "var(--nw-border)" }}
                >
                  <button
                    type="button"
                    onClick={() => s.setPlayheadFrame(m.frame)}
                    className="flex cursor-pointer items-center gap-2 text-left"
                  >
                    <span
                      className="h-2.5 w-2.5 rounded-full"
                      style={{ backgroundColor: m.color }}
                    />
                    <span>{m.name}</span>
                  </button>
                  <div className="flex items-center gap-1.5">
                    <span className="font-mono text-[10px]" style={{ color: "var(--nw-muted)" }}>
                      {formatTimecode(m.frame)}
                    </span>
                    <button
                      type="button"
                      onClick={() => s.removeMarker(m.id)}
                      className="cursor-pointer text-[10px] hover:underline"
                      style={{ color: "#ef4444" }}
                    >
                      Del
                    </button>
                  </div>
                </div>
              ))
            )}
          </div>
        )}

        {s.leftBotTab === "history" && (
          <ul className="space-y-0.5">
            {s.history.map((h, idx) => (
              <li key={`${h.label}-${idx}`}>
                <button
                  type="button"
                  onClick={() => s.jumpHistory(idx)}
                  className="flex w-full cursor-pointer items-center justify-between rounded px-2 py-1 text-left hover:bg-[var(--nw-hover)]"
                  style={{
                    backgroundColor: idx === s.historyIndex ? "var(--nw-accent)" : "transparent",
                    color: idx === s.historyIndex ? "#ffffff" : "var(--nw-text)",
                  }}
                >
                  <span className="truncate">{h.label}</span>
                  <span className="font-mono text-[10px] opacity-75">#{idx}</span>
                </button>
              </li>
            ))}
          </ul>
        )}
      </div>
    </section>
  );
}
