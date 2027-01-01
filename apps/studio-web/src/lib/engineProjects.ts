import { isTauriRuntime } from "./ipc";

interface ProjectSummary {
  id: string;
  name: string;
  revision: string;
}

export interface CommittedProjectPage {
  items: Array<ProjectSummary>;
  hasMore: boolean;
}

let browserBearer: string | null = null;
let pairing: Promise<void> | null = null;
let pairingGeneration = 0;

export function pairBrowserEngine(proof: string): Promise<void> {
  browserBearer = null;
  const generation = ++pairingGeneration;
  pairing = (async () => {
    try {
      const response = await fetch("/api/v1/pairing/exchange", {
        method: "POST",
        headers: { "Content-Type": "application/json" },
        body: JSON.stringify({ proof }),
        credentials: "omit",
        redirect: "error",
        cache: "no-store",
      });
      if (!response.ok) {
        return;
      }
      const value: unknown = await response.json();
      if (
        generation === pairingGeneration &&
        typeof value === "object" &&
        value !== null &&
        "bearer" in value &&
        typeof value.bearer === "string" &&
        value.bearer.length > 0
      ) {
        browserBearer = value.bearer;
      }
    } catch {
      // Never expose pairing proofs or bearer values in UI diagnostics.
    }
  })();
  return pairing;
}

export async function readCommittedProjects(): Promise<CommittedProjectPage> {
  const params = { limit: 32 };
  let response: unknown;
  if (isTauriRuntime()) {
    const { invoke } = await import("@tauri-apps/api/core");
    response = await invoke("studio_command", { commandId: "projects.list", payload: params });
  } else {
    await pairing;
    if (!browserBearer) {
      throw new Error("Pair this browser with the local engine to read committed projects.");
    }
    const requestBearer = browserBearer;
    const request = await fetch("/api/v1/commands", {
      method: "POST",
      headers: {
        "Content-Type": "application/json",
        Authorization: `Bearer ${requestBearer}`,
      },
      body: JSON.stringify({
        api_version: 1,
        request_id: crypto.randomUUID(),
        command: { id: "projects.list", version: 1 },
        params,
      }),
      credentials: "omit",
      redirect: "error",
      cache: "no-store",
    });
    if (request.status === 401) {
      if (browserBearer === requestBearer) {
        browserBearer = null;
      }
      throw new Error("Browser pairing expired or was revoked. Pair again from the local engine.");
    }
    if (!request.ok) {
      throw new Error("The engine rejected the committed project request.");
    }
    response = await request.json();
    if (browserBearer !== requestBearer) {
      throw new Error("Browser pairing changed while the project request was in flight.");
    }
  }
  if (
    typeof response !== "object" ||
    response === null ||
    !("ok" in response) ||
    response.ok !== true ||
    !("result" in response) ||
    typeof response.result !== "object" ||
    response.result === null ||
    !("items" in response.result) ||
    !Array.isArray(response.result.items)
  ) {
    throw new Error("The engine did not confirm a committed project page.");
  }
  const page = response.result;
  const items = response.result.items.map((item: unknown) => {
    if (
      typeof item !== "object" ||
      item === null ||
      !("id" in item) ||
      typeof item.id !== "string" ||
      !("name" in item) ||
      typeof item.name !== "string" ||
      !("revision" in item) ||
      typeof item.revision !== "string"
    ) {
      throw new Error("The engine returned an invalid committed project entry.");
    }
    return { id: item.id, name: item.name, revision: item.revision };
  });
  return { items, hasMore: "next_cursor" in page && typeof page.next_cursor === "string" };
}
