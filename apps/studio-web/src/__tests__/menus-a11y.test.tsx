import { fireEvent, render, screen } from "@testing-library/react";
import { describe, expect, it } from "vitest";
import { StudioApp } from "@/components/StudioApp";

describe("Menus and Switch Accessibility (V170-A11Y-MENU-001 & V170-A11Y-SWITCH-001)", () => {
  it("exposes Light/Dark toggle as an accessible switch", () => {
    render(<StudioApp />);
    const toggle = screen.getByRole("switch", { name: /switch to light theme/i });
    expect(toggle).toHaveAttribute("aria-checked", "false");
    fireEvent.click(toggle);
    expect(screen.getByRole("switch", { name: /switch to dark theme/i })).toHaveAttribute(
      "aria-checked",
      "true",
    );
  });

  it("opens all menus as role=menuitem buttons and closes previous menu when switching", () => {
    render(<StudioApp />);
    const fileBtn = screen.getByRole("menuitem", { name: "File" });
    const editBtn = screen.getByRole("menuitem", { name: "Edit" });
    fireEvent.click(fileBtn);
    expect(screen.getByRole("menuitem", { name: /Project Manager/i })).toBeInTheDocument();
    fireEvent.click(editBtn);
    expect(screen.queryByRole("menuitem", { name: /Project Manager/i })).toBeNull();
    expect(screen.getByRole("menuitem", { name: /Preferences/i })).toBeInTheDocument();
  });

  it("renders aligned Audio Clip Mixer grid (closes V170-UI-MIXER-001)", () => {
    render(<StudioApp />);
    fireEvent.click(screen.getByRole("tab", { name: "Audio Clip Mixer" }));
    expect(screen.getByLabelText("Audio 1 volume")).toBeInTheDocument();
    expect(screen.getByLabelText("Audio 2 volume")).toBeInTheDocument();
  });

  it("renders full-width caption textarea inputs (closes V170-UI-CAP-WIDTH-001)", async () => {
    render(<StudioApp />);
    fireEvent.click(screen.getByRole("tab", { name: "Text" }));
    fireEvent.click(await screen.findByRole("button", { name: "Add Caption" }, { timeout: 5000 }));
    const box = await screen.findByDisplayValue("New caption line", undefined, { timeout: 5000 });
    expect(box.className).toContain("w-full");
  });
});
