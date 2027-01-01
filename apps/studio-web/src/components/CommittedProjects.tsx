"use client";

import { useState } from "react";
import { readCommittedProjects } from "@/lib/engineProjects";
import type { CommittedProjectPage } from "@/lib/engineProjects";

export function CommittedProjects() {
  const [page, setPage] = useState<CommittedProjectPage | null>(null);
  const [loading, setLoading] = useState(false);
  const [error, setError] = useState<string | null>(null);

  async function refresh() {
    setLoading(true);
    setPage(null);
    setError(null);
    try {
      setPage(await readCommittedProjects());
    } catch {
      setError(
        "Committed projects could not be read. Connect the local engine or pair this browser, then retry.",
      );
    } finally {
      setLoading(false);
    }
  }

  return (
    <section
      aria-label="Committed projects"
      className="space-y-2 rounded-lg border p-4 text-[12px]"
      style={{ backgroundColor: "var(--nw-surface-1)", borderColor: "var(--nw-border)" }}
    >
      <div className="flex items-center justify-between gap-2">
        <h2 className="font-semibold">Committed projects in engine</h2>
        <button
          type="button"
          onClick={() => void refresh()}
          disabled={loading}
          className="rounded border px-2 py-1 disabled:opacity-50"
          style={{ borderColor: "var(--nw-border)" }}
        >
          {loading ? "Loading…" : "Refresh projects"}
        </button>
      </div>
      <p style={{ color: "var(--nw-muted)" }}>
        Read-only engine inventory. These projects are not yet bound to the export form.
      </p>
      {error ? <p role="alert">{error}</p> : null}
      {page ? (
        page.items.length === 0 ? (
          <p>No readable committed projects.</p>
        ) : (
          <ul>
            {page.items.map((project) => (
              <li key={project.id}>
                {project.name} · Revision {project.revision}
              </li>
            ))}
          </ul>
        )
      ) : null}
      {page?.hasMore ? <p>Showing first 32 readable projects.</p> : null}
    </section>
  );
}
