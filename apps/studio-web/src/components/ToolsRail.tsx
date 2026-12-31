"use client";

import React from "react";
import {
  ArrowLeftRight,
  Circle,
  Columns2,
  Hand,
  Hexagon,
  Menu,
  MousePointer2,
  MoveHorizontal,
  PenTool,
  Scissors,
  SlidersHorizontal,
  Square,
  Timer,
  Type,
  ZoomIn,
  ZoomOut,
} from "lucide-react";
import { useStudio } from "@/lib/store";
import type { ToolId } from "@/lib/types";

interface ToolItem {
  id: ToolId;
  label: string;
  shortcut: string;
}

const TOOLS: Array<ToolItem> = [
  { id: "select", label: "Selection tool", shortcut: "V" },
  { id: "track_select", label: "Track select forward", shortcut: "A" },
  { id: "ripple", label: "Ripple edit tool", shortcut: "B" },
  { id: "rolling", label: "Rolling edit tool", shortcut: "N" },
  { id: "rate_stretch", label: "Rate stretch tool", shortcut: "R" },
  { id: "razor", label: "Razor tool", shortcut: "C" },
  { id: "slip", label: "Slip tool", shortcut: "Y" },
  { id: "slide", label: "Slide tool", shortcut: "U" },
  { id: "pen", label: "Pen tool", shortcut: "P" },
  { id: "rectangle", label: "Rectangle tool", shortcut: "Shift+G" },
  { id: "ellipse", label: "Ellipse tool", shortcut: "E" },
  { id: "polygon", label: "Polygon tool", shortcut: "G" },
  { id: "hand", label: "Hand tool", shortcut: "H" },
  { id: "zoom", label: "Zoom tool (hold Alt to zoom out)", shortcut: "Z" },
  { id: "type", label: "Type tool", shortcut: "T" },
];

function renderIcon(id: ToolId, altHeld: boolean) {
  const cls = "h-4 w-4 stroke-[1.6]";
  switch (id) {
    case "select":
      return <MousePointer2 className={cls} fill="currentColor" />;
    case "track_select":
      return <MoveHorizontal className={cls} />;
    case "ripple":
      return <ArrowLeftRight className={cls} />;
    case "rolling":
      return <Columns2 className={cls} />;
    case "rate_stretch":
      return <Timer className={cls} />;
    case "razor":
      return <Scissors className={cls} />;
    case "slip":
      return <SlidersHorizontal className={cls} />;
    case "slide":
      return <MoveHorizontal className={cls} />;
    case "pen":
      return <PenTool className={cls} />;
    case "rectangle":
      return <Square className={cls} />;
    case "ellipse":
      return <Circle className={cls} />;
    case "polygon":
      return <Hexagon className={cls} />;
    case "hand":
      return <Hand className={cls} />;
    case "zoom":
      return altHeld ? <ZoomOut className={cls} /> : <ZoomIn className={cls} />;
    case "type":
      return <Type className={cls} />;
  }
}

export const ToolsRail = React.memo(function ToolsRail() {
  const s = useStudio();

  return (
    <aside
      aria-label="Editing tools"
      className="flex w-[40px] shrink-0 flex-col items-center overflow-hidden border"
      style={{
        backgroundColor: "var(--nw-surface-1)",
        borderColor: "var(--nw-border)",
      }}
    >
      <div
        className="flex h-[28px] w-full shrink-0 items-center justify-center border-b"
        style={{ borderColor: "var(--nw-border)", color: "var(--nw-muted)" }}
      >
        <Menu className="h-3.5 w-3.5" aria-hidden="true" />
      </div>
      <div className="flex w-full flex-1 flex-col items-center gap-0.5 overflow-y-auto py-1">
        {TOOLS.map((tool) => {
          const active = s.activeTool === tool.id;
          return (
            <button
              key={tool.id}
              type="button"
              aria-label={`${tool.label} (${tool.shortcut})`}
              aria-pressed={active}
              title={`${tool.label} (${tool.shortcut})`}
              onClick={() => {
                s.setActiveTool(tool.id);
                s.setStatus(`${tool.label} (${tool.shortcut})`);
              }}
              className="flex h-7 w-7 cursor-pointer items-center justify-center rounded-[3px] transition-colors hover:bg-[var(--nw-hover)]"
              style={{
                backgroundColor: active ? "#2f6bdf" : "transparent",
                color: active ? "#ffffff" : "var(--nw-text)",
              }}
            >
              {renderIcon(tool.id, s.altHeld)}
            </button>
          );
        })}
      </div>
    </aside>
  );
});
