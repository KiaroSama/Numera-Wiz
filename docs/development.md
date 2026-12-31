# Development Guide

Numera Wiz is a Pure Rust Cargo workspace (`resolver = "3"`, edition `2024`, Rust `1.101.0`) licensed under GPL-3.0-or-later (`LICENSE`). All media processing runs through bundled/pinned FFmpeg `9.1` subprocesses controlled by the Rust engine.

## Spec Kit workflow

Non-trivial changes follow the repository's Spec Kit chain before editing code:

1. Read existing specs under `specs/` and `.specify/` plus relevant ADRs (`docs/adr/`).
2. Complete `specify` -> `clarify` -> `plan` -> `tasks` -> `analyze` with concrete acceptance criteria on disk.
3. Implement strictly within `speckit-implement` and run `speckit-converge` when reconciling remaining tasks.
4. Keep small typo fixes or read-only reviews lightweight (exempt from full chain).

## Workspace crates

| Crate / App | Responsibility |
| --- | --- |
| `crates/nw-domain` | Pure types, `ACTIVE_COMMANDS` registry, effect catalog (481 entries), interchange contracts, schemas, GPU policy, validation |
| `crates/nw-platform` | OS locking (`fs2`), private file reads, process supervision, rotating `owner.jsonl` logger |
| `crates/nw-engine` | FFmpeg/ffprobe 9.1 probing, plan hashing, `effect_lowering`, `gpu_accel`, `streamhash`, `mandate_media`, execution |
| `crates/nw-store` | `redb 5.0.1` durable storage, transactions, replay/idempotency records, generations, migrations |
| `crates/nw-service` | Local owner service, authorization, atomic mandate JSON state, project revisions, jobs, batches |
| `apps/studio-web` | Shared `Tauri v2 + Next.js 16 + `wgpu 31` Studio GUI compiled for both native desktop and `static export (`out/`)` |
| `apps/numera-wiz` | Composition root building `Numera-Wiz` (GUI + Web + CLI + MCP) and `Numera-Wiz-cli` (headless CLI + MCP) |
| `xtask` | Build automation: `build-web`, packaging, hygiene checks, release evidence, and security-scan helper |

## File-size ceiling

Source files, tests, and Markdown docs follow a hard **800-line ceiling**. Extract cohesive submodules once a file nears 700 lines instead of letting it grow past 800 lines.

## CI-first testing policy

Full test suites, code coverage (`>85%` target), four-target release builds, and WASM matrix builds run in GitHub Actions (`.github/workflows/ci.yml` and `.github/workflows/release.yml`). Avoid running full release builds or multi-suite benchmarks locally.

## Fast targeted local checks

Before pushing a small focused change, run fast targeted checks in PowerShell 7 (`pwsh`):

```powershell
# Format check
cargo fmt --all -- --check

# Strict clippy warnings-as-errors on workspace targets
cargo clippy --workspace --all-targets -- -D warnings

# Targeted unit tests for the touched crate
cargo test -p nw-domain effect_catalog
cargo test -p nw-engine effect_lowering
```

Clean only targeted build artifacts if needed (never bare `cargo clean` when sharing caches).

## Mandatory pre-push security gate

Before pushing any commit:

1. Run **both** `Semgrep` and `Snyk` scans across touched code/dependencies/secrets and fix every valid finding.
2. Confirm `Gitleaks` is enabled and passes green on push (`.github/workflows/gitleaks.yml`).
3. Ensure commit author/committer email uses the repository owner identity and no secrets, `.ai/`, or build artifacts are staged.
4. Watch the exact-SHA CI run to completion and verify all required checks and live badges turn green.

## Adding new commands or effects

See [extensions.md](extensions.md) for the exact cross-crate checklist, including `parity_tests.rs` enforcement.
