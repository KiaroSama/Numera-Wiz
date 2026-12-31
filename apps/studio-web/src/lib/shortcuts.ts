import type { ToolId } from "./types";

export interface ShortcutEntry {
  keyLabel: string;
  code: string;
  ctrl?: boolean;
  shift?: boolean;
  alt?: boolean;
  command: string;
  category: "Tools" | "Transport" | "Edit" | "View" | "File";
  color: string;
}

/**
 * Physical-key (`event.code`) shortcuts work identically on English AND Persian keyboard layouts.
 */
export const SHORTCUTS: Array<ShortcutEntry> = [
  { keyLabel: "V", code: "KeyV", command: "Selection Tool", category: "Tools", color: "#3b82f6" },
  {
    keyLabel: "A",
    code: "KeyA",
    command: "Track Select Forward",
    category: "Tools",
    color: "#3b82f6",
  },
  { keyLabel: "B", code: "KeyB", command: "Ripple Edit Tool", category: "Tools", color: "#3b82f6" },
  {
    keyLabel: "N",
    code: "KeyN",
    command: "Rolling Edit Tool",
    category: "Tools",
    color: "#3b82f6",
  },
  {
    keyLabel: "R",
    code: "KeyR",
    command: "Rate Stretch Tool",
    category: "Tools",
    color: "#3b82f6",
  },
  { keyLabel: "C", code: "KeyC", command: "Razor Tool", category: "Tools", color: "#3b82f6" },
  { keyLabel: "Y", code: "KeyY", command: "Slip Tool", category: "Tools", color: "#3b82f6" },
  { keyLabel: "U", code: "KeyU", command: "Slide Tool", category: "Tools", color: "#3b82f6" },
  { keyLabel: "P", code: "KeyP", command: "Pen Tool", category: "Tools", color: "#3b82f6" },
  { keyLabel: "H", code: "KeyH", command: "Hand Tool", category: "Tools", color: "#3b82f6" },
  { keyLabel: "Z", code: "KeyZ", command: "Zoom Tool", category: "Tools", color: "#3b82f6" },
  { keyLabel: "T", code: "KeyT", command: "Type Tool", category: "Tools", color: "#3b82f6" },
  {
    keyLabel: "Space",
    code: "Space",
    command: "Play / Pause",
    category: "Transport",
    color: "#22c55e",
  },
  { keyLabel: "J", code: "KeyJ", command: "Shuttle Back", category: "Transport", color: "#22c55e" },
  { keyLabel: "K", code: "KeyK", command: "Stop", category: "Transport", color: "#22c55e" },
  {
    keyLabel: "L",
    code: "KeyL",
    command: "Shuttle Forward",
    category: "Transport",
    color: "#22c55e",
  },
  { keyLabel: "I", code: "KeyI", command: "Mark In", category: "Transport", color: "#22c55e" },
  { keyLabel: "O", code: "KeyO", command: "Mark Out", category: "Transport", color: "#22c55e" },
  { keyLabel: "M", code: "KeyM", command: "Add Marker", category: "Transport", color: "#22c55e" },
  { keyLabel: "S", code: "KeyS", command: "Toggle Snap", category: "Edit", color: "#a855f7" },
  {
    keyLabel: "Ctrl+Z",
    code: "KeyZ",
    ctrl: true,
    command: "Undo",
    category: "Edit",
    color: "#a855f7",
  },
  {
    keyLabel: "Ctrl+Shift+Z",
    code: "KeyZ",
    ctrl: true,
    shift: true,
    command: "Redo",
    category: "Edit",
    color: "#a855f7",
  },
  {
    keyLabel: "Ctrl+K",
    code: "KeyK",
    ctrl: true,
    command: "Command Palette",
    category: "Edit",
    color: "#a855f7",
  },
  {
    keyLabel: "Ctrl+,",
    code: "Comma",
    ctrl: true,
    command: "Preferences",
    category: "Edit",
    color: "#a855f7",
  },
  {
    keyLabel: "Ctrl+S",
    code: "KeyS",
    ctrl: true,
    command: "Save Project",
    category: "File",
    color: "#f97316",
  },
  {
    keyLabel: "Ctrl+M",
    code: "KeyM",
    ctrl: true,
    command: "Export Studio",
    category: "File",
    color: "#f97316",
  },
  {
    keyLabel: "Ctrl+Alt+K",
    code: "KeyK",
    ctrl: true,
    alt: true,
    command: "Keyboard Shortcuts",
    category: "Edit",
    color: "#a855f7",
  },
  { keyLabel: "=", code: "Equal", command: "Zoom In Timeline", category: "View", color: "#06b6d4" },
  {
    keyLabel: "-",
    code: "Minus",
    command: "Zoom Out Timeline",
    category: "View",
    color: "#06b6d4",
  },
];

export const CODE_TO_TOOL: Record<string, ToolId> = {
  KeyV: "select",
  KeyA: "track_select",
  KeyB: "ripple",
  KeyN: "rolling",
  KeyR: "rate_stretch",
  KeyC: "razor",
  KeyY: "slip",
  KeyU: "slide",
  KeyP: "pen",
  KeyH: "hand",
  KeyZ: "zoom",
  KeyT: "type",
};
