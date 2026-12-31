# Architecture

Numera Wiz is organized as a single Pure Rust Cargo workspace (`resolver = "3"`, edition `2024`, Rust `1.101.0`). All media decoding, probing, filtering, remuxing, and encoding run in external FFmpeg and ffprobe subprocesses controlled by the Rust engine.

## Workspace crate boundaries

| Crate / Path | Role | Key boundaries |
| --- | --- | --- |
| [crates/nw-domain](../crates/nw-domain) | Domain types, command registry, schemas, access grants, and validation | Pure data and contracts; no OS or subprocess I/O |
| [crates/nw-platform](../crates/nw-platform) | OS filesystem locking, private file reads, process supervision, and logging | Isolates Windows/Linux differences and rotating `owner.jsonl` writer |
| [crates/nw-engine](../crates/nw-engine) | FFmpeg/ffprobe inspection, MuxCls rule planning, GPU/CPU profile lowering, and execution | Spawns bounded subprocesses; verifies outputs before publication |
| [crates/nw-store](../crates/nw-store) | Durable local state powered by `redb` (`5.0.1`) | Atomic transactions, replay/idempotency records, generations, and migrations |
| [crates/nw-service](../crates/nw-service) | Local owner service, access enforcement, project revisions, plans, jobs, and batches | Single authoritative execution port used by every surface |
| [crates/nw-gpu](../crates/nw-gpu) | Native `wgpu 31` (`DX12` / `Vulkan`) surface, 6-section WGSL shader, BT.709 scopes, demo scene generator, and picture mailbox | Hardware `surface` feature separated from CPU-only unit-testable core |
| [apps/studio-web](../apps/studio-web) | Next.js 16 + strict TypeScript + Tailwind CSS v4 Studio frontend (static export to `out/`) | Linted with `Oxlint` + `@cloudflare/oxlint-config` and formatted with `Oxfmt` |
| [apps/numera-wiz](../apps/numera-wiz) | Composition binaries: `Numera-Wiz` (Tauri v2 Desktop Studio + embedded static UI + CLI + MCP) and `Numera-Wiz-cli` (headless CLI + MCP) | Thin adapter over `nw-service`, `nw-gpu`, and `studio-web`; verified by `parity_tests.rs` |
| [xtask](../xtask) | Build, static UI bundling (`apps/studio-web/out` -> `target/web-ui`), packaging, research checks, and `security-scan` Gitleaks helper | Repository automation kept in Rust |

## Permanent four-surface parity

Desktop Studio, embedded Web UI, `Numera-Wiz-cli`, and MCP **must stay 100% synchronized** ([ADR-0001](adr/0001-surface-parity-gui-web-cli-mcp.md)). Every feature added, changed, or removed on one surface must ship on all four surfaces in the same change.

Every surface reads from `ACTIVE_COMMANDS` in `nw-domain` / `nw-service` and routes through the same local owner port. `apps/numera-wiz/src/parity_tests.rs` enforces this alignment in CI.

1. **Desktop Studio (`Numera-Wiz`):** Tauri v2 frameless window embedding `apps/studio-web/out` over a native `wgpu 31` child surface (`DX12` default on Windows, switchable to `Vulkan`).
2. **Embedded Web UI (`Numera-Wiz serve` or `Numera-Wiz-v2.1.0-web.zip`):** the same static Next.js export served from `127.0.0.1:1578` with one-use `#pair=` pairing.
3. **CLI (`Numera-Wiz-cli` or `Numera-Wiz`):** headless typed subcommands (`media`, `projects`, `sequences`, `clips`, `tracks`, `markers`, `timeline`, `assets`, `streams`, `plans`, `jobs`, `batches`, `logs`, `agents`, `access`, `doctor`) plus canonical `request --file` or stdin JSON. `Numera-Wiz-cli` never opens a GUI window and prints help when called with no subcommand.
4. **MCP (`stdio` and loopback HTTP port `1578`):** `Numera-Wiz-cli bridge --transport stdio` using `rmcp` (`3.11.0`) with clean protocol stdout and stderr diagnostics, or loopback `127.0.0.1:1578/mcp` via `axum` (`0.8.9`) requiring exact `Host`/`Origin` checks and an owner-issued scoped bearer token.

Because discovery, schemas, access checks, plan hashes, and job records live in the shared core, a command behaves identically whether triggered from a button, web browser, terminal script, or MCP client.

## Execution model and GPU fallback policy

1. **Probe and plan:** commands register inputs, inspect streams via `ffprobe`, and return an immutable plan with a deterministic SHA-256 hash before changing media.
2. **Submit and verify:** job submission requires the matching plan hash, replay scope, and idempotency key. Outputs are staged and checked against expected container, stream, and digest rules before publication.
3. **GPU-first execution with automatic CPU fallback:** the unified `gpu_accel` module detects and runtime-probes `CUDA`/`NVENC`, `Vulkan Video`, `AMD AMF`, `Intel QSV`, `VAAPI`, and `D3D11VA` backends, keeping frames resident in VRAM (`-hwaccel_output_format`, `-extra_hw_frames`) across coalesced GPU filters (`*_cuda`, `*_vulkan`, `*_vaapi`, `*_qsv`, `*_opencl`, `libplacebo`) and tuned encoders (`p1..p7`, `ull`/`hq`, AQ, lookahead, multipass, `async_depth`). Playback, raw frame preview, contact sheets, scene analysis, browser fMP4 previews, and video exports automatically fall back to CPU whenever a host lacks a verified GPU or a hardware stage fails, recording the exact `fallback_reason`. The desktop Studio runs a Tauri v2 shell hosting the Next.js 16 static UI over a native `wgpu 31` child surface (`DirectX 12` default on Windows for hardware swapchain output and NVIDIA Overlay detection, runtime-switchable to `Vulkan`). Reviewed strict NVIDIA profiles (`h264_nvenc`, `hevc_nvenc` Main/Main10, `av1_nvenc` Main/Main10, CUDA transpose) remain pinned to their admitted device claims and pixel/bit-depth limits. `gpu.status`, `gpu.configure`, and `gpu.benchmark` stay synced across GUI, Web, `Numera-Wiz-cli`, and MCP.

## Durable state and logging

- **State database:** `nw-store` persists projects, assets, plans, jobs, batches, profiles, and replay ledgers in `redb` inside `--data-dir` on NTFS (Windows) or ext4 (Linux).
- **Single writer:** root locks enforce one active owner per `--data-dir`; incompatible versions return `OWNER_VERSION_CONFLICT` instead of mutating live data.
- **Logging:** `nw-platform::logging` formats UTC RFC 3339 diagnostics to stderr and writes bounded JSON Lines to `<data-dir>/logs/owner.jsonl` (rotated across 5 files × 2 MiB, 16 KiB per record, 32-record queue). Sensitive field names are redacted to `<redacted>`.

## Workspace safety lints

`Cargo.toml` enforces two workspace-wide lints across every crate:

- `unsafe_code = "deny"` (any audited OS FFI requires a local expectation with its safety contract)
- `clippy::await_holding_lock = "deny"`

All source files follow an 800-line ceiling to keep modules cohesive and reviewable.
