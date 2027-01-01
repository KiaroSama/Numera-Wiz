import { fireEvent, render, screen, within } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import { invoke } from "@tauri-apps/api/core";
import { StudioApp } from "@/components/StudioApp";
import { studioCommand } from "@/lib/ipc";

vi.mock("@tauri-apps/api/core", () => ({ invoke: vi.fn() }));

afterEach(() => {
  delete window.__TAURI_INTERNALS__;
  vi.resetAllMocks();
});

describe("Export request confirmation", () => {
  it("does not mistake a rejected domain response for acceptance", async () => {
    window.__TAURI_INTERNALS__ = {};
    vi.mocked(invoke).mockResolvedValue({ ok: false, error: { code: "UNKNOWN_COMMAND" } });
    expect(await studioCommand("media.export")).toBe(false);
    vi.mocked(invoke).mockResolvedValue({ ok: true });
    expect(await studioCommand("media.export")).toBe(true);
  });

  it("does not create a queue entry or claim a start without a backend", async () => {
    render(<StudioApp />);
    fireEvent.click(screen.getByRole("button", { name: "Export" }));
    const panel = await screen.findByRole("main", { name: "Export studio" });
    fireEvent.click(within(panel).getByRole("button", { name: "Export" }));
    expect(await screen.findByRole("alert")).toHaveTextContent("No export job was confirmed");
    expect(screen.getByText("Queue (0)")).toBeInTheDocument();
    expect(screen.getByText("Export unconfirmed: Main Edit")).toBeInTheDocument();
    expect(screen.queryByText("Export started: Main Edit")).not.toBeInTheDocument();
  });
});
