"use client";

import React, { Suspense, lazy, useMemo, useState } from "react";
import { Copy, ExternalLink, X } from "lucide-react";
import { openExternalUrl, windowAction } from "@/lib/ipc";
import { DONATE_WALLETS } from "@/lib/presets";
import { SHORTCUTS } from "@/lib/shortcuts";
import { useStudio } from "@/lib/store";

const PreferencesModal = lazy(() =>
  import("./PreferencesModal").then((m) => ({ default: m.PreferencesModal })),
);

const REPO_URL = "https://github.com/KiaroSama/Numera-Wiz";

function ModalFrame({
  title,
  onClose,
  children,
  maxWidth = "max-w-[540px]",
}: {
  title: string;
  onClose: () => void;
  children: React.ReactNode;
  maxWidth?: string;
}) {
  return (
    <div
      role="dialog"
      aria-modal="true"
      aria-label={title}
      className="fixed inset-0 z-50 flex items-center justify-center bg-black/60 p-4"
    >
      <div
        className={`flex max-h-[85vh] w-full ${maxWidth} flex-col overflow-hidden rounded-lg border shadow-2xl`}
        style={{
          backgroundColor: "var(--nw-surface-1)",
          borderColor: "var(--nw-border)",
          color: "var(--nw-text)",
        }}
      >
        <div
          className="flex h-10 shrink-0 items-center justify-between border-b px-4"
          style={{ borderColor: "var(--nw-border)" }}
        >
          <h2 className="text-[14px] font-semibold">{title}</h2>
          <button
            type="button"
            aria-label={`Close ${title}`}
            onClick={onClose}
            className="flex h-6 w-6 cursor-pointer items-center justify-center rounded hover:bg-[var(--nw-hover)]"
          >
            <X className="h-4 w-4" />
          </button>
        </div>
        <div className="min-h-0 flex-1 overflow-y-auto p-4 text-[13px]">{children}</div>
      </div>
    </div>
  );
}

export function StudioDialogs() {
  const s = useStudio();
  const [query, setQuery] = useState("");
  const [copiedWallet, setCopiedWallet] = useState<string | null>(null);
  const [videoAdd, setVideoAdd] = useState(1);
  const [audioAdd, setAudioAdd] = useState(1);
  const [gainDb, setGainDb] = useState(0);
  const [speedPct, setSpeedPct] = useState(100);

  const paletteItems = useMemo(
    () => [
      { label: "Preferences", run: () => s.setDialog("preferences") },
      { label: "Keyboard Shortcuts", run: () => s.setDialog("shortcuts") },
      {
        label: "Toggle Light / Dark Theme",
        run: () => {
          s.toggleTheme();
          s.setDialog(null);
        },
      },
      {
        label: "Open Import Workbench",
        run: () => {
          s.setMode("import");
          s.setDialog(null);
        },
      },
      {
        label: "Open Export Studio",
        run: () => {
          s.setMode("export");
          s.setDialog(null);
        },
      },
      {
        label: "Add Edit at Playhead (Split)",
        run: () => {
          s.splitAtPlayhead();
          s.setDialog(null);
        },
      },
      {
        label: "Add Text Layer",
        run: () => {
          s.addLayer("text");
          s.setRightTopTab("graphics");
          s.setDialog(null);
        },
      },
      {
        label: "Open Video Scopes",
        run: () => {
          s.setMidTopTab("scopes");
          s.setDialog(null);
        },
      },
      {
        label: "Open Color Grading",
        run: () => {
          s.setRightTopTab("color");
          s.setDialog(null);
        },
      },
      {
        label: "Open Audio Clip Mixer",
        run: () => {
          s.setLeftTopTab("audio_mixer");
          s.setDialog(null);
        },
      },
      { label: "Donate to Numera Wiz", run: () => s.setDialog("donate") },
    ],
    [s],
  );

  if (!s.dialog) {
    return null;
  }
  if (s.dialog === "preferences") {
    return (
      <Suspense fallback={null}>
        <PreferencesModal />
      </Suspense>
    );
  }

  if (s.dialog === "donate") {
    return (
      <ModalFrame title="Support Numera Wiz" onClose={() => s.setDialog(null)}>
        <div className="space-y-4">
          <p className="text-[13px]">If this project helps you, donations are appreciated.</p>
          <div className="space-y-2">
            {DONATE_WALLETS.map((w) => (
              <div
                key={`${w.label}-${w.network}`}
                className="flex items-center justify-between gap-2 rounded border p-2.5"
                style={{ borderColor: "var(--nw-border)", backgroundColor: "var(--nw-surface-2)" }}
              >
                <div className="min-w-0">
                  <div className="text-[11px] font-semibold" style={{ color: "var(--nw-accent)" }}>
                    {w.label} · {w.network}
                  </div>
                  <div className="truncate font-mono text-[11px]">{w.address}</div>
                </div>
                <button
                  type="button"
                  onClick={() => {
                    void navigator.clipboard?.writeText(w.address);
                    setCopiedWallet(`${w.label}-${w.network}`);
                  }}
                  className="flex shrink-0 cursor-pointer items-center gap-1 rounded border px-2 py-1 text-[11px] hover:bg-[var(--nw-hover)]"
                  style={{ borderColor: "var(--nw-border)" }}
                >
                  <Copy className="h-3 w-3" />
                  {copiedWallet === `${w.label}-${w.network}` ? "Copied" : "Copy"}
                </button>
              </div>
            ))}
          </div>
          <button
            type="button"
            onClick={() => {
              void openExternalUrl(REPO_URL);
            }}
            className="flex cursor-pointer items-center gap-1.5 text-[12px] hover:underline"
            style={{ color: "var(--nw-accent)" }}
          >
            <ExternalLink className="h-3.5 w-3.5" />
            {REPO_URL}
          </button>
        </div>
      </ModalFrame>
    );
  }

  if (s.dialog === "shortcuts") {
    const filtered = SHORTCUTS.filter(
      (b) =>
        b.command.toLowerCase().includes(query.toLowerCase()) ||
        b.keyLabel.toLowerCase().includes(query.toLowerCase()),
    );
    return (
      <ModalFrame
        title="Keyboard Shortcuts"
        onClose={() => s.setDialog(null)}
        maxWidth="max-w-[680px]"
      >
        <div className="space-y-3">
          <p className="text-[12px]" style={{ color: "var(--nw-muted)" }}>
            Physical key codes (`event.code`) keep shortcuts working on both English and Persian
            keyboard layouts.
          </p>
          <input
            type="search"
            value={query}
            onChange={(e) => setQuery(e.target.value)}
            placeholder="Filter shortcuts…"
            className="h-8 w-full rounded border px-2.5 text-[12px] outline-none"
            style={{
              backgroundColor: "var(--nw-canvas)",
              borderColor: "var(--nw-border)",
              color: "var(--nw-text)",
            }}
          />
          <ul className="divide-y" style={{ borderColor: "var(--nw-border)" }}>
            {filtered.map((b) => (
              <li
                key={`${b.keyLabel}-${b.command}`}
                className="flex items-center justify-between py-1.5 text-[12px]"
              >
                <span>{b.command}</span>
                <kbd
                  className="rounded border px-2 py-0.5 font-mono text-[11px]"
                  style={{
                    backgroundColor: "var(--nw-surface-2)",
                    borderColor: "var(--nw-border)",
                  }}
                >
                  {b.keyLabel}
                </kbd>
              </li>
            ))}
          </ul>
        </div>
      </ModalFrame>
    );
  }

  if (s.dialog === "command_palette") {
    const matches = paletteItems.filter((item) =>
      item.label.toLowerCase().includes(query.toLowerCase()),
    );
    return (
      <ModalFrame title="Command Palette" onClose={() => s.setDialog(null)}>
        <div className="space-y-2">
          <input
            type="search"
            autoFocus
            value={query}
            onChange={(e) => setQuery(e.target.value)}
            placeholder="Search commands (e.g. Export)"
            className="h-8 w-full rounded border px-2.5 text-[13px] outline-none"
            style={{
              backgroundColor: "var(--nw-canvas)",
              borderColor: "var(--nw-border)",
              color: "var(--nw-text)",
            }}
          />
          <ul className="space-y-0.5">
            {matches.map((item) => (
              <li key={item.label}>
                <button
                  type="button"
                  onClick={item.run}
                  className="w-full cursor-pointer rounded px-3 py-1.5 text-left hover:bg-[var(--nw-hover)]"
                >
                  {item.label}
                </button>
              </li>
            ))}
          </ul>
        </div>
      </ModalFrame>
    );
  }

  if (s.dialog === "unsaved_exit") {
    return (
      <ModalFrame
        title="Save changes before closing?"
        onClose={() => s.setDialog(null)}
        maxWidth="max-w-[440px]"
      >
        <div className="space-y-4">
          <p>
            You have unsaved edits in <strong>{s.projectTitle}</strong>. Save them before closing
            Numera Wiz?
          </p>
          <div className="flex justify-end gap-2">
            <button
              type="button"
              onClick={() => s.setDialog(null)}
              className="cursor-pointer rounded border px-3 py-1.5 hover:bg-[var(--nw-hover)]"
              style={{ borderColor: "var(--nw-border)" }}
            >
              Cancel
            </button>
            <button
              type="button"
              onClick={() => {
                s.setDialog(null);
                void windowAction("close");
              }}
              className="cursor-pointer rounded border border-red-500/60 px-3 py-1.5 text-red-400 hover:bg-red-500/10"
            >
              Discard and close
            </button>
            <button
              type="button"
              onClick={() => {
                s.markSaved();
                s.setDialog(null);
                void windowAction("close");
              }}
              className="cursor-pointer rounded px-3 py-1.5 text-white"
              style={{ backgroundColor: "var(--nw-accent)" }}
            >
              Save and close
            </button>
          </div>
        </div>
      </ModalFrame>
    );
  }

  if (s.dialog === "add_tracks") {
    return (
      <ModalFrame title="Add Tracks" onClose={() => s.setDialog(null)} maxWidth="max-w-[380px]">
        <div className="space-y-3">
          <label className="flex items-center justify-between">
            <span>Video tracks</span>
            <input
              type="number"
              min={0}
              max={8}
              value={videoAdd}
              onChange={(e) => setVideoAdd(Number(e.target.value))}
              className="h-7 w-20 rounded border px-2 font-mono"
              style={{ backgroundColor: "var(--nw-canvas)", borderColor: "var(--nw-border)" }}
            />
          </label>
          <label className="flex items-center justify-between">
            <span>Audio tracks</span>
            <input
              type="number"
              min={0}
              max={8}
              value={audioAdd}
              onChange={(e) => setAudioAdd(Number(e.target.value))}
              className="h-7 w-20 rounded border px-2 font-mono"
              style={{ backgroundColor: "var(--nw-canvas)", borderColor: "var(--nw-border)" }}
            />
          </label>
          <div className="flex justify-end gap-2 pt-2">
            <button
              type="button"
              onClick={() => {
                s.addTracks(videoAdd, audioAdd);
                s.setDialog(null);
              }}
              className="cursor-pointer rounded px-3 py-1 text-white"
              style={{ backgroundColor: "var(--nw-accent)" }}
            >
              Add Tracks
            </button>
          </div>
        </div>
      </ModalFrame>
    );
  }

  if (s.dialog === "audio_gain") {
    return (
      <ModalFrame title="Audio Gain" onClose={() => s.setDialog(null)} maxWidth="max-w-[360px]">
        <div className="space-y-3">
          <label className="flex items-center justify-between">
            <span>Adjust gain (dB)</span>
            <input
              type="number"
              step={0.5}
              value={gainDb}
              onChange={(e) => setGainDb(Number(e.target.value))}
              className="h-7 w-24 rounded border px-2 font-mono"
              style={{ backgroundColor: "var(--nw-canvas)", borderColor: "var(--nw-border)" }}
            />
          </label>
          <div className="flex justify-end">
            <button
              type="button"
              onClick={() => {
                if (s.selectedClipId !== null) {
                  s.updateClip(s.selectedClipId, { gainDb }, "Audio Gain");
                }
                s.setDialog(null);
              }}
              className="cursor-pointer rounded px-3 py-1 text-white"
              style={{ backgroundColor: "var(--nw-accent)" }}
            >
              Apply Gain
            </button>
          </div>
        </div>
      </ModalFrame>
    );
  }

  if (s.dialog === "speed_duration") {
    return (
      <ModalFrame
        title="Speed / Duration"
        onClose={() => s.setDialog(null)}
        maxWidth="max-w-[360px]"
      >
        <div className="space-y-3">
          <label className="flex items-center justify-between">
            <span>Speed (%)</span>
            <input
              type="number"
              min={10}
              max={400}
              value={speedPct}
              onChange={(e) => setSpeedPct(Number(e.target.value))}
              className="h-7 w-24 rounded border px-2 font-mono"
              style={{ backgroundColor: "var(--nw-canvas)", borderColor: "var(--nw-border)" }}
            />
          </label>
          <div className="flex justify-end">
            <button
              type="button"
              onClick={() => {
                if (s.selectedClipId !== null) {
                  s.updateClip(s.selectedClipId, { speedPct }, "Speed / Duration");
                }
                s.setDialog(null);
              }}
              className="cursor-pointer rounded px-3 py-1 text-white"
              style={{ backgroundColor: "var(--nw-accent)" }}
            >
              Apply Speed
            </button>
          </div>
        </div>
      </ModalFrame>
    );
  }

  if (s.dialog === "about" || s.dialog === "system_report") {
    return (
      <ModalFrame
        title={s.dialog === "about" ? "About Numera Wiz" : "System Report"}
        onClose={() => s.setDialog(null)}
      >
        <div className="space-y-3">
          <div className="flex items-center gap-3">
            <img src="/numera-wiz.png" alt="Numera Wiz" className="h-12 w-12 rounded-lg" />
            <div>
              <div className="text-[16px] font-semibold">Numera Wiz 2.1.0</div>
              <div className="text-[12px]" style={{ color: "var(--nw-muted)" }}>
                Tauri v2 · Next.js 16 · wgpu 31 ({s.gpuStatus.active_backend}) · Rust core
              </div>
            </div>
          </div>
          <dl
            className="space-y-1 rounded border p-3 font-mono text-[11px]"
            style={{ borderColor: "var(--nw-border)", backgroundColor: "var(--nw-canvas)" }}
          >
            <div className="flex justify-between">
              <dt>GPU Backend</dt>
              <dd>{s.gpuStatus.active_backend}</dd>
            </div>
            <div className="flex justify-between">
              <dt>Adapter</dt>
              <dd className="truncate">{s.gpuStatus.active_adapter}</dd>
            </div>
            <div className="flex justify-between">
              <dt>FFmpeg</dt>
              <dd>{s.ffmpegStatus.available ? "Detected" : "Not found"}</dd>
            </div>
            <div className="flex justify-between">
              <dt>Repository</dt>
              <dd>KiaroSama/Numera-Wiz</dd>
            </div>
          </dl>
        </div>
      </ModalFrame>
    );
  }

  return (
    <ModalFrame
      title={s.dialog.replaceAll("_", " ").toUpperCase()}
      onClose={() => s.setDialog(null)}
      maxWidth="max-w-[440px]"
    >
      <div className="space-y-3">
        <p style={{ color: "var(--nw-muted)" }}>
          Settings for <strong>{s.projectTitle}</strong> are synced with the Rust backend engine.
        </p>
        <div className="flex justify-end">
          <button
            type="button"
            onClick={() => s.setDialog(null)}
            className="cursor-pointer rounded px-3 py-1 text-white"
            style={{ backgroundColor: "var(--nw-accent)" }}
          >
            Close
          </button>
        </div>
      </div>
    </ModalFrame>
  );
}
