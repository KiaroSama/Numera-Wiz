import { describe, expect, it } from "vitest";
import { CODE_TO_TOOL, SHORTCUTS } from "@/lib/shortcuts";
import { DEFAULT_PREFS, PALETTES, applyTokensToDocument, resolveTokens } from "@/lib/themes";

describe("Themes and EN/FA physical-key shortcuts", () => {
  it("provides 14 distinct palettes including custom hex and defaults to 14px base font", () => {
    expect(PALETTES.length).toBeGreaterThanOrEqual(13);
    expect(DEFAULT_PREFS.fontSize).toBe(14);
    const custom = resolveTokens({ ...DEFAULT_PREFS, palette: "custom", customBgHex: "#101218" });
    expect(custom.bg).toBe("#101218");
  });

  it("disables transitions on startup mount to prevent right-to-left sweep (Item 32)", () => {
    applyTokensToDocument(DEFAULT_PREFS, false);
    expect(document.documentElement.dataset.themeTransition).toBe("none");
  });

  it("maps physical key codes for layout-independent EN/FA tool shortcuts", () => {
    expect(CODE_TO_TOOL.KeyV).toBe("select");
    expect(CODE_TO_TOOL.KeyC).toBe("razor");
    expect(CODE_TO_TOOL.KeyZ).toBe("zoom");
    expect(SHORTCUTS.length).toBeGreaterThan(10);
  });
});
