# Agent and MCP compatibility

This document defines the wire limits, protocol versions, error codes, and surface parity guarantees for Numera Wiz v1.1.0.

## MCP protocol versions

Numera Wiz uses `rmcp` `3.11.0` (`transport-io` and `transport-streamable-http-server`). The server advertises two protocol versions in `apps/numera-wiz/src/mcp.rs`:

- `2025-11-25` (`ProtocolVersion::V_2025_11_25`)
- `2026-07-28` (`ProtocolVersion::V_2026_07_28`)

Server capabilities:

- `tools` enabled (paginated discovery and execution)
- `resources` enabled (authorized verified artifacts)

Legacy HTTP session mode (`Mcp-Session-Id`) is disabled on the loopback HTTP server; passing `Mcp-Session-Id` returns HTTP `400`.

## Byte budgets and pagination

| Limit | Value | Source |
| --- | --- | --- |
| `MAX_COMMAND_BYTES` | `1,048,576` bytes (1 MiB) | `crates/nw-domain/src/commands.rs` |
| `MAX_RESULT_BYTES` | `262,144` bytes (256 KiB) | `crates/nw-domain/src/commands.rs` |
| `TOOL_PAGE_BYTES` | `MAX_RESULT_BYTES - 1024` (261,120 bytes) | `apps/numera-wiz/src/mcp.rs` |
| Pairing body limit | `16,384` bytes (16 KiB) | `apps/numera-wiz/src/server/browser.rs` |
| `tools/list` cursor prefix | `tools-v1-<offset>` | `apps/numera-wiz/src/mcp.rs` |
| `resources/list` page size | `64` items | `apps/numera-wiz/src/mcp.rs` |
| Effect catalog `list` limit | Default `50`, max `100` | `crates/nw-domain/src/effect_catalog/mod.rs` |
| Effect parameter overrides | Max `32` keys, max `64` chars/key, `|value| <= 1,000,000` | `crates/nw-domain/src/effect_catalog/mod.rs` |

Every `tools/list` response checks its serialized JSON envelope size before returning. Clients must follow `nextCursor` until it is omitted; never assume the entire tool list fits in page 1.

## Schema versions and request envelope

- Canonical request envelopes carry `api_version: 1`, `request_id` (max `128` bytes), `command` (`id` + `version`), and `params`.
- Unknown fields are rejected (`#[serde(deny_unknown_fields)]`).
- Durable mutations accept `replay_scope` and `idempotency_key` inside the canonical envelope (or under `context` in MCP tool calls).
- Registry changes are fingerprinted via `commands::registry_fingerprint()` so Desktop GUI, Web WASM, CLI, and MCP clients can detect version drift immediately.

## CLI exit codes and error code mapping

Synchronous CLI commands exit with `0` on success and map typed `DomainError` codes to stable exit codes (`2` through `10`) in `crates/nw-domain/src/lib.rs`:

| Exit code | Meaning | Domain error codes |
| --- | --- | --- |
| `0` | Success | None |
| `2` | Invalid input or unsupported request shape | `VALIDATION_ERROR`, `INVALID_RANGE`, `UNSUPPORTED_VERSION`, `UNKNOWN_COMMAND`, `INVALID_TIME`, `INVALID_IDENTITY`, `INVALID_ACCEPTANCE`, `INVALID_RECORD`, `INVALID_MIGRATION_PLAN`, `BATCH_REJECTED`, `FOLDER_INTAKE_INCOMPLETE`, `FOLDER_INTAKE_FAILED`, `FOLDER_EMPTY`, `UNRESOLVED_SOURCE_INDEX`, `SOURCE_OUTPUT_ALIAS`, `VIDEO_REQUIRED`, `INCOMPATIBLE_PRESERVATION`, `CONTAINER_CHANGE_REQUIRED` |
| `3` | Missing object, component, or unsupported capability | `CAPABILITY_UNAVAILABLE`, `UNSUPPORTED_MEDIA_SETTINGS`, `UNSUPPORTED_AUDIO_LAYOUT`, `UNSUPPORTED_AUDIO_TRACK`, `UNSUPPORTED_REGISTERED_INPUT`, `SOURCE_CLOCK_REVIEW_REQUIRED`, `UNSUPPORTED_COLOR_PRECISION`, `UNSUPPORTED_LAYERING`, `UNSUPPORTED_OVERLAP`, `COMPONENT_UNAVAILABLE`, `CONTAINER_UNQUALIFIED`, `INPUT_ROUTE_REQUIRED`, `NATIVE_PATH_UNAVAILABLE`, `DATA_ROOT_UNAVAILABLE`, `NATIVE_IDENTITY_UNAVAILABLE`, `NATIVE_FILE_TIMES_UNAVAILABLE`, `PUBLICATION_CLAIM_UNAVAILABLE`, `PUBLICATION_UNAVAILABLE`, `PROCESS_ISOLATION_UNAVAILABLE`, `PROFILE_NOT_FOUND`, `OBJECT_NOT_FOUND`, `ARTIFACT_UNAVAILABLE`, `FRAME_UNAVAILABLE`, `INGEST_NOT_FOUND`, `INGEST_NOT_READY`, `STORE_SCHEMA_UNSUPPORTED`, `STORE_VERSION_UNSUPPORTED`, `STORE_RECOVERY_REQUIRED`, `MIGRATION_NOT_REQUIRED` |
| `4` | Conflict, stale state, or busy owner | `IDEMPOTENCY_CONFLICT`, `OBJECT_CONFLICT`, `OUTPUT_COLLISION`, `SOURCE_CHANGED`, `ARTIFACT_CHANGED`, `TARGET_CHANGED`, `COMPONENT_CHANGED`, `STALE_REVISION`, `STALE_JOB_STATE`, `PLAN_EXPIRED`, `INVALID_PLAN`, `FOLDER_SNAPSHOT_MISMATCH`, `INVALID_JOB_TRANSITION`, `CANCELLATION_TOO_LATE`, `OWNER_BUSY`, `STORE_COPY_CONFLICT`, `PUBLICATION_BUSY`, `PRINCIPAL_CHANGED`, `OWNER_IDENTITY_CONFLICT`, `OWNER_VERSION_CONFLICT`, `LOG_FILE_UNOWNED` |
| `5` | Authentication, authorization, or replay policy failure | `AUTHENTICATION_REQUIRED`, `PERMISSION_DENIED`, `PATH_DENIED`, `INPUT_DENIED`, `PUBLICATION_DENIED`, `INSECURE_DATA_ROOT`, `REPLAY_SCOPE_INVALID`, `REPLAY_SCOPE_EXPIRED`, `RECEIPT_RESULT_RESTRICTED`, `CLOCK_ROLLBACK` |
| `6` | Internal or unclassified failure | Any other typed error code (fallback) |
| `7` | Cancelled | `CANCELLED` |
| `8` | Transport or owner lifecycle error | `TRANSPORT_ERROR`, `OWNER_START_TIMEOUT`, `OWNER_STOPPING` |
| `9` | Partial batch failure | `PARTIAL_BATCH_FAILURE` |
| `10` | Resource or storage exhaustion | `RESOURCE_LIMIT`, `SCRATCH_EXHAUSTED`, `OUTPUT_STORAGE_FULL` |

Every error object carries `{ "code": "...", "message": "...", "field": "..."?, "retryable": bool }`.

## Four-surface parity guarantee

Per [ADR-0001](../adr/0001-surface-parity-gui-web-cli-mcp.md):

- Desktop GUI (`Numera-Wiz`), Web WASM (`Numera-Wiz serve` / `Numera-Wiz-v1.1.0-web.zip`), headless CLI (`Numera-Wiz-cli`), and MCP (`bridge` stdio/HTTP) all execute against the exact same `ACTIVE_COMMANDS` registry and owner service.
- `apps/numera-wiz/src/parity_tests.rs` checks in CI that:
  - Every `ACTIVE_COMMANDS` entry is unique and has a descriptor.
  - All `407` canonical donor operations are registered.
  - All `481` Annex B effect catalog entries match across surfaces.
- Plan hashes, replay scopes, and `redb` job states are identical whether invoked from a button click, browser tab, shell script, or MCP tool call.

## Supported platforms

- Windows x64, Windows ARM64
- Linux x64, Linux ARM64
- macOS is not shipped in v1.1.0.
