"use client";

import React, { useState } from "react";
import { RefreshCw } from "lucide-react";
import { validateFfmpegPath } from "@/lib/ipc";
import { SUPPORTED_IMPORT_FORMATS } from "@/lib/presets";
import { useStudio } from "@/lib/store";
import type { ImportToolTab } from "@/lib/types";

const TABS: Array<{ id: ImportToolTab; label: string }> = [
  { id: "cleanup", label: "Cleanup" },
  { id: "quick_tools", label: "Quick Tools" },
  { id: "probe", label: "Probe GPUs" },
  { id: "cut_join", label: "Cut & Join" },
  { id: "audio", label: "Audio" },
  { id: "encode", label: "Encode" },
  { id: "subtitles", label: "Subtitles" },
  { id: "engine", label: "Engine" },
];

export function ImportWorkbench() {
  const s = useStudio();
  const [sourcePath, setSourcePath] = useState("");
  const [customFfmpeg, setCustomFfmpeg] = useState(s.prefs.ffmpegPath);

  return (
    <main
      aria-label="Import workbench"
      className="flex min-h-0 flex-1 flex-col overflow-hidden"
      style={{ backgroundColor: "var(--nw-canvas)", color: "var(--nw-text)" }}
    >
      <div
        role="tablist"
        aria-label="Import tool tabs"
        className="flex shrink-0 items-center gap-1 overflow-x-auto border-b px-4 py-1.5"
        style={{ backgroundColor: "var(--nw-surface-1)", borderColor: "var(--nw-border)" }}
      >
        {TABS.map((t) => {
          const active = s.importTab === t.id;
          return (
            <button
              key={t.id}
              type="button"
              role="tab"
              aria-selected={active}
              onClick={() => s.setImportTab(t.id)}
              className="shrink-0 cursor-pointer rounded px-3 py-1 text-[12px] font-medium hover:bg-[var(--nw-hover)]"
              style={{
                backgroundColor: active ? "var(--nw-accent)" : "transparent",
                color: active ? "#ffffff" : "var(--nw-muted)",
              }}
            >
              {t.label}
            </button>
          );
        })}
      </div>

      <div className="min-h-0 flex-1 overflow-y-auto p-6">
        <div className="mx-auto max-w-[920px] space-y-6">
          <div
            className="rounded-lg border p-5"
            style={{ backgroundColor: "var(--nw-surface-1)", borderColor: "var(--nw-border)" }}
          >
            <h1 className="mb-1 text-[18px] font-semibold">Import &amp; media workbench</h1>
            <p className="mb-4 text-[13px]" style={{ color: "var(--nw-muted)" }}>
              Bring in footage, probe hardware encoders, or run direct FFmpeg 9.1 utilities without
              leaving Numera Wiz.
            </p>

            <label className="block space-y-1.5">
              <span className="text-[12px] font-medium">Media File or Folder Path</span>
              <div className="flex gap-2">
                <input
                  type="text"
                  value={sourcePath}
                  onChange={(e) => setSourcePath(e.target.value)}
                  placeholder="G:\Media\clip.mp4"
                  className="h-8 flex-1 rounded border px-3 text-[13px] outline-none"
                  style={{
                    backgroundColor: "var(--nw-canvas)",
                    borderColor: "var(--nw-border)",
                    color: "var(--nw-text)",
                  }}
                />
                <button
                  type="button"
                  onClick={() => {
                    s.setStatus(
                      sourcePath ? `Queued import: ${sourcePath}` : "Enter a media path first",
                    );
                    if (sourcePath) {
                      s.setMode("edit");
                    }
                  }}
                  className="cursor-pointer rounded px-4 text-[13px] font-medium text-white"
                  style={{ backgroundColor: "var(--nw-accent)" }}
                >
                  Open in Edit
                </button>
              </div>
            </label>
          </div>

          {s.importTab === "probe" ? (
            <div
              className="space-y-3 rounded-lg border p-5"
              style={{ backgroundColor: "var(--nw-surface-1)", borderColor: "var(--nw-border)" }}
            >
              <div className="flex items-center justify-between">
                <h2 className="text-[15px] font-semibold">GPU surface &amp; encoder probe</h2>
                <button
                  type="button"
                  onClick={() => {
                    void s.switchGpuBackend(s.prefs.gpuBackend);
                  }}
                  className="flex cursor-pointer items-center gap-1.5 rounded border px-2.5 py-1 text-[12px] hover:bg-[var(--nw-hover)]"
                  style={{ borderColor: "var(--nw-border)" }}
                >
                  <RefreshCw className="h-3.5 w-3.5" />
                  Refresh Probe
                </button>
              </div>
              <dl className="grid grid-cols-1 gap-2 font-mono text-[12px] sm:grid-cols-2">
                <div className="rounded border p-2.5" style={{ borderColor: "var(--nw-border)" }}>
                  <dt className="text-[11px]" style={{ color: "var(--nw-muted)" }}>
                    Active Backend
                  </dt>
                  <dd className="font-semibold">{s.gpuStatus.active_backend}</dd>
                </div>
                <div className="rounded border p-2.5" style={{ borderColor: "var(--nw-border)" }}>
                  <dt className="text-[11px]" style={{ color: "var(--nw-muted)" }}>
                    Adapter
                  </dt>
                  <dd className="truncate font-semibold">{s.gpuStatus.active_adapter}</dd>
                </div>
              </dl>
            </div>
          ) : null}

          <div
            className="space-y-3 rounded-lg border p-5"
            style={{ backgroundColor: "var(--nw-surface-1)", borderColor: "var(--nw-border)" }}
          >
            <div className="flex items-center justify-between">
              <h2 className="text-[15px] font-semibold">External FFmpeg configuration</h2>
              <span
                className="rounded px-2 py-0.5 font-mono text-[11px]"
                style={{
                  backgroundColor: s.ffmpegStatus.available ? "#14532d" : "#7f1d1d",
                  color: "#ffffff",
                }}
              >
                {s.ffmpegStatus.available ? "Detected" : "Not Found"}
              </span>
            </div>
            <p className="text-[12px]" style={{ color: "var(--nw-muted)" }}>
              Numera Wiz never bundles FFmpeg. It uses your installed copy or a custom path below.
            </p>
            <div className="flex gap-2">
              <input
                type="text"
                value={customFfmpeg}
                onChange={(e) => setCustomFfmpeg(e.target.value)}
                placeholder={s.ffmpegStatus.ffmpeg ?? "Path to ffmpeg.exe"}
                className="h-8 flex-1 rounded border px-3 font-mono text-[12px] outline-none"
                style={{
                  backgroundColor: "var(--nw-canvas)",
                  borderColor: "var(--nw-border)",
                  color: "var(--nw-text)",
                }}
              />
              <button
                type="button"
                onClick={() => {
                  s.updatePrefs({ ffmpegPath: customFfmpeg });
                  void validateFfmpegPath(customFfmpeg, s.prefs.ffprobePath).then((res) => {
                    s.setStatus(
                      res.available
                        ? `FFmpeg verified: ${res.version ?? res.ffmpeg ?? "ready"}`
                        : "Custom FFmpeg path could not be validated",
                    );
                    void s.refreshFfmpegStatus();
                  });
                }}
                className="cursor-pointer rounded border px-3 text-[12px] hover:bg-[var(--nw-hover)]"
                style={{ borderColor: "var(--nw-border)" }}
              >
                Validate Path
              </button>
            </div>
          </div>

          <div
            className="rounded-lg border p-5"
            style={{ backgroundColor: "var(--nw-surface-1)", borderColor: "var(--nw-border)" }}
          >
            <h2 className="mb-2 text-[14px] font-semibold">
              Supported Import Formats ({SUPPORTED_IMPORT_FORMATS.length}+)
            </h2>
            <div className="flex flex-wrap gap-1.5">
              {SUPPORTED_IMPORT_FORMATS.map((ext) => (
                <span
                  key={ext}
                  className="rounded border px-2 py-0.5 font-mono text-[11px] uppercase"
                  style={{
                    backgroundColor: "var(--nw-surface-2)",
                    borderColor: "var(--nw-border)",
                    color: "var(--nw-muted)",
                  }}
                >
                  {ext}
                </span>
              ))}
            </div>
          </div>
        </div>
      </div>
    </main>
  );
}
