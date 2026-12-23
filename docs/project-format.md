# Project Format and Durable Storage

Numera Wiz persists project edits, execution plans, idempotency records, and job history inside `--data-dir` on a local writable filesystem (NTFS on Windows, ext4 on Linux). Overlay and network filesystems that lack durable locking fail startup with `RESTORATION_UNAVAILABLE`.

## `redb 5.0.1` durable store

`crates/nw-store` uses `redb = "=5.0.1"` (`Cargo.toml`) for single-file ACID local storage:

- **Tables and modules:** projects (`projects.rs`), execution records (`records.rs`, `media_execution.rs`, `media_execution_v2.rs`), generations (`generations.rs`, `media_generations.rs`, `media_generations_v2.rs`), profiles (`profiles.rs`), promotions (`promotions.rs`), restorations (`restorations.rs`), and migrations (`migrations.rs`).
- **Concurrency and locking:** `fs2` coordinates process ownership over the data directory so two owner daemons cannot corrupt the same store simultaneously.
- **Replay safety:** Lost-response replay and idempotency records commit atomically alongside the state transition they protect.

## Atomic mandate JSON state files

Extended studio workspace, audio, and visual mandate records persist in three atomic JSON state files inside `--data-dir` (`crates/nw-service/src/runtime/mandate/`):

| File | Owner module | Contents |
| --- | --- | --- |
| `mandate-app-state.json` | `app_workspace/mod.rs` | Workspace layouts, window state, shortcut presets, and app preferences |
| `mandate-audio-state.json` | `mandate/mod.rs` | Audio mixer DAGs, buses, sends, automation keyframes, loudness profiles, captions, and transcripts |
| `mandate-visual-state.json` | `mandate/mod.rs` | Visual effects, masks, graphics, multicam angles, and analysis metadata |

Updates serialize to a temporary sibling file and atomically replace the target so crashes never leave half-written JSON.

## Identifiers, exact time, and revision concurrency

- **Entity IDs:** Stable UUID v4 identifiers (`uuid = "1.30.0"`, `EntityId`, `ProjectId`) keep clips, tracks, sequences, bins, and assets distinct across renames and interchange imports.
- **Exact `Rational` time:** Clip bounds, trims, transitions, and marker positions store exact numerator/denominator fractions (`crates/nw-domain/src/time.rs`) instead of floating-point seconds.
- **Optimistic revision concurrency:** Mutating commands accept `project.expected_revision` inside the canonical request envelope (`crates/nw-domain/src/commands.rs`). Stale revisions fail with a conflict error instead of silently overwriting newer edits.

## Unknown-data preservation

Forward compatibility relies on keeping unrecognized fields intact during reads and migrations when upgrading store generations, and rejecting duplicate JSON object keys on command ingress (`crates/nw-domain/src/commands/json_wire.rs`). Strict request DTOs use `#[serde(deny_unknown_fields)]` so typos never vanish silently.

## Journal, checkpoints, recovery, and rollback

- **Generations and snapshots:** Store upgrades record generation metadata (`crates/nw-store/src/generations.rs`) before migrating tables so prior package versions remain distinguishable.
- **Checkpoints and undo:** Project edits emit reversible history entries (`projects.undo`, `projects.redo`, `projects.revert`) backed by atomic `redb` write transactions.
- **Startup self-repair:** When a packaged executable in `components/` is damaged on disk, startup detects the mismatch and restores it from the verified release payload before serving media commands.
- **Rollback:** Restorations (`crates/nw-store/src/restorations.rs`) and promotions (`maintenance.promotion.restore.{plan,accept,inspect}`) let operators inspect and roll back promoted media or state without discarding audit evidence.
