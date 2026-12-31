"use client";

import React, { useEffect, useState } from "react";
import { StudioProvider, useStudio } from "@/lib/store";
import { AudioMeters } from "./AudioMeters";
import { LeftTopInspector, RightTopInspector } from "./EffectsMixerPanels";
import { ExportStudio } from "./ExportStudio";
import { ImportWorkbench } from "./ImportWorkbench";
import { ProgramMonitor } from "./ProgramMonitor";
import { ProjectPanel } from "./ProjectPanel";
import { StudioDialogs } from "./StudioDialogs";
import { Timeline } from "./Timeline";
import { TitleBar } from "./TitleBar";
import { ToolsRail } from "./ToolsRail";

function HomeView() {
  const s = useStudio();
  return (
    <main
      aria-label="Home"
      className="flex min-h-0 flex-1 items-center justify-center p-8"
      style={{ backgroundColor: "var(--nw-canvas)", color: "var(--nw-text)" }}
    >
      <div
        className="w-full max-w-[720px] space-y-6 rounded-xl border p-8"
        style={{ backgroundColor: "var(--nw-surface-1)", borderColor: "var(--nw-border)" }}
      >
        <div className="flex items-center gap-4">
          <img src="/numera-wiz.png" alt="Numera Wiz" className="h-14 w-14 rounded-xl" />
          <div>
            <h1 className="text-[22px] font-semibold">Numera Wiz</h1>
            <p className="text-[13px]" style={{ color: "var(--nw-muted)" }}>
              Hardware-accelerated video editing and FFmpeg 9.1 studio
            </p>
          </div>
        </div>
        <div className="flex flex-wrap gap-2">
          <button
            type="button"
            onClick={() => s.setMode("edit")}
            className="cursor-pointer rounded px-4 py-2 text-[13px] font-medium text-white"
            style={{ backgroundColor: "var(--nw-accent)" }}
          >
            Open Demo Project
          </button>
          <button
            type="button"
            onClick={() => s.setMode("import")}
            className="cursor-pointer rounded border px-4 py-2 text-[13px] hover:bg-[var(--nw-hover)]"
            style={{ borderColor: "var(--nw-border)" }}
          >
            Import Media
          </button>
          <button
            type="button"
            onClick={() => s.setDialog("preferences")}
            className="cursor-pointer rounded border px-4 py-2 text-[13px] hover:bg-[var(--nw-hover)]"
            style={{ borderColor: "var(--nw-border)" }}
          >
            Preferences
          </button>
        </div>
      </div>
    </main>
  );
}

function StudioShell() {
  const s = useStudio();
  const [topPct, setTopPct] = useState(58);
  const [leftPct, setLeftPct] = useState(28);
  const [rightWidth, setRightWidth] = useState(330);
  const [projWidth, setProjWidth] = useState(330);
  const [dragAxis, setDragAxis] = useState<null | "h" | "top-l" | "top-r" | "bot-l">(null);

  // Strip one-use #pair= fragment immediately so browser_e2e.py never leaks pairing tokens.
  useEffect(() => {
    if (typeof window === "undefined") {
      return;
    }
    const hash = window.location.hash;
    if (hash.startsWith("#pair=")) {
      const proof = hash.slice("#pair=".length);
      window.history.replaceState(null, "", window.location.pathname + window.location.search);
      if (proof) {
        void fetch("/api/v1/pairing/exchange", {
          method: "POST",
          headers: { "Content-Type": "application/json" },
          body: JSON.stringify({ proof }),
        }).catch(() => undefined);
      }
    }
  }, []);

  useEffect(() => {
    if (!dragAxis) {
      return;
    }
    const onMove = (e: MouseEvent) => {
      if (dragAxis === "h") {
        const usableH = Math.max(300, window.innerHeight - 62);
        const next = ((e.clientY - 38) / usableH) * 100;
        setTopPct(Math.max(30, Math.min(78, next)));
      } else if (dragAxis === "top-l") {
        const next = (e.clientX / Math.max(600, window.innerWidth)) * 100;
        setLeftPct(Math.max(16, Math.min(44, next)));
      } else if (dragAxis === "top-r") {
        setRightWidth(Math.max(240, Math.min(540, window.innerWidth - e.clientX)));
      } else if (dragAxis === "bot-l") {
        setProjWidth(Math.max(220, Math.min(560, e.clientX)));
      }
    };
    const onUp = () => setDragAxis(null);
    window.addEventListener("mousemove", onMove);
    window.addEventListener("mouseup", onUp);
    return () => {
      window.removeEventListener("mousemove", onMove);
      window.removeEventListener("mouseup", onUp);
    };
  }, [dragAxis]);

  const gpuCutoutActive =
    s.gpuStatus.active && s.mode === "edit" && s.midTopTab === "program" && s.dialog === null;

  useEffect(() => {
    const root = document.documentElement;
    root.dataset.gpuSurface = gpuCutoutActive ? "active" : "inactive";
    return () => {
      root.dataset.gpuSurface = "inactive";
    };
  }, [gpuCutoutActive]);

  return (
    <div
      className="flex h-screen w-screen flex-col overflow-hidden"
      style={{
        backgroundColor: gpuCutoutActive ? "transparent" : "var(--nw-canvas)",
        color: "var(--nw-text)",
      }}
    >
      <div id="boot-status" hidden aria-hidden="true" />
      <TitleBar />

      {s.quickExportOpen ? (
        <div
          className="fixed top-[42px] right-12 z-40 w-[280px] space-y-2 rounded-md border p-3 text-[12px] shadow-2xl"
          style={{ backgroundColor: "var(--nw-surface-2)", borderColor: "var(--nw-border)" }}
        >
          <div className="font-semibold">Quick Export</div>
          <p className="text-[11px]" style={{ color: "var(--nw-muted)" }}>
            Match Source · H.264 MP4 · Hardware accelerated
          </p>
          <button
            type="button"
            onClick={() => {
              s.enqueueExport(
                "Main Edit",
                "Match Source – Adaptive High Bitrate",
                "MP4",
                "./exports",
              );
              s.setQuickExportOpen(false);
            }}
            className="w-full cursor-pointer rounded py-1 text-white"
            style={{ backgroundColor: "var(--nw-accent)" }}
          >
            Queue Export
          </button>
        </div>
      ) : null}

      {s.mode === "home" ? <HomeView /> : null}
      {s.mode === "import" ? <ImportWorkbench /> : null}
      {s.mode === "export" ? <ExportStudio /> : null}

      {s.mode === "edit" ? (
        <main className="flex min-h-0 flex-1 flex-col overflow-hidden">
          <div className="flex min-h-0" style={{ height: `${topPct}%` }}>
            <div className="flex min-h-0 shrink-0" style={{ width: `${leftPct}%` }}>
              <LeftTopInspector />
            </div>
            <div
              role="separator"
              aria-orientation="vertical"
              aria-label="Resize source and program panels"
              onMouseDown={() => setDragAxis("top-l")}
              className="w-[4px] shrink-0 cursor-col-resize transition-colors hover:bg-[var(--nw-accent)]"
              style={{ backgroundColor: "var(--nw-border)" }}
            />
            <ProgramMonitor />
            <div
              role="separator"
              aria-orientation="vertical"
              aria-label="Resize program and inspector panels"
              onMouseDown={() => setDragAxis("top-r")}
              className="w-[4px] shrink-0 cursor-col-resize transition-colors hover:bg-[var(--nw-accent)]"
              style={{ backgroundColor: "var(--nw-border)" }}
            />
            <div className="flex min-h-0 shrink-0" style={{ width: `${rightWidth}px` }}>
              <RightTopInspector />
            </div>
          </div>

          <div
            role="separator"
            aria-orientation="horizontal"
            aria-label="Resize monitors and timeline"
            onMouseDown={() => setDragAxis("h")}
            className="h-[4px] shrink-0 cursor-row-resize transition-colors hover:bg-[var(--nw-accent)]"
            style={{ backgroundColor: "var(--nw-border)" }}
          />

          <div className="flex min-h-0 flex-1 overflow-hidden">
            <div className="flex min-h-0 shrink-0" style={{ width: `${projWidth}px` }}>
              <ProjectPanel />
            </div>
            <div
              role="separator"
              aria-orientation="vertical"
              aria-label="Resize project panel and timeline"
              onMouseDown={() => setDragAxis("bot-l")}
              className="w-[4px] shrink-0 cursor-col-resize transition-colors hover:bg-[var(--nw-accent)]"
              style={{ backgroundColor: "var(--nw-border)" }}
            />
            <ToolsRail />
            <Timeline />
            <AudioMeters />
          </div>
        </main>
      ) : null}

      <footer
        className="flex h-[24px] shrink-0 items-center justify-between border-t px-3 text-[11px]"
        style={{
          backgroundColor: "var(--nw-surface-1)",
          borderColor: "var(--nw-border)",
          color: "var(--nw-muted)",
        }}
      >
        <span className="truncate">{s.status}</span>
        <span className="font-mono">
          {s.gpuStatus.active_backend} ·{" "}
          {s.ffmpegStatus.available ? "FFmpeg Ready" : "FFmpeg Missing"}
        </span>
      </footer>

      <StudioDialogs />
    </div>
  );
}

export function StudioApp() {
  return (
    <StudioProvider>
      <StudioShell />
    </StudioProvider>
  );
}
