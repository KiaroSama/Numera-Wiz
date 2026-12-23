# FFmpeg Execution Plans

Every media operation in Numera Wiz compiles to an immutable plan before FFmpeg runs. The plan fixes the exact executable identity, input hashes, argv vector, resource budgets, and output verification rules so a human editor or AI agent can inspect the command before committing work.

## Plan lifecycle

1. **Probe inputs:** `ffprobe` extracts container, stream, timebase, color signaling, SAR, and chapter metadata into typed domain structs.
2. **Build plan:** `nw-engine` lowers the requested objective into ordered FFmpeg stages and computes a deterministic SHA-256 `plan_hash` over the canonical plan representation.
3. **Inspect before running:** Desktop GUI, Web WASM, `Numera-Wiz-cli`, and MCP all expose the exact `argv` array, stage notes, GPU/CPU selection, and expected output constraints before execution.
4. **Submit with binding:** Job submission requires the matching `plan_hash`, `replay_scope`, and `idempotency_key`. Any parameter or input drift invalidates the hash and rejects execution.
5. **Verify and publish:** Outputs render to a staging location first. Only after container, stream-count, and digest checks pass does the engine publish to the final destination.

## Pre-execution argv inspection

- Arguments pass directly as a structured vector to `std::process::Command` / `tokio::process::Command` without a shell wrapper.
- Filter expressions are strictly single-line with control characters, newlines, and NUL bytes stripped (`sanitize_chain` in `crates/nw-engine/src/effect_lowering/mod.rs`).
- Effect option values escape `\`, `'`, `:`, `,`, `;`, `[`, and `]` via `escape_filter_value` (`crates/nw-engine/src/mandate_media/audio_mix.rs`) to block filtergraph injection.
- Secrets, access tokens, and unrelated host paths never appear in argv or redacted logs.

## Stream copy vs. encode decisions

| Objective | Preferred path | When re-encode is required |
| --- | --- | --- |
| Remux / MuxCls cleanup (`streams.clean`) | Stream copy (`-c copy`) | Container cannot carry a selected codec, or subtitle/audio metadata rewrite needs transcoding |
| Trim on GOP boundaries | Copy when keyframe-aligned | Frame-accurate trim or active video/audio filters |
| Effect, color, transition, or burn-in | Encode with objective-matched profile | Always required when pixel or sample graphs run |
| Lossless intermediate / archive check | FFV1 with `+bitexact` tags | Never uses lossy presets for reference masters |

Automatic GPU selection prefers `CUDA`/`NVENC`, `Vulkan Video`, `AMD AMF`, `Intel QSV`, `VAAPI`, or `D3D11VA` when the route satisfies the objective and device claims. Otherwise the planner selects CPU and records an explicit `fallback_reason`.

## Timestamp, color, and audio policies

- **Time representation:** Timeline edits use exact `Rational` fractions (`crates/nw-domain/src/time.rs`) instead of floating-point seconds to prevent cumulative drift.
- **Color signaling:** Transfers, primaries, matrix coefficients, and sample aspect ratio (SAR) are preserved on copy and carried explicitly when re-encoding.
- **FFV1 reproducibility:** Reference and archival FFV1 stages apply `+bitexact` flags so repeated runs produce reproducible headers and frames without non-deterministic encoder metadata.
- **Skip Samples handling:** Opus and AAC priming/padding metadata (`Skip Samples` side data) is checked during audio-track verification and trimming so decoded durations stay aligned with container expectations.

## `streamhash` v1 and v2 verification

`crates/nw-engine/src/streamhash.rs` parses SHA-256 checksums produced by FFmpeg's `streamhash` muxer across both legacy and FFmpeg 9.1 formats:

- **Format v1 (legacy):** lines shaped as `<index>,<kind>,SHA256=<64-hex>`.
- **Format v2 (FFmpeg 9.1 default):** header block (`#format: stream checksums`, `#version: 2`, `#hash: SHA256`, `#media_type <i>: <type>`) followed by `<i>, <size>, <hex>` data rows.

Empty-stream SHA-256 (`e3b0c442...`) and malformed or mismatched stream counts are rejected instead of treated as passes.

## FFmpeg 9.1 compatibility

Release archives bundle and SHA-256-pin FFmpeg `9.1` (`n9.1-56-ge31618adba`, `FFmpeg-Builds/FFmpeg-Builds` `autobuild-2026-12-23-12-40`) inside `components/` for `windows-x64`, `windows-arm64`, `linux-x64`, and `linux-arm64`. Plans fingerprint the active `ffmpeg` and `ffprobe` binaries at startup so upgrades or tampered executables trigger a fresh capability check instead of reusing stale assumptions.
