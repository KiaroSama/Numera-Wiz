"use client";

import React, { useState } from "react";
import { X } from "lucide-react";
import { useStudio } from "@/lib/store";
import { ACCENT_SWATCHES, PALETTES } from "@/lib/themes";
import type { SurfaceBackend } from "@/lib/types";

type PrefSection = "appearance" | "gpu" | "ffmpeg" | "storage" | "guides";

export function PreferencesModal() {
  const s = useStudio();
  const [section, setSection] = useState<PrefSection>("appearance");

  return (
    <div
      role="dialog"
      aria-modal="true"
      aria-label="Preferences"
      className="fixed inset-0 z-50 flex items-center justify-center bg-black/60 p-4"
    >
      <div
        className="flex h-[560px] w-full max-w-[780px] flex-col overflow-hidden rounded-lg border shadow-2xl"
        style={{
          backgroundColor: "var(--nw-surface-1)",
          borderColor: "var(--nw-border)",
          color: "var(--nw-text)",
        }}
      >
        <div
          className="flex h-11 shrink-0 items-center justify-between border-b px-4"
          style={{ borderColor: "var(--nw-border)" }}
        >
          <h2 className="text-[15px] font-semibold">Preferences</h2>
          <button
            type="button"
            aria-label="Close Preferences"
            onClick={() => s.setDialog(null)}
            className="flex h-7 w-7 cursor-pointer items-center justify-center rounded hover:bg-[var(--nw-hover)]"
          >
            <X className="h-4 w-4" />
          </button>
        </div>

        <div className="flex min-h-0 flex-1">
          <nav
            aria-label="Preferences sections"
            className="flex w-[180px] shrink-0 flex-col gap-0.5 border-r p-2 text-[13px]"
            style={{ backgroundColor: "var(--nw-surface-2)", borderColor: "var(--nw-border)" }}
          >
            {(
              [
                ["appearance", "Appearance"],
                ["gpu", "GPU & Surface"],
                ["ffmpeg", "External FFmpeg"],
                ["storage", "Cache & Temp"],
                ["guides", "Guides & Behavior"],
              ] as Array<[PrefSection, string]>
            ).map(([id, label]) => (
              <button
                key={id}
                type="button"
                onClick={() => setSection(id)}
                className="cursor-pointer rounded px-3 py-1.5 text-left hover:bg-[var(--nw-hover)]"
                style={{
                  backgroundColor: section === id ? "var(--nw-accent)" : "transparent",
                  color: section === id ? "#ffffff" : "var(--nw-text)",
                }}
              >
                {label}
              </button>
            ))}
          </nav>

          <div className="min-h-0 flex-1 space-y-4 overflow-y-auto p-5 text-[13px]">
            {section === "appearance" ? (
              <>
                <div>
                  <div className="mb-1.5 font-medium">Workspace Palette ({PALETTES.length})</div>
                  <div className="grid grid-cols-3 gap-1.5">
                    {PALETTES.map((opt) => (
                      <button
                        key={opt.id}
                        type="button"
                        onClick={() => s.updatePrefs({ palette: opt.id }, true)}
                        className="flex cursor-pointer items-center gap-2 rounded border px-2 py-1.5 text-[12px] hover:bg-[var(--nw-hover)]"
                        style={{
                          borderColor:
                            s.prefs.palette === opt.id ? "var(--nw-accent)" : "var(--nw-border)",
                          backgroundColor: "var(--nw-surface-2)",
                        }}
                      >
                        <span
                          className="h-3.5 w-3.5 shrink-0 rounded-sm border border-black/20"
                          style={{ backgroundColor: opt.panel }}
                        />
                        <span className="truncate">{opt.name}</span>
                      </button>
                    ))}
                  </div>
                </div>

                {s.prefs.palette === "custom" ? (
                  <div
                    className="grid grid-cols-2 gap-3 rounded border p-3"
                    style={{ borderColor: "var(--nw-border)" }}
                  >
                    {(
                      [
                        ["customBgHex", "Canvas Hex"],
                        ["customPanelHex", "Panel Hex"],
                        ["customTextHex", "Text Hex"],
                        ["customBorderHex", "Border Hex"],
                      ] as const
                    ).map(([field, label]) => (
                      <label
                        key={field}
                        className="flex items-center justify-between gap-2 text-[12px]"
                      >
                        <span>{label}</span>
                        <input
                          type="color"
                          value={s.prefs[field]}
                          onChange={(e) => s.updatePrefs({ [field]: e.target.value })}
                          className="h-6 w-10 cursor-pointer rounded border"
                          style={{ borderColor: "var(--nw-border)" }}
                        />
                      </label>
                    ))}
                  </div>
                ) : null}

                <div>
                  <div className="mb-1.5 font-medium">Accent Color</div>
                  <div className="flex flex-wrap items-center gap-2">
                    {ACCENT_SWATCHES.map((hex) => (
                      <button
                        key={hex}
                        type="button"
                        aria-label={`Accent ${hex}`}
                        onClick={() => s.updatePrefs({ accentHex: hex })}
                        className="h-6 w-6 cursor-pointer rounded-full border-2"
                        style={{
                          backgroundColor: hex,
                          borderColor: s.prefs.accentHex === hex ? "#ffffff" : "transparent",
                        }}
                      />
                    ))}
                    <input
                      type="color"
                      aria-label="Custom accent color"
                      value={s.prefs.accentHex}
                      onChange={(e) => s.updatePrefs({ accentHex: e.target.value })}
                      className="h-6 w-10 cursor-pointer rounded border"
                      style={{ borderColor: "var(--nw-border)" }}
                    />
                  </div>
                </div>

                <label className="block space-y-1">
                  <div className="flex justify-between">
                    <span>Workspace Brightness</span>
                    <span className="font-mono">
                      {s.prefs.brightness >= 0 ? "+" : ""}
                      {Math.round(s.prefs.brightness * 100)}%
                    </span>
                  </div>
                  <input
                    type="range"
                    min={-0.25}
                    max={0.25}
                    step={0.05}
                    value={s.prefs.brightness}
                    onChange={(e) => s.updatePrefs({ brightness: Number(e.target.value) })}
                    className="w-full cursor-pointer accent-[var(--nw-accent)]"
                  />
                </label>

                <label className="block space-y-1">
                  <div className="flex justify-between">
                    <span>Base Font Size</span>
                    <span className="font-mono">{s.prefs.fontSize} px</span>
                  </div>
                  <input
                    type="range"
                    min={12}
                    max={18}
                    step={1}
                    value={s.prefs.fontSize}
                    onChange={(e) => s.updatePrefs({ fontSize: Number(e.target.value) })}
                    className="w-full cursor-pointer accent-[var(--nw-accent)]"
                  />
                </label>

                <label className="flex cursor-pointer items-center gap-2">
                  <input
                    type="checkbox"
                    checked={s.prefs.reducedMotion}
                    onChange={(e) => s.updatePrefs({ reducedMotion: e.target.checked })}
                    className="cursor-pointer accent-[var(--nw-accent)]"
                  />
                  Reduce motion and disable transitions
                </label>
              </>
            ) : null}

            {section === "gpu" ? (
              <div className="space-y-3">
                <p className="text-[12px]" style={{ color: "var(--nw-muted)" }}>
                  Choose the native `wgpu` surface backend used for the Program Monitor. DX12 is the
                  Windows default for hardware swapchain presentation and NVIDIA Overlay detection.
                </p>
                <div className="grid grid-cols-2 gap-2">
                  {(
                    [
                      ["dx12", "DirectX 12 (Windows default)"],
                      ["vulkan", "Vulkan"],
                      ["auto", "Auto (platform default)"],
                      ["gl", "OpenGL fallback"],
                    ] as Array<[SurfaceBackend, string]>
                  ).map(([id, label]) => (
                    <button
                      key={id}
                      type="button"
                      onClick={() => {
                        void s.switchGpuBackend(id);
                      }}
                      className="cursor-pointer rounded border px-3 py-2 text-left text-[12px] hover:bg-[var(--nw-hover)]"
                      style={{
                        borderColor:
                          s.prefs.gpuBackend === id ? "var(--nw-accent)" : "var(--nw-border)",
                        backgroundColor: "var(--nw-surface-2)",
                      }}
                    >
                      {label}
                    </button>
                  ))}
                </div>
                <div
                  className="rounded border p-3 font-mono text-[11px]"
                  style={{ borderColor: "var(--nw-border)", backgroundColor: "var(--nw-canvas)" }}
                >
                  <div>Active: {s.gpuStatus.active_backend}</div>
                  <div>Adapter: {s.gpuStatus.active_adapter}</div>
                  <div>
                    Native surface active:{" "}
                    {s.gpuStatus.active ? "yes" : "browser/Canvas2D fallback"}
                  </div>
                </div>
              </div>
            ) : null}

            {section === "ffmpeg" ? (
              <div className="space-y-3">
                <p className="text-[12px]" style={{ color: "var(--nw-muted)" }}>
                  Leave blank to auto-detect FFmpeg on your system, or enter custom executable
                  paths.
                </p>
                <label className="block space-y-1">
                  <span>FFmpeg Path</span>
                  <input
                    type="text"
                    value={s.prefs.ffmpegPath}
                    onChange={(e) => s.updatePrefs({ ffmpegPath: e.target.value })}
                    placeholder={s.ffmpegStatus.ffmpeg ?? "ffmpeg.exe"}
                    className="h-8 w-full rounded border px-2.5 font-mono text-[12px] outline-none"
                    style={{
                      backgroundColor: "var(--nw-canvas)",
                      borderColor: "var(--nw-border)",
                      color: "var(--nw-text)",
                    }}
                  />
                </label>
                <label className="block space-y-1">
                  <span>FFprobe Path</span>
                  <input
                    type="text"
                    value={s.prefs.ffprobePath}
                    onChange={(e) => s.updatePrefs({ ffprobePath: e.target.value })}
                    placeholder={s.ffmpegStatus.ffprobe ?? "ffprobe.exe"}
                    className="h-8 w-full rounded border px-2.5 font-mono text-[12px] outline-none"
                    style={{
                      backgroundColor: "var(--nw-canvas)",
                      borderColor: "var(--nw-border)",
                      color: "var(--nw-text)",
                    }}
                  />
                </label>
                <button
                  type="button"
                  onClick={() => {
                    void s.refreshFfmpegStatus();
                  }}
                  className="cursor-pointer rounded px-3 py-1.5 text-[12px] text-white"
                  style={{ backgroundColor: "var(--nw-accent)" }}
                >
                  Re-check FFmpeg
                </button>
              </div>
            ) : null}

            {section === "storage" ? (
              <div className="space-y-3">
                <p className="text-[12px]" style={{ color: "var(--nw-muted)" }}>
                  Redirect media caches and temporary render files off your system drive.
                </p>
                <label className="block space-y-1">
                  <span>Media Cache Directory</span>
                  <input
                    type="text"
                    value={s.prefs.cacheDir}
                    onChange={(e) => s.updatePrefs({ cacheDir: e.target.value })}
                    placeholder="G:\NumeraWizCache"
                    className="h-8 w-full rounded border px-2.5 font-mono text-[12px] outline-none"
                    style={{
                      backgroundColor: "var(--nw-canvas)",
                      borderColor: "var(--nw-border)",
                      color: "var(--nw-text)",
                    }}
                  />
                </label>
                <label className="block space-y-1">
                  <span>Temporary Render Directory</span>
                  <input
                    type="text"
                    value={s.prefs.tempDir}
                    onChange={(e) => s.updatePrefs({ tempDir: e.target.value })}
                    placeholder="G:\NumeraWizTemp"
                    className="h-8 w-full rounded border px-2.5 font-mono text-[12px] outline-none"
                    style={{
                      backgroundColor: "var(--nw-canvas)",
                      borderColor: "var(--nw-border)",
                      color: "var(--nw-text)",
                    }}
                  />
                </label>
              </div>
            ) : null}

            {section === "guides" ? (
              <div className="space-y-2.5">
                <label className="flex cursor-pointer items-center gap-2">
                  <input
                    type="checkbox"
                    checked={s.prefs.showRulers}
                    onChange={(e) => s.updatePrefs({ showRulers: e.target.checked })}
                    className="cursor-pointer accent-[var(--nw-accent)]"
                  />
                  Show Rulers on Program Monitor
                </label>
                <label className="flex cursor-pointer items-center gap-2">
                  <input
                    type="checkbox"
                    checked={s.prefs.showGuides}
                    onChange={(e) => s.updatePrefs({ showGuides: e.target.checked })}
                    className="cursor-pointer accent-[var(--nw-accent)]"
                  />
                  Show Guides
                </label>
                <label className="flex cursor-pointer items-center gap-2">
                  <input
                    type="checkbox"
                    checked={s.prefs.snapToGuides}
                    onChange={(e) => s.updatePrefs({ snapToGuides: e.target.checked })}
                    className="cursor-pointer accent-[var(--nw-accent)]"
                  />
                  Snap to Guides
                </label>
                <label className="flex cursor-pointer items-center gap-2">
                  <input
                    type="checkbox"
                    checked={s.prefs.safeMargins}
                    onChange={(e) => s.updatePrefs({ safeMargins: e.target.checked })}
                    className="cursor-pointer accent-[var(--nw-accent)]"
                  />
                  Show Safe Margins
                </label>
                <label className="flex cursor-pointer items-center gap-2">
                  <input
                    type="checkbox"
                    checked={s.prefs.confirmUnsavedExit}
                    onChange={(e) => s.updatePrefs({ confirmUnsavedExit: e.target.checked })}
                    className="cursor-pointer accent-[var(--nw-accent)]"
                  />
                  Ask before closing with unsaved changes
                </label>
              </div>
            ) : null}
          </div>
        </div>

        <div
          className="flex shrink-0 justify-end gap-2 border-t px-4 py-2.5"
          style={{ borderColor: "var(--nw-border)" }}
        >
          <button
            type="button"
            onClick={() => s.setDialog(null)}
            className="cursor-pointer rounded px-4 py-1.5 text-[13px] font-medium text-white"
            style={{ backgroundColor: "var(--nw-accent)" }}
          >
            Done
          </button>
        </div>
      </div>
    </div>
  );
}
