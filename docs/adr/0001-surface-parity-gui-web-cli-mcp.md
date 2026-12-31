# ADR-0001: Permanent four-surface parity across GUI, Web, CLI, and MCP

- **Status:** Accepted
- **Date:** 2026-12-23
- **Requirement:** #26 (permanent parity and dedicated agent binary)

## Context

Numera Wiz exposes media inspection, FFmWiz F01-F15 workflows, MuxCls stream cleanup, and NLE timeline editing to both human editors and automated coding agents. Previously, one binary (`numera-wiz`) handled every role and documentation drifted toward treating GUI, browser, CLI, and MCP as separate surfaces. Automated agents also needed a headless executable that never opens a desktop window and prints help when called with no arguments.

## Decision

Numera Wiz ships three synchronized deliverables built from one Pure Rust workspace:

1. **Main binary — `Numera Wiz` (`Numera Wiz.exe` on Windows):** Desktop Studio GUI (`Tauri v2 + Next.js 16), embedded offline embedded Web UI UI (`"Numera Wiz" serve`), full CLI, and MCP bridge (`stdio` and loopback Streamable HTTP on port `1578`).
2. **Dedicated agent CLI binary — `Numera-Wiz-cli` (`Numera-Wiz-cli.exe` on Windows):** Headless CLI and MCP bridge only. It never opens a GUI window and prints help text when invoked without a subcommand. Checked-in MCP configs and plugin templates launch `Numera-Wiz-cli` by default.
3. **Standalone embedded Web UI bundle (`Numera-Wiz-v2.0.0-web.zip`):** Browser edition compiled from the exact same `apps/studio-web` crate and paired with the local owner API.

### Permanent parity rule

Desktop GUI, embedded Web UI, `Numera-Wiz-cli`, and MCP **must stay 100% synchronized**. Any feature added, changed, or removed on one surface must ship on all four surfaces in the same change.

No surface may add private logic, bypass the owner service, or invent commands absent from the shared registry.

### Mechanical enforcement

- **Single command registry:** `ACTIVE_COMMANDS` in `nw-domain` / `nw-service` is the sole definition of command IDs, schemas, state classes, and access requirements across all four surfaces.
- **Automated CI check:** `apps/numera-wiz/src/parity_tests.rs` verifies in CI that the GUI, Web UI, CLI, and MCP adapters stay aligned with `ACTIVE_COMMANDS`.

## Consequences

- Human users and agents operate on the same command contracts, plan hashes, replay scopes, and `redb` job store.
- Agents can invoke `Numera-Wiz-cli` directly from a shell or configure it as an MCP `stdio` server without pulling in display initialization.
- Portable release archives ship both `bin/Numera Wiz[.exe]` and `bin/Numera-Wiz-cli[.exe]`; standalone CLI archives ship only `Numera-Wiz-cli[.exe]`; the web archive ships the static WASM bundle.
- Every pull request that changes behavior must update the shared registry, all four surfaces, and `parity_tests.rs` together.
