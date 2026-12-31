# Extending Commands and Effects

Every command and media effect in Numera Wiz follows one shared contract across Desktop GUI, embedded Web UI, `Numera-Wiz-cli`, and MCP ([ADR-0001](adr/0001-surface-parity-gui-web-cli-mcp.md)). Never add a private handler or UI-only action.

## Adding a new command

Follow this exact order from domain core to verification:

1. **`crates/nw-domain`:**
   - Define strictly typed input and output structs with `#[serde(deny_unknown_fields)]` and `#[derive(JsonSchema)]`.
   - Validate all strings, numeric ranges, and path/size bounds (respecting `MAX_COMMAND_BYTES = 1 MiB` and `MAX_RESULT_BYTES = 256 KiB`).
   - Register the command descriptor in `crates/nw-domain/src/commands/catalog/{projects,runtime}.rs` or `crates/nw-domain/src/mandate/`, set `StateClass`, and map its result schema in `crates/nw-domain/src/commands/results.rs`.
   - Add the command ID to `ACTIVE_COMMANDS` in `crates/nw-domain/src/commands/catalog.rs`.
   - Define authorization rules in `crates/nw-domain/src/projects/authorization.rs` if privileged.

2. **`crates/nw-engine` (if media/FFmpeg work is involved):**
   - Lower the request into a deterministic plan and structured argv vector (no shell wrapper).
   - Strip control characters and escape filter option values via `escape_filter_value`.
   - Include CPU fallback and explicit `fallback_reason` if a hardware backend is optional.

3. **`crates/nw-service`:**
   - Wire command dispatch inside the local owner service with `Principal` authorization, `expected_revision` checks, and `redb` / atomic mandate JSON persistence as needed.
   - Reuse existing error codes (`VALIDATION_ERROR`, `INVALID_RANGE`, `RESOURCE_LIMIT`, `CAPABILITY_UNAVAILABLE`, etc.).

4. **`apps/studio-web`:**
   - Expose the action in the shared `Tauri v2 + Next.js 16 Studio interface compiled for both desktop and embedded Web UI. Call the owner service using typed requests; never spawn FFmpeg from UI code.

5. **`apps/numera-wiz` (CLI):**
   - Add matching subcommand wiring in `apps/numera-wiz/src/cli_args.rs` and `human/` handlers for both `Numera-Wiz` and `Numera-Wiz-cli`.

6. **`apps/numera-wiz` (MCP):**
   - Confirm `mcp::tool(id)` exposes the command with valid JSON Schema and fits within `MAX_RESULT_BYTES` pagination (`TOOL_PAGE_BYTES = MAX_RESULT_BYTES - 1024`).

7. **`apps/numera-wiz/src/parity_tests.rs`:**
   - Verify uniqueness, descriptor presence, MCP tool exposure, identical `App`/`Cli` subcommand trees, and `commands.list` alignment with `ACTIVE_COMMANDS`.

8. **Docs and tests:**
   - Add focused unit tests covering valid paths, boundary failures, and idempotency/revision behavior.
   - Update relevant manuals under `docs/` and keep every file at or below 800 lines.

## Adding a new effect capability

1. Add the `EffectDescriptor` row in the matching module under `crates/nw-domain/src/effect_catalog/` (`audio_and_clip.rs`, `transitions.rs`, `video_color_light.rs`, `video_blur_key_mask.rs`, `video_geometry_warp.rs`, or `video_generate_other.rs`).
2. Mark exact `EffectDomain`, `EffectDisposition` (`Native`, `Composed`, `Component`, `Application`, or `Unsupported`), `gpu_capable`, `runnable`, and `alternative_hint` (required for `Unsupported`).
3. If runnable and media-backed, add lowering in the matching module under `crates/nw-engine/src/effect_lowering/` using `param`, `param_int`, `param_color_hex`, and `fmt_num`.
4. If a hardware filter equivalent exists in FFmpeg `9.1`, wire it in `crates/nw-engine/src/effect_lowering/gpu_routing.rs`.
5. Update `crates/nw-domain/src/effect_catalog/tests.rs` and `crates/nw-engine/src/effect_lowering/tests.rs` to assert exact catalog counts and balanced, single-line filter output.
6. Update [media/effects.md](media/effects.md) if counts or documented unsupported entries change.

## Verification before push

```powershell
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test -p numera-wiz parity_tests
```
