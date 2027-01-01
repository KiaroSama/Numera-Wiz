import { fireEvent, render, screen } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import { invoke } from "@tauri-apps/api/core";
import { StudioApp } from "@/components/StudioApp";
import { pairBrowserEngine, readCommittedProjects } from "@/lib/engineProjects";

vi.mock("@tauri-apps/api/core", () => ({ invoke: vi.fn() }));

const page = {
  ok: true,
  result: {
    items: [{ id: "real-project", name: "Committed fixture", revision: "7" }],
    next_cursor: "next-page",
  },
};

afterEach(() => {
  delete window.__TAURI_INTERNALS__;
  window.history.replaceState(null, "", "/");
  vi.unstubAllGlobals();
  vi.resetAllMocks();
});

describe("Committed projects transport", () => {
  it("reads native project inventory through the existing read-only command", async () => {
    window.__TAURI_INTERNALS__ = {};
    vi.mocked(invoke).mockResolvedValue(page);
    expect(await readCommittedProjects()).toEqual({ items: page.result.items, hasMore: true });
    expect(invoke).toHaveBeenCalledWith("studio_command", {
      commandId: "projects.list",
      payload: { limit: 32 },
    });
    vi.mocked(invoke).mockResolvedValue({ ok: false });
    await expect(readCommittedProjects()).rejects.toThrow("did not confirm");
  });

  it("exchanges the one-use proof and shows real paired project inventory without storing secrets", async () => {
    const fetchMock = vi
      .fn()
      .mockResolvedValueOnce({ ok: true, json: async () => ({ bearer: "synthetic-test-bearer" }) })
      .mockResolvedValueOnce({ ok: true, json: async () => page })
      .mockResolvedValueOnce({ ok: false, status: 401 });
    vi.stubGlobal("fetch", fetchMock);
    window.history.replaceState(null, "", "/#pair=synthetic-proof");
    render(<StudioApp />);
    expect(window.location.hash).toBe("");
    fireEvent.click(screen.getByRole("button", { name: "Export" }));
    fireEvent.click(await screen.findByRole("button", { name: "Refresh projects" }));
    expect(await screen.findByText("Committed fixture · Revision 7")).toBeInTheDocument();
    expect(fetchMock.mock.calls[0]?.[0]).toBe("/api/v1/pairing/exchange");
    expect(fetchMock.mock.calls[1]?.[0]).toBe("/api/v1/commands");
    expect(fetchMock.mock.calls[1]?.[1].headers.Authorization).toBe("Bearer synthetic-test-bearer");
    expect(JSON.parse(fetchMock.mock.calls[1]?.[1].body)).toMatchObject({
      api_version: 1,
      command: { id: "projects.list", version: 1 },
      params: { limit: 32 },
    });
    expect(fetchMock.mock.calls[1]?.[1].redirect).toBe("error");
    expect(JSON.stringify(window.localStorage)).not.toContain("synthetic-test-bearer");
    expect(JSON.stringify(window.sessionStorage)).not.toContain("synthetic-test-bearer");
    fireEvent.click(screen.getByRole("button", { name: "Refresh projects" }));
    expect(await screen.findByRole("alert")).toHaveTextContent("could not be read");
    expect(screen.queryByText("Committed fixture · Revision 7")).not.toBeInTheDocument();
    await expect(readCommittedProjects()).rejects.toThrow("Pair this browser");
    expect(fetchMock).toHaveBeenCalledTimes(3);
  });

  it("rejects an old project response after the browser pairs again", async () => {
    let finish!: (response: unknown) => void;
    const deferred = new Promise((resolve) => {
      finish = resolve;
    });
    const fetchMock = vi
      .fn()
      .mockResolvedValueOnce({ ok: true, json: async () => ({ bearer: "old-fixture" }) })
      .mockReturnValueOnce(deferred)
      .mockResolvedValueOnce({ ok: true, json: async () => ({ bearer: "new-fixture" }) });
    vi.stubGlobal("fetch", fetchMock);
    await pairBrowserEngine("old-proof");
    const request = readCommittedProjects();
    await Promise.resolve();
    await pairBrowserEngine("new-proof");
    finish({ ok: true, json: async () => page });
    await expect(request).rejects.toThrow("pairing changed");
  });

  it("does not query the engine after failed browser pairing", async () => {
    const fetchMock = vi.fn().mockResolvedValue({ ok: false, status: 401 });
    vi.stubGlobal("fetch", fetchMock);
    await pairBrowserEngine("expired-proof");
    await expect(readCommittedProjects()).rejects.toThrow("Pair this browser");
    expect(fetchMock).toHaveBeenCalledTimes(1);
  });
});
