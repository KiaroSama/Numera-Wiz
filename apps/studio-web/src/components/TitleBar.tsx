"use client";

import React from "react";
import { Home, Minus, Moon, Search, Share, Square, Sun, X } from "lucide-react";
import { useStudio } from "@/lib/store";
import { windowAction } from "@/lib/ipc";
import type { StudioMode, WorkspacePreset } from "@/lib/types";
import { MenuBar } from "./MenuBar";

const MODES: Array<{ id: StudioMode; label: string }> = [
  { id: "import", label: "Import" },
  { id: "edit", label: "Edit" },
  { id: "export", label: "Export" },
];

const WORKSPACES: Array<{ id: WorkspacePreset; label: string }> = [
  { id: "editing", label: "EDITING" },
  { id: "assembly", label: "ASSEMBLY" },
  { id: "color", label: "COLOR" },
  { id: "effects", label: "EFFECTS" },
  { id: "audio", label: "AUDIO" },
  { id: "captions", label: "CAPTIONS" },
  { id: "learning", label: "LEARNING" },
  { id: "review", label: "REVIEW" },
  { id: "all_panels", label: "ALL PANELS" },
];

export function TitleBar() {
  const s = useStudio();

  return (
    <header
      className="flex h-[38px] shrink-0 select-none items-center justify-between border-b px-2"
      style={{
        backgroundColor: "var(--nw-titlebar)",
        borderColor: "var(--nw-border)",
        color: "var(--nw-text)",
      }}
      data-tauri-drag-region
    >
      <div className="flex min-w-0 items-center gap-1.5">
        <button
          type="button"
          onClick={() => s.setMode("home")}
          title="Numera Wiz Home"
          aria-label="Numera Wiz Home"
          className="flex h-6 w-6 cursor-pointer items-center justify-center rounded hover:bg-[var(--nw-hover)]"
        >
          <img
            src="/numera-wiz.png"
            alt="Numera Wiz"
            className="h-5 w-5 rounded-[3px] object-contain"
          />
        </button>

        <button
          type="button"
          onClick={() => s.setMode("home")}
          title="Home"
          aria-label="Home"
          className="flex h-6 w-6 cursor-pointer items-center justify-center rounded hover:bg-[var(--nw-hover)]"
          style={{
            color: s.mode === "home" ? "var(--nw-accent)" : "var(--nw-muted)",
          }}
        >
          <Home className="h-4 w-4" />
        </button>

        <nav aria-label="Studio modes" className="flex items-center gap-0.5">
          {MODES.map((m) => {
            const active = s.mode === m.id;
            return (
              <button
                key={m.id}
                type="button"
                aria-pressed={active}
                onClick={() => s.setMode(m.id)}
                className="cursor-pointer rounded px-2 py-0.5 text-[13px] font-medium transition-colors hover:bg-[var(--nw-hover)]"
                style={{
                  color: active ? "var(--nw-text)" : "var(--nw-muted)",
                  borderBottom: active ? "2px solid var(--nw-accent)" : "2px solid transparent",
                }}
              >
                {m.label}
              </button>
            );
          })}
        </nav>

        <div className="mx-1 h-4 w-px" style={{ backgroundColor: "var(--nw-border)" }} />

        <MenuBar />
      </div>

      <div
        className="pointer-events-none hidden truncate px-3 text-[13px] font-medium md:block"
        style={{ color: "var(--nw-text)" }}
      >
        {s.projectTitle}
        {s.dirty ? (
          <span
            aria-label="Unsaved changes"
            className="ml-1.5 inline-block h-2 w-2 rounded-full align-middle"
            style={{ backgroundColor: "var(--nw-accent)" }}
          />
        ) : null}
      </div>

      <div className="flex items-center gap-1.5">
        <button
          type="button"
          onClick={() => s.setDialog("preferences")}
          title={`GPU surface backend: ${s.gpuStatus.active_backend} (${s.gpuStatus.active_adapter})`}
          className="hidden cursor-pointer rounded border px-1.5 py-0.5 font-mono text-[11px] hover:bg-[var(--nw-hover)] xl:inline-flex"
          style={{
            borderColor: "var(--nw-border)",
            color: s.gpuStatus.active_backend.includes("DX12") ? "#22c55e" : "var(--nw-accent)",
          }}
        >
          {s.gpuStatus.active_backend}
        </button>

        <select
          aria-label="Workspace preset"
          value={s.workspace}
          onChange={(e) => {
            const match = WORKSPACES.find((w) => w.id === e.target.value);
            if (match) {
              s.setWorkspace(match.id);
            }
          }}
          className="h-6 cursor-pointer rounded border px-1.5 text-[11px] font-semibold tracking-wide outline-none"
          style={{
            backgroundColor: "var(--nw-surface-2)",
            borderColor: "var(--nw-border)",
            color: "var(--nw-text)",
          }}
        >
          {WORKSPACES.map((w) => (
            <option key={w.id} value={w.id}>
              {w.label}
            </option>
          ))}
        </select>

        {/* Accessible pill Light/Dark switch (closes V170-A11Y-SWITCH-001) */}
        <button
          type="button"
          role="switch"
          aria-checked={!s.tokens.dark}
          aria-label={s.tokens.dark ? "Switch to light theme" : "Switch to dark theme"}
          title={s.tokens.dark ? "Light theme" : "Dark theme"}
          onClick={s.toggleTheme}
          className="relative flex h-6 w-11 cursor-pointer items-center rounded-full border px-1 transition-colors"
          style={{
            backgroundColor: s.tokens.dark ? "#20242c" : "#e2e8f0",
            borderColor: "var(--nw-border)",
          }}
        >
          <span
            className="flex h-4 w-4 items-center justify-center rounded-full transition-transform"
            style={{
              backgroundColor: "var(--nw-accent)",
              color: "#ffffff",
              transform: s.tokens.dark ? "translateX(0px)" : "translateX(18px)",
            }}
          >
            {s.tokens.dark ? <Moon className="h-2.5 w-2.5" /> : <Sun className="h-2.5 w-2.5" />}
          </span>
        </button>

        <button
          type="button"
          onClick={() => s.setQuickExportOpen((v) => !v)}
          title="Quick Export"
          aria-label="Quick Export"
          className="flex h-6 w-6 cursor-pointer items-center justify-center rounded hover:bg-[var(--nw-hover)]"
        >
          <Share className="h-3.5 w-3.5" />
        </button>

        <button
          type="button"
          onClick={() => s.setDialog("command_palette")}
          title="Command Palette (Ctrl+K)"
          aria-label="Command Palette"
          className="flex h-6 w-6 cursor-pointer items-center justify-center rounded hover:bg-[var(--nw-hover)]"
        >
          <Search className="h-3.5 w-3.5" />
        </button>

        <div className="mx-0.5 h-4 w-px" style={{ backgroundColor: "var(--nw-border)" }} />

        <button
          type="button"
          onClick={() => {
            void windowAction("minimize");
          }}
          aria-label="Minimize window"
          className="flex h-7 w-7 cursor-pointer items-center justify-center rounded hover:bg-[var(--nw-hover)]"
        >
          <Minus className="h-3.5 w-3.5" />
        </button>
        <button
          type="button"
          onClick={() => {
            void windowAction("toggle_maximize");
          }}
          aria-label="Maximize or restore window"
          className="flex h-7 w-7 cursor-pointer items-center justify-center rounded hover:bg-[var(--nw-hover)]"
        >
          <Square className="h-3 w-3" />
        </button>
        <button
          type="button"
          onClick={s.requestExit}
          aria-label="Close window"
          className="flex h-7 w-7 cursor-pointer items-center justify-center rounded hover:bg-[#dc2626] hover:text-white"
        >
          <X className="h-3.5 w-3.5" />
        </button>
      </div>
    </header>
  );
}
