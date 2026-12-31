"use client";

import React, { useMemo, useState } from "react";
import {
  ArrowUp,
  ArrowUpDown,
  Filter,
  Folder,
  FolderPlus,
  LayoutGrid,
  List,
  Menu,
  Move,
  Search,
  Trash2,
} from "lucide-react";
import { formatTimecode } from "@/lib/presets";
import { useStudio } from "@/lib/store";

const TABS = [
  { id: "project", label: "Project" },
  { id: "media", label: "Media Browser" },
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
  const [viewMode, setViewMode] = useState<"list" | "icon" | "freeform">("icon");
  const [iconScale, setIconScale] = useState(40);

  const filteredBins = useMemo(
    () => BINS.filter((b) => b.name.toLowerCase().includes(query.toLowerCase())),
    [query],
  );
  const filteredEffects = useMemo(
    () => EFFECTS_LIST.filter((ef) => ef.toLowerCase().includes(query.toLowerCase())),
    [query],
  );

  const totalItems = BINS.reduce((acc, b) => acc + Number.parseInt(b.count, 10), 0);

  return (
    <section
      aria-label="Project panel"
      className="flex min-h-0 w-full flex-col border"
      style={{
        backgroundColor: "var(--nw-surface-1)",
        borderColor: "var(--nw-border)",
      }}
    >
      <div
        role="tablist"
        aria-label="Project panel tabs"
        className="flex h-[28px] shrink-0 items-center gap-0.5 overflow-x-auto border-b px-1.5"
        style={{ borderColor: "var(--nw-border)" }}
      >
        <Menu
          className="mr-1 h-3.5 w-3.5 shrink-0"
          style={{ color: "var(--nw-muted)" }}
          aria-hidden="true"
        />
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

      <div className="flex min-h-0 flex-1 flex-col overflow-y-auto px-2.5 py-2 text-[12px]">
        {(s.leftBotTab === "project" || s.leftBotTab === "effects") && (
          <>
            <div className="mb-1.5 flex items-center gap-1.5 text-[11px]">
              <button
                type="button"
                aria-label="Parent bin"
                onClick={() => setSelectedBin(null)}
                className="flex h-4 w-4 cursor-pointer items-center justify-center rounded hover:bg-[var(--nw-hover)]"
                style={{ color: "var(--nw-muted)" }}
              >
                <ArrowUp className="h-3 w-3" />
              </button>
              <span className="truncate font-medium" style={{ color: "var(--nw-text)" }}>
                {s.projectTitle}.nwproj{selectedBin ? ` / ${selectedBin}` : ""}
              </span>
            </div>

            <div className="mb-4 flex items-center justify-between gap-2">
              <div className="flex items-center gap-1.5">
                <input
                  type="search"
                  value={query}
                  onChange={(e) => setQuery(e.target.value)}
                  aria-label={s.leftBotTab === "effects" ? "Search effects" : "Search project"}
                  placeholder="Search"
                  className="h-6 w-[180px] rounded-full border px-2.5 text-[11px] outline-none"
                  style={{
                    backgroundColor: "var(--nw-surface-2)",
                    borderColor: "var(--nw-border)",
                    color: "var(--nw-text)",
                  }}
                />
                <Search
                  className="h-3.5 w-3.5 shrink-0"
                  style={{ color: "var(--nw-muted)" }}
                  aria-hidden="true"
                />
              </div>
              <span className="shrink-0 text-[11px]" style={{ color: "var(--nw-muted)" }}>
                {totalItems} items
              </span>
            </div>
          </>
        )}

        {s.leftBotTab === "project" && (
          <div className="grid grid-cols-4 gap-3 pt-1">
            {filteredBins.map((bin) => (
              <button
                key={bin.name}
                type="button"
                onClick={() => setSelectedBin(bin.name)}
                className="flex cursor-pointer flex-col items-center gap-1.5 rounded px-1 py-2 transition-colors hover:bg-[var(--nw-hover)]"
              >
                <Folder className="h-9 w-9 text-[#d98a2b]" strokeWidth={1.6} aria-hidden="true" />
                <div className="flex items-baseline gap-1.5 text-[11px] leading-none">
                  <span className="font-medium" style={{ color: "var(--nw-text)" }}>
                    {bin.name}
                  </span>
                  <span className="text-[10px]" style={{ color: "var(--nw-muted)" }}>
                    {bin.count}
                  </span>
                </div>
              </button>
            ))}
          </div>
        )}

        {s.leftBotTab === "media" && (
          <div className="space-y-1.5" style={{ color: "var(--nw-muted)" }}>
            <p className="font-medium" style={{ color: "var(--nw-text)" }}>
              Media browser
            </p>
            <p>Browse local drives or open Import to inspect FFmpeg 9.1 formats.</p>
            <button
              type="button"
              onClick={() => s.setMode("import")}
              className="mt-1 cursor-pointer rounded px-2.5 py-1 text-[12px] text-white"
              style={{ backgroundColor: "var(--nw-accent)" }}
            >
              Open import workbench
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
              <dt style={{ color: "var(--nw-muted)" }}>GPU surface</dt>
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

      {/* Bottom project toolbar matching reference */}
      <div
        className="flex h-[26px] shrink-0 items-center justify-between border-t px-2"
        style={{ borderColor: "var(--nw-border)", color: "var(--nw-muted)" }}
      >
        <div className="flex items-center gap-1">
          <button
            type="button"
            aria-label="List view"
            aria-pressed={viewMode === "list"}
            onClick={() => setViewMode("list")}
            className="flex h-5 w-5 cursor-pointer items-center justify-center rounded hover:bg-[var(--nw-hover)]"
            style={{ color: viewMode === "list" ? "var(--nw-text)" : "var(--nw-muted)" }}
          >
            <List className="h-3 w-3" />
          </button>
          <button
            type="button"
            aria-label="Icon view"
            aria-pressed={viewMode === "icon"}
            onClick={() => setViewMode("icon")}
            className="flex h-5 w-5 cursor-pointer items-center justify-center rounded hover:bg-[var(--nw-hover)]"
            style={{
              backgroundColor: viewMode === "icon" ? "rgba(47,107,223,0.28)" : "transparent",
              color: viewMode === "icon" ? "#ffffff" : "var(--nw-muted)",
            }}
          >
            <LayoutGrid className="h-3 w-3" />
          </button>
          <button
            type="button"
            aria-label="Freeform view"
            aria-pressed={viewMode === "freeform"}
            onClick={() => setViewMode("freeform")}
            className="flex h-5 w-5 cursor-pointer items-center justify-center rounded hover:bg-[var(--nw-hover)]"
            style={{ color: viewMode === "freeform" ? "var(--nw-text)" : "var(--nw-muted)" }}
          >
            <Move className="h-3 w-3" />
          </button>
          <input
            type="range"
            aria-label="Thumbnail zoom"
            min={20}
            max={100}
            value={iconScale}
            onChange={(e) => setIconScale(Number(e.target.value))}
            className="nw-zoom-thumb ml-1.5 w-16 cursor-pointer"
          />
        </div>
        <div className="flex items-center gap-1">
          <button
            type="button"
            aria-label="Sort items"
            className="flex h-5 w-5 cursor-pointer items-center justify-center rounded hover:bg-[var(--nw-hover)]"
          >
            <ArrowUpDown className="h-3 w-3" />
          </button>
          <button
            type="button"
            aria-label="Filter items"
            className="flex h-5 w-5 cursor-pointer items-center justify-center rounded hover:bg-[var(--nw-hover)]"
          >
            <Filter className="h-3 w-3" />
          </button>
          <button
            type="button"
            aria-label="New bin"
            className="flex h-5 w-5 cursor-pointer items-center justify-center rounded hover:bg-[var(--nw-hover)]"
          >
            <FolderPlus className="h-3 w-3" />
          </button>
          <button
            type="button"
            aria-label="Delete item"
            className="flex h-5 w-5 cursor-pointer items-center justify-center rounded hover:bg-[var(--nw-hover)]"
          >
            <Trash2 className="h-3 w-3" />
          </button>
        </div>
      </div>
    </section>
  );
}
