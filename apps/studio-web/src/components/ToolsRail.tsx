"use client";

import React from "react";
import {
  ArrowLeftRight,
  Circle,
  Columns2,
  Hand,
  Hexagon,
  MoveHorizontal,
  MousePointer2,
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
  { id: "select", label: "Selection Tool", shortcut: "V" },
  { id: "track_select", label: "Track Select Forward", shortcut: "A" },
  { id: "ripple", label: "Ripple Edit Tool", shortcut: "B" },
  { id: "rolling", label: "Rolling Edit Tool", shortcut: "N" },
  { id: "rate_stretch", label: "Rate Stretch Tool", shortcut: "R" },
  { id: "razor", label: "Razor Tool", shortcut: "C" },
  { id: "slip", label: "Slip Tool", shortcut: "Y" },
  { id: "slide", label: "Slide Tool", shortcut: "U" },
  { id: "pen", label: "Pen Tool", shortcut: "P" },
  { id: "rectangle", label: "Rectangle Tool", shortcut: "Shift+G" },
  { id: "ellipse", label: "Ellipse Tool", shortcut: "E" },
  { id: "polygon", label: "Polygon Tool", shortcut: "G" },
  { id: "hand", label: "Hand Tool", shortcut: "H" },
  { id: "zoom", label: "Zoom Tool (hold Alt to zoom out)", shortcut: "Z" },
  { id: "type", label: "Type Tool", shortcut: "T" },
];

function renderIcon(id: ToolId, altHeld: boolean) {
  const cls = "h-4 w-4";
  switch (id) {
    case "select":
      return <MousePointer2 className={cls} />;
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
      className="flex w-[36px] shrink-0 flex-col items-center gap-0.5 overflow-y-auto border-r py-1.5"
      style={{
        backgroundColor: "var(--nw-surface-1)",
        borderColor: "var(--nw-border)",
      }}
    >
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
            className="flex h-7 w-7 cursor-pointer items-center justify-center rounded transition-colors hover:bg-[var(--nw-hover)]"
            style={{
              backgroundColor: active ? "var(--nw-accent)" : "transparent",
              color: active ? "#ffffff" : "var(--nw-text)",
            }}
          >
            {renderIcon(tool.id, s.altHeld)}
          </button>
        );
      })}
    </aside>
  );
});
