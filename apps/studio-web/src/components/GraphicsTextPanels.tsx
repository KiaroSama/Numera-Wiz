"use client";

import React, { useState } from "react";
import { Plus, Trash2 } from "lucide-react";
import { formatTimecode } from "@/lib/presets";
import { useStudio } from "@/lib/store";

export function EssentialGraphicsPanel() {
  const s = useStudio();
  const selected = s.layers.find((l) => l.id === s.selectedLayerId) ?? null;

  return (
    <div className="space-y-3 text-[12px]">
      <div className="flex flex-wrap items-center gap-1">
        {(["text", "rectangle", "ellipse", "polygon"] as const).map((kind) => (
          <button
            key={kind}
            type="button"
            onClick={() => s.addLayer(kind)}
            className="flex cursor-pointer items-center gap-1 rounded border px-2 py-1 text-[11px] capitalize hover:bg-[var(--nw-hover)]"
            style={{
              backgroundColor: "var(--nw-surface-2)",
              borderColor: "var(--nw-border)",
              color: "var(--nw-text)",
            }}
          >
            <Plus className="h-3 w-3" />
            {kind}
          </button>
        ))}
      </div>

      {s.layers.length === 0 ? (
        <p className="text-[11px]" style={{ color: "var(--nw-muted)" }}>
          No graphics layers yet. Add a text or shape layer above.
        </p>
      ) : (
        <ul className="space-y-1">
          {s.layers.map((layer) => {
            const active = s.selectedLayerId === layer.id;
            return (
              <li
                key={layer.id}
                className="flex items-center justify-between gap-2 rounded border px-2 py-1"
                style={{
                  borderColor: active ? "var(--nw-accent)" : "var(--nw-border)",
                  backgroundColor: active ? "var(--nw-hover)" : "var(--nw-surface-2)",
                }}
              >
                {/* Sequential layer name (e.g. "Text 1") closes V170-UI-LAYER-ID-001 */}
                <button
                  type="button"
                  onClick={() => s.setSelectedLayerId(layer.id)}
                  className="flex-1 cursor-pointer truncate text-left font-medium"
                  style={{ color: "var(--nw-text)" }}
                >
                  {layer.name}
                </button>
                <label className="flex cursor-pointer items-center gap-1 text-[10px]">
                  <input
                    type="checkbox"
                    checked={layer.visible}
                    onChange={(e) => s.updateLayer(layer.id, { visible: e.target.checked })}
                    className="cursor-pointer accent-[var(--nw-accent)]"
                  />
                  Show
                </label>
                <button
                  type="button"
                  aria-label={`Delete ${layer.name}`}
                  onClick={() => s.removeLayer(layer.id)}
                  className="cursor-pointer rounded p-0.5 hover:bg-red-500/20"
                  style={{ color: "#ef4444" }}
                >
                  <Trash2 className="h-3.5 w-3.5" />
                </button>
              </li>
            );
          })}
        </ul>
      )}

      {selected ? (
        <div
          className="space-y-2 rounded border p-2"
          style={{ borderColor: "var(--nw-border)", backgroundColor: "var(--nw-surface-2)" }}
        >
          <div className="text-[11px] font-medium" style={{ color: "var(--nw-text)" }}>
            Edit {selected.name}
          </div>
          {selected.kind === "text" ? (
            <label className="block space-y-1">
              <span className="text-[11px]" style={{ color: "var(--nw-muted)" }}>
                Text
              </span>
              <input
                type="text"
                value={selected.text}
                onChange={(e) => s.updateLayer(selected.id, { text: e.target.value })}
                className="h-7 w-full rounded border px-2 text-[12px] outline-none"
                style={{
                  backgroundColor: "var(--nw-canvas)",
                  borderColor: "var(--nw-border)",
                  color: "var(--nw-text)",
                }}
              />
            </label>
          ) : null}

          <label className="flex items-center justify-between gap-2 text-[11px]">
            <span style={{ color: "var(--nw-muted)" }}>Size</span>
            <input
              type="range"
              min={16}
              max={200}
              value={selected.size}
              onChange={(e) => s.updateLayer(selected.id, { size: Number(e.target.value) })}
              className="h-1 flex-1 cursor-pointer accent-[var(--nw-accent)]"
            />
            <span className="w-8 text-right font-mono">{selected.size}</span>
          </label>

          <label className="flex items-center justify-between gap-2 text-[11px]">
            <span style={{ color: "var(--nw-muted)" }}>Color</span>
            <input
              type="color"
              value={selected.color}
              onChange={(e) => s.updateLayer(selected.id, { color: e.target.value })}
              className="h-6 w-10 cursor-pointer rounded border"
              style={{ borderColor: "var(--nw-border)" }}
            />
          </label>
        </div>
      ) : null}
    </div>
  );
}

export function CaptionsTextPanel() {
  const s = useStudio();
  const [exportedPreview, setExportedPreview] = useState<string | null>(null);

  return (
    <div className="space-y-2.5 text-[12px]">
      <div className="flex flex-wrap items-center gap-1.5">
        <button
          type="button"
          onClick={s.addCaptionAtPlayhead}
          className="cursor-pointer rounded px-2 py-1 text-[11px] text-white"
          style={{ backgroundColor: "var(--nw-accent)" }}
        >
          Add Caption
        </button>
        <button
          type="button"
          onClick={s.captionsFromTranscript}
          className="cursor-pointer rounded border px-2 py-1 text-[11px] hover:bg-[var(--nw-hover)]"
          style={{ borderColor: "var(--nw-border)", color: "var(--nw-text)" }}
        >
          From Transcript
        </button>
        <label className="ml-auto flex cursor-pointer items-center gap-1 text-[11px]">
          <input
            type="checkbox"
            checked={s.showCaptions}
            onChange={(e) => s.setShowCaptions(e.target.checked)}
            className="cursor-pointer accent-[var(--nw-accent)]"
          />
          Visible
        </label>
      </div>

      {/* Full-width stacked caption cards close V170-UI-CAP-WIDTH-001 */}
      <div className="space-y-2">
        {s.captions.length === 0 ? (
          <p className="text-[11px]" style={{ color: "var(--nw-muted)" }}>
            No captions yet. Add one at the playhead or generate them from the transcript.
          </p>
        ) : (
          s.captions.map((cap) => (
            <div
              key={cap.id}
              className="space-y-1.5 rounded border p-2"
              style={{
                borderColor: "var(--nw-border)",
                backgroundColor: "var(--nw-surface-2)",
              }}
            >
              <div className="flex items-center justify-between text-[10px]">
                <button
                  type="button"
                  onClick={() => s.setPlayheadFrame(cap.startFrame)}
                  className="cursor-pointer font-mono hover:underline"
                  style={{ color: "var(--nw-accent)" }}
                >
                  {formatTimecode(cap.startFrame)} → {formatTimecode(cap.endFrame)}
                </button>
                <button
                  type="button"
                  aria-label="Delete caption"
                  onClick={() => s.removeCaption(cap.id)}
                  className="cursor-pointer text-[#ef4444] hover:underline"
                >
                  Remove
                </button>
              </div>
              <textarea
                rows={2}
                aria-label={`Caption text at ${formatTimecode(cap.startFrame)}`}
                value={cap.text}
                onChange={(e) => s.updateCaption(cap.id, e.target.value)}
                className="w-full resize-y rounded border px-2 py-1 text-[12px] outline-none"
                style={{
                  backgroundColor: "var(--nw-canvas)",
                  borderColor: "var(--nw-border)",
                  color: "var(--nw-text)",
                }}
              />
            </div>
          ))
        )}
      </div>

      {s.captions.length > 0 ? (
        <div className="flex items-center gap-1.5 pt-1">
          <button
            type="button"
            onClick={() => setExportedPreview(s.exportCaptions("srt"))}
            className="cursor-pointer rounded border px-2 py-0.5 text-[11px] hover:bg-[var(--nw-hover)]"
            style={{ borderColor: "var(--nw-border)" }}
          >
            Preview SRT
          </button>
          <button
            type="button"
            onClick={() => setExportedPreview(s.exportCaptions("vtt"))}
            className="cursor-pointer rounded border px-2 py-0.5 text-[11px] hover:bg-[var(--nw-hover)]"
            style={{ borderColor: "var(--nw-border)" }}
          >
            Preview VTT
          </button>
        </div>
      ) : null}

      {exportedPreview ? (
        <pre
          className="max-h-36 overflow-auto rounded border p-2 font-mono text-[10px]"
          style={{
            backgroundColor: "var(--nw-canvas)",
            borderColor: "var(--nw-border)",
            color: "var(--nw-muted)",
          }}
        >
          {exportedPreview}
        </pre>
      ) : null}
    </div>
  );
}
