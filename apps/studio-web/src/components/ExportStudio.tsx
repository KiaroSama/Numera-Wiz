"use client";

import React, { useState } from "react";
import { studioCommand } from "@/lib/ipc";
import { EXPORT_PRESETS } from "@/lib/presets";
import { useStudio } from "@/lib/store";

export function ExportStudio() {
  const s = useStudio();
  const [subTab, setSubTab] = useState<"presets" | "advanced">("presets");
  const [fileName, setFileName] = useState("Main Edit");
  const [location, setLocation] = useState("./exports");
  const [presetName, setPresetName] = useState(
    EXPORT_PRESETS[0]?.name ?? "Match Source – Adaptive High Bitrate",
  );
  const [useHwEncoder, setUseHwEncoder] = useState(true);
  const [useGpuComposite, setUseGpuComposite] = useState(true);
  const [exportAudio, setExportAudio] = useState(true);
  const [exportPending, setExportPending] = useState(false);
  const [exportError, setExportError] = useState<string | null>(null);

  const selectedPreset = EXPORT_PRESETS.find((p) => p.name === presetName) ?? EXPORT_PRESETS[0];

  return (
    <main
      aria-label="Export studio"
      className="flex min-h-0 flex-1 overflow-hidden"
      style={{ backgroundColor: "var(--nw-canvas)", color: "var(--nw-text)" }}
    >
      {/* Left Destinations & Queue */}
      <aside
        className="flex w-[240px] shrink-0 flex-col border-r p-3 text-[12px]"
        style={{ backgroundColor: "var(--nw-surface-1)", borderColor: "var(--nw-border)" }}
      >
        <div className="mb-2 flex gap-1">
          <button
            type="button"
            onClick={() => setSubTab("presets")}
            className="flex-1 cursor-pointer rounded px-2 py-1 text-[11px] font-medium"
            style={{
              backgroundColor: subTab === "presets" ? "var(--nw-accent)" : "var(--nw-surface-2)",
              color: subTab === "presets" ? "#ffffff" : "var(--nw-muted)",
            }}
          >
            Studio Presets
          </button>
          <button
            type="button"
            onClick={() => setSubTab("advanced")}
            className="flex-1 cursor-pointer rounded px-2 py-1 text-[11px] font-medium"
            style={{
              backgroundColor: subTab === "advanced" ? "var(--nw-accent)" : "var(--nw-surface-2)",
              color: subTab === "advanced" ? "#ffffff" : "var(--nw-muted)",
            }}
          >
            Advanced
          </button>
        </div>

        <div className="mt-2 font-semibold">Queue ({s.exportQueue.length})</div>
        <div className="mt-1.5 min-h-0 flex-1 space-y-1.5 overflow-y-auto">
          {s.exportQueue.length === 0 ? (
            <p className="text-[11px]" style={{ color: "var(--nw-muted)" }}>
              No queued exports yet. Use Send to Queue to stage renders.
            </p>
          ) : (
            s.exportQueue.map((item) => (
              <div
                key={item.id}
                className="rounded border p-2 text-[11px]"
                style={{ borderColor: "var(--nw-border)", backgroundColor: "var(--nw-surface-2)" }}
              >
                <div className="truncate font-medium">{item.fileName}</div>
                <div className="truncate text-[10px]" style={{ color: "var(--nw-muted)" }}>
                  {item.format} · {item.status}
                </div>
              </div>
            ))
          )}
        </div>
        {s.exportQueue.length > 0 ? (
          <button
            type="button"
            onClick={s.clearExportQueue}
            className="mt-2 cursor-pointer rounded border px-2 py-1 text-[11px] hover:bg-[var(--nw-hover)]"
            style={{ borderColor: "var(--nw-border)" }}
          >
            Clear Finished
          </button>
        ) : null}
      </aside>

      {/* Center max-w-[760px] form closes V170-UI-EXPORT-001 */}
      <div className="flex min-h-0 flex-1 justify-center overflow-y-auto p-6">
        <div className="w-full max-w-[760px] space-y-5">
          <div
            className="space-y-4 rounded-lg border p-5"
            style={{ backgroundColor: "var(--nw-surface-1)", borderColor: "var(--nw-border)" }}
          >
            <h1 className="text-[16px] font-semibold">
              {subTab === "presets" ? "Media File Export" : "Advanced FFmpeg Studio"}
            </h1>

            <div className="grid grid-cols-1 gap-3 sm:grid-cols-2">
              <label className="block space-y-1 text-[12px]">
                <span style={{ color: "var(--nw-muted)" }}>File Name</span>
                <input
                  type="text"
                  value={fileName}
                  onChange={(e) => setFileName(e.target.value)}
                  className="h-8 w-full rounded border px-2.5 text-[13px] outline-none"
                  style={{
                    backgroundColor: "var(--nw-canvas)",
                    borderColor: "var(--nw-border)",
                    color: "var(--nw-text)",
                  }}
                />
              </label>

              <label className="block space-y-1 text-[12px]">
                <span style={{ color: "var(--nw-muted)" }}>Location</span>
                <input
                  type="text"
                  value={location}
                  onChange={(e) => setLocation(e.target.value)}
                  className="h-8 w-full rounded border px-2.5 font-mono text-[12px] outline-none"
                  style={{
                    backgroundColor: "var(--nw-canvas)",
                    borderColor: "var(--nw-border)",
                    color: "var(--nw-text)",
                  }}
                />
              </label>
            </div>

            <label className="block space-y-1 text-[12px]">
              <span style={{ color: "var(--nw-muted)" }}>
                Preset ({EXPORT_PRESETS.length} available)
              </span>
              <select
                value={presetName}
                onChange={(e) => setPresetName(e.target.value)}
                className="h-8 w-full cursor-pointer rounded border px-2.5 text-[13px] outline-none"
                style={{
                  backgroundColor: "var(--nw-canvas)",
                  borderColor: "var(--nw-border)",
                  color: "var(--nw-text)",
                }}
              >
                {EXPORT_PRESETS.map((p) => (
                  <option key={p.name} value={p.name}>
                    {p.name} ({p.format})
                  </option>
                ))}
              </select>
            </label>

            <div
              className="space-y-2 border-t pt-3 text-[12px]"
              style={{ borderColor: "var(--nw-border)" }}
            >
              <label className="flex cursor-pointer items-center gap-2">
                <input
                  type="checkbox"
                  checked={useHwEncoder}
                  onChange={(e) => setUseHwEncoder(e.target.checked)}
                  className="cursor-pointer accent-[var(--nw-accent)]"
                />
                Use hardware encoder when available (NVENC / QSV / AMF / VideoToolbox)
              </label>
              <label className="flex cursor-pointer items-center gap-2">
                <input
                  type="checkbox"
                  checked={useGpuComposite}
                  onChange={(e) => setUseGpuComposite(e.target.checked)}
                  className="cursor-pointer accent-[var(--nw-accent)]"
                />
                Composite effects on the GPU when available
              </label>
              <label className="flex cursor-pointer items-center gap-2">
                <input
                  type="checkbox"
                  checked={exportAudio}
                  onChange={(e) => setExportAudio(e.target.checked)}
                  className="cursor-pointer accent-[var(--nw-accent)]"
                />
                Export audio (48 kHz · stereo)
              </label>
            </div>
          </div>

          <div
            className="flex flex-wrap items-center justify-between gap-4 rounded-lg border p-4 text-[12px]"
            style={{ backgroundColor: "var(--nw-surface-1)", borderColor: "var(--nw-border)" }}
          >
            <div>
              <div className="font-medium">
                {location}/{fileName}.{selectedPreset?.format.toLowerCase() ?? "mp4"}
              </div>
              <div className="text-[11px]" style={{ color: "var(--nw-muted)" }}>
                1920×1080 · 23.976 fps · {selectedPreset?.format ?? "MP4"}
              </div>
            </div>
            <div className="flex gap-2">
              <button
                type="button"
                onClick={() =>
                  s.enqueueExport(fileName, presetName, selectedPreset?.format ?? "MP4", location)
                }
                className="cursor-pointer rounded border px-3 py-1.5 font-medium hover:bg-[var(--nw-hover)]"
                style={{ borderColor: "var(--nw-border)" }}
              >
                Send to Queue
              </button>
              <button
                type="button"
                disabled={exportPending}
                onClick={async () => {
                  setExportPending(true);
                  setExportError(null);
                  const accepted = await studioCommand("media.export", {
                    fileName,
                    presetName,
                    format: selectedPreset?.format ?? "MP4",
                    location,
                  });
                  setExportPending(false);
                  if (!accepted) {
                    setExportError(
                      "No export job was confirmed by the engine. Check the engine before retrying.",
                    );
                    s.setStatus(`Export unconfirmed: ${fileName}`);
                    return;
                  }
                  s.setStatus(`Export request accepted: ${fileName}`);
                }}
                className="cursor-pointer rounded px-4 py-1.5 font-medium text-white"
                style={{ backgroundColor: "var(--nw-accent)" }}
              >
                {exportPending ? "Requesting…" : "Export"}
              </button>
            </div>
          </div>
          {exportError ? <p role="alert">{exportError}</p> : null}
        </div>
      </div>
    </main>
  );
}
