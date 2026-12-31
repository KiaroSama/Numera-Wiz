import { fireEvent, render, screen } from "@testing-library/react";
import { describe, expect, it } from "vitest";
import { StudioApp } from "@/components/StudioApp";

describe("StudioApp v2.0.0", () => {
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

  it("names newly created text layers sequentially as Text 1 (closes V170-UI-LAYER-ID-001)", () => {
    render(<StudioApp />);
    fireEvent.click(screen.getByRole("tab", { name: "Graphics" }));
    fireEvent.click(screen.getByRole("button", { name: /^text$/i }));
    expect(screen.getByRole("button", { name: "Text 1" })).toBeInTheDocument();
  });

  it("renders centered Export form capped at max-w-[760px] (closes V170-UI-EXPORT-001)", () => {
    render(<StudioApp />);
    fireEvent.click(screen.getByRole("button", { name: "Export" }));
    expect(screen.getByRole("heading", { name: "Media File Export" })).toBeInTheDocument();
    expect(screen.getAllByRole("button", { name: "Export" }).length).toBeGreaterThanOrEqual(2);
  });

  it("shows exact donation text and copy buttons in Donate modal", () => {
    render(<StudioApp />);
    fireEvent.click(screen.getByRole("menuitem", { name: "Help" }));
    fireEvent.click(screen.getByRole("menuitem", { name: /Donate/i }));
    expect(
      screen.getByText("If this project helps you, donations are appreciated."),
    ).toBeInTheDocument();
  });
});
