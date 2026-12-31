import type { StudioPaletteId, StudioPreferences } from "./types";

export interface PaletteTokens {
  id: StudioPaletteId;
  name: string;
  dark: boolean;
  bg: string;
  panel: string;
  header: string;
  surface: string;
  border: string;
  text: string;
  textDim: string;
  accent: string;
  danger: string;
  ok: string;
  warn: string;
}

export const PALETTES: Array<PaletteTokens> = [
  {
    id: "graphite",
    name: "Graphite",
    dark: true,
    bg: "#000000",
    panel: "#1d1d1d",
    header: "#141414",
    surface: "#252527",
    border: "#303030",
    text: "#d8d8dc",
    textDim: "#8f8f97",
    accent: "#2f6bdf",
    danger: "#dc2626",
    ok: "#22c55e",
    warn: "#f59e0b",
  },
  {
    id: "obsidian",
    name: "Obsidian",
    dark: true,
    bg: "#0b0c0e",
    panel: "#16171b",
    header: "#111216",
    surface: "#202228",
    border: "#2d3038",
    text: "#e6e8ee",
    textDim: "#9096a4",
    accent: "#38bdf8",
    danger: "#ef4444",
    ok: "#22c55e",
    warn: "#f59e0b",
  },
  {
    id: "midnight",
    name: "Midnight",
    dark: true,
    bg: "#090d16",
    panel: "#111827",
    header: "#0d1320",
    surface: "#1f2937",
    border: "#334155",
    text: "#e2e8f0",
    textDim: "#94a3b8",
    accent: "#60a5fa",
    danger: "#ef4444",
    ok: "#10b981",
    warn: "#f59e0b",
  },
  {
    id: "slate",
    name: "Slate",
    dark: true,
    bg: "#101418",
    panel: "#1a2026",
    header: "#14191e",
    surface: "#262f38",
    border: "#374350",
    text: "#e5e9f0",
    textDim: "#93a1b0",
    accent: "#5e81ac",
    danger: "#bf616a",
    ok: "#a3be8c",
    warn: "#ebcb8b",
  },
  {
    id: "carbon",
    name: "Carbon",
    dark: true,
    bg: "#0f0f10",
    panel: "#18181a",
    header: "#121214",
    surface: "#242428",
    border: "#34343a",
    text: "#e4e4e7",
    textDim: "#a1a1aa",
    accent: "#f97316",
    danger: "#ef4444",
    ok: "#22c55e",
    warn: "#eab308",
  },
  {
    id: "mocha",
    name: "Mocha",
    dark: true,
    bg: "#11111b",
    panel: "#1e1e2e",
    header: "#181825",
    surface: "#313244",
    border: "#45475a",
    text: "#cdd6f4",
    textDim: "#9399b2",
    accent: "#89b4fa",
    danger: "#f38ba8",
    ok: "#a6e3a1",
    warn: "#f9e2af",
  },
  {
    id: "nord",
    name: "Nord",
    dark: true,
    bg: "#242933",
    panel: "#2e3440",
    header: "#292e39",
    surface: "#3b4252",
    border: "#4c566a",
    text: "#eceff4",
    textDim: "#a5b1c2",
    accent: "#88c0d0",
    danger: "#bf616a",
    ok: "#a3be8c",
    warn: "#ebcb8b",
  },
  {
    id: "ocean",
    name: "Ocean",
    dark: true,
    bg: "#08141c",
    panel: "#0f2230",
    header: "#0b1a25",
    surface: "#173245",
    border: "#254961",
    text: "#e0f2fe",
    textDim: "#7dd3fc",
    accent: "#06b6d4",
    danger: "#f87171",
    ok: "#34d399",
    warn: "#fbbf24",
  },
  {
    id: "forest",
    name: "Forest",
    dark: true,
    bg: "#0b1410",
    panel: "#12211a",
    header: "#0e1a14",
    surface: "#1c3127",
    border: "#2a4739",
    text: "#e2f5eb",
    textDim: "#8eb8a3",
    accent: "#10b981",
    danger: "#f87171",
    ok: "#34d399",
    warn: "#fbbf24",
  },
  {
    id: "daylight",
    name: "Daylight",
    dark: false,
    bg: "#c7c7cb",
    panel: "#ececef",
    header: "#dedee3",
    surface: "#ffffff",
    border: "#abaab2",
    text: "#1d1d22",
    textDim: "#52525b",
    accent: "#2563eb",
    danger: "#dc2626",
    ok: "#16a34a",
    warn: "#d97706",
  },
  {
    id: "paper",
    name: "Paper",
    dark: false,
    bg: "#e7e5e0",
    panel: "#f7f6f2",
    header: "#efeee9",
    surface: "#ffffff",
    border: "#c8c5bc",
    text: "#1c1917",
    textDim: "#57534e",
    accent: "#0f766e",
    danger: "#dc2626",
    ok: "#15803d",
    warn: "#b45309",
  },
  {
    id: "silver",
    name: "Silver",
    dark: false,
    bg: "#cbd5e1",
    panel: "#f1f5f9",
    header: "#e2e8f0",
    surface: "#ffffff",
    border: "#94a3b8",
    text: "#0f172a",
    textDim: "#475569",
    accent: "#4f46e5",
    danger: "#dc2626",
    ok: "#16a34a",
    warn: "#d97706",
  },
  {
    id: "sand",
    name: "Sand",
    dark: false,
    bg: "#dcd4c6",
    panel: "#f2ece1",
    header: "#e7dfd1",
    surface: "#faf7f2",
    border: "#b8ae9c",
    text: "#2c241b",
    textDim: "#665848",
    accent: "#b45309",
    danger: "#b91c1c",
    ok: "#15803d",
    warn: "#c2410c",
  },
];

export const ACCENT_SWATCHES = [
  "#2f6bdf",
  "#38bdf8",
  "#06b6d4",
  "#10b981",
  "#22c55e",
  "#eab308",
  "#f97316",
  "#ef4444",
  "#ec4899",
  "#a855f7",
];

function clampByte(v: number): number {
  return Math.max(0, Math.min(255, v));
}

function shiftBrightness(hex: string, amount: number): string {
  const clean = hex.replace("#", "");
  if (clean.length !== 6) {
    return hex;
  }
  const n = Number.parseInt(clean, 16);
  const delta = Math.round(amount * 160);
  const r = clampByte(((n >> 16) & 255) + delta);
  const g = clampByte(((n >> 8) & 255) + delta);
  const b = clampByte((n & 255) + delta);
  return `#${r.toString(16).padStart(2, "0")}${g.toString(16).padStart(2, "0")}${b.toString(16).padStart(2, "0")}`;
}

export function resolveTokens(prefs: StudioPreferences): PaletteTokens {
  if (prefs.palette === "custom") {
    return {
      id: "custom",
      name: "Custom",
      dark: true,
      bg: shiftBrightness(prefs.customBgHex, prefs.brightness),
      panel: shiftBrightness(prefs.customPanelHex, prefs.brightness),
      header: shiftBrightness(prefs.customBgHex, prefs.brightness * 0.8),
      surface: shiftBrightness(prefs.customPanelHex, prefs.brightness + 0.04),
      border: prefs.customBorderHex,
      text: prefs.customTextHex,
      textDim: "#9ca3af",
      accent: prefs.accentHex,
      danger: "#ef4444",
      ok: "#22c55e",
      warn: "#f59e0b",
    };
  }
  const base = PALETTES.find((p) => p.id === prefs.palette) ?? PALETTES[0];
  if (!base) {
    throw new Error("No palettes configured");
  }
  return {
    ...base,
    bg: shiftBrightness(base.bg, prefs.brightness),
    panel: shiftBrightness(base.panel, prefs.brightness),
    header: shiftBrightness(base.header, prefs.brightness),
    surface: shiftBrightness(base.surface, prefs.brightness),
    accent: prefs.accentHex || base.accent,
  };
}

export function applyTokensToDocument(
  prefs: StudioPreferences,
  animateUserToggle: boolean,
): PaletteTokens {
  const t = resolveTokens(prefs);
  const root = document.documentElement;
  root.dataset.theme = t.dark ? "dark" : "light";
  root.dataset.themeTransition = animateUserToggle && !prefs.reducedMotion ? "user" : "none";
  root.style.setProperty("--nw-bg", t.bg);
  root.style.setProperty("--nw-panel", t.panel);
  root.style.setProperty("--nw-header", t.header);
  root.style.setProperty("--nw-surface", t.surface);
  root.style.setProperty("--nw-border", t.border);
  root.style.setProperty("--nw-text", t.text);
  root.style.setProperty("--nw-text-dim", t.textDim);
  root.style.setProperty("--nw-accent", t.accent);
  root.style.setProperty("--nw-danger", t.danger);
  root.style.setProperty("--nw-ok", t.ok);
  root.style.setProperty("--nw-warn", t.warn);
  root.style.setProperty("--nw-font-size", `${prefs.fontSize}px`);
  return t;
}

export const DEFAULT_PREFS: StudioPreferences = {
  palette: "graphite",
  accentHex: "#2f6bdf",
  brightness: 0,
  customBgHex: "#141519",
  customPanelHex: "#1d1f26",
  customTextHex: "#e8ebf2",
  customBorderHex: "#313540",
  fontSize: 14,
  reducedMotion: false,
  confirmUnsavedExit: true,
  showRulers: false,
  showGuides: false,
  lockGuides: false,
  snapToGuides: true,
  safeMargins: false,
  gpuBackend: "dx12",
  ffmpegPath: "",
  ffprobePath: "",
  cacheDir: "",
  tempDir: "",
};
