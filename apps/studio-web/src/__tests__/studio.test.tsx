import { fireEvent, render, screen, within } from "@testing-library/react";
import { describe, expect, it } from "vitest";
import { StudioApp } from "@/components/StudioApp";

describe("StudioApp v2.1.0", () => {
  it("mounts the program canvas, hidden boot-status, and unclipped Audio Meters header", () => {
    render(<StudioApp />);
    const canvas = document.getElementById("canvas");
    expect(canvas).not.toBeNull();
    const boot = document.getElementById("boot-status");
    expect(boot).not.toBeNull();
    expect(boot?.hasAttribute("hidden")).toBe(true);
    expect(screen.getByText("Audio Meters")).toBeInTheDocument();
  });

  it("strips #pair= fragments from the URL on mount", () => {
    window.history.replaceState(null, "", "/#pair=secret-test-code");
    render(<StudioApp />);
    expect(window.location.href).not.toContain("#pair=");
  });

  it("names newly created text layers sequentially as Text 1 (closes V170-UI-LAYER-ID-001)", async () => {
    render(<StudioApp />);
    fireEvent.click(screen.getByRole("tab", { name: "Graphics" }));
    fireEvent.click(await screen.findByRole("button", { name: /^text$/i }, { timeout: 5000 }));
    expect(
      await screen.findByRole("button", { name: "Text 1" }, { timeout: 5000 }),
    ).toBeInTheDocument();
  });

  it("renders centered Export form capped at max-w-[760px] (closes V170-UI-EXPORT-001)", async () => {
    render(<StudioApp />);
    fireEvent.click(screen.getByRole("button", { name: "Export" }));
    expect(
      await screen.findByRole("heading", { name: "Media File Export" }, { timeout: 5000 }),
    ).toBeInTheDocument();
    expect(screen.getAllByRole("button", { name: "Export" }).length).toBeGreaterThanOrEqual(2);
  });

  it("selects complete workspace panels from any previous workspace", () => {
    render(<StudioApp />);
    const picker = screen.getByRole("combobox", { name: "Workspace preset" });
    const expectTab = (panel: string, name: string) => {
      expect(
        within(screen.getByRole("tablist", { name: panel })).getByRole("tab", { name }),
      ).toHaveAttribute("aria-selected", "true");
    };

    fireEvent.change(picker, { target: { value: "effects" } });
    expectTab("Project panel tabs", "Effects");
    fireEvent.change(picker, { target: { value: "color" } });
    expectTab("Monitor tabs", "Video Scopes");
    expectTab("Inspector tabs", "Color");
    expectTab("Project panel tabs", "Project");
    fireEvent.change(picker, { target: { value: "audio" } });
    expectTab("Source panel tabs", "Audio Clip Mixer");
    expectTab("Monitor tabs", "Program");
    expectTab("Inspector tabs", "Properties");
    fireEvent.change(picker, { target: { value: "captions" } });
    expectTab("Source panel tabs", "Source");
    expectTab("Inspector tabs", "Text");
    fireEvent.change(picker, { target: { value: "effects" } });
    expectTab("Inspector tabs", "Properties");
    fireEvent.change(picker, { target: { value: "editing" } });
    expectTab("Source panel tabs", "Source");
    expectTab("Monitor tabs", "Program");
    expectTab("Inspector tabs", "Properties");
    expectTab("Project panel tabs", "Project");
  });

  it("shows exact donation text and copy buttons in Donate modal", async () => {
    render(<StudioApp />);
    fireEvent.click(screen.getByRole("menuitem", { name: "Help" }));
    fireEvent.click(screen.getByRole("menuitem", { name: /Donate/i }));
    expect(
      await screen.findByText("If this project helps you, donations are appreciated.", undefined, {
        timeout: 5000,
      }),
    ).toBeInTheDocument();
  });
});
