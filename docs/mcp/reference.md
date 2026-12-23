# MCP reference

Numera Wiz implements the Model Context Protocol using `rmcp` `3.11.0` (`apps/numera-wiz/src/mcp.rs`). It exposes the exact same `ACTIVE_COMMANDS` registry and owner service used by the Desktop GUI, Web WASM UI, and CLI.

## Protocol versions and capabilities

Advertised protocol versions:

- `2025-11-25` (`ProtocolVersion::V_2025_11_25`)
- `2026-07-28` (`ProtocolVersion::V_2026_07_28`)

Enabled capabilities:

- `tools` (paginated discovery and execution)
- `resources` (authorized verified output artifacts)

## Transports

### 1. Stdio (`bridge --transport stdio`)

Default transport for local AI clients. Launch `Numera-Wiz-cli` directly:

```sh
Numera-Wiz-cli --data-dir /absolute/numera-data \
  --access-profile agent \
  bridge --transport stdio
```

- Uses stdin/stdout strictly for JSON-RPC MCP messages.
- Writes all tracing diagnostics to stderr so stdout stays pure.
- Default profile `agent` is discovery-only (`commands.list` and `commands.schema`).
- Pass `--native-owner` (stdio only, conflicts with `--access-profile` and `--token-file`) when the local owner explicitly wants full authority without a named profile.

### 2. Streamable HTTP (`bridge --transport http` or `serve`)

Loopback-only HTTP MCP mounted at `/mcp`:

```sh
Numera-Wiz-cli --data-dir /absolute/numera-data \
  --access-profile operator \
  bridge --transport http --port 1578 --token-file /private/token
```

Default bind address: `http://127.0.0.1:1578/mcp` (change port with `--port <PORT>`).

Security checks on every HTTP request:

- Exact `Host: 127.0.0.1:<port>` match (else `403 HOST_DENIED`).
- Exact `Origin: http://127.0.0.1:<port>` when `Origin` is present (else `403 ORIGIN_DENIED`).
- `Authorization: Bearer <token>` matching the issued scoped token (else `401`).
- Legacy `Mcp-Session-Id` header is rejected with `400` (`with_legacy_session_mode(false)`).
- Request body limit: `1,048,576` bytes (`MAX_COMMAND_BYTES`).

Issue and revoke tokens with:

```sh
Numera-Wiz-cli --data-dir /absolute/numera-data access tokens issue \
  --for-access-profile operator --out /private/token --port 1578
Numera-Wiz-cli --data-dir /absolute/numera-data access tokens revoke \
  --token-id "<token-id>"
```

## Tool discovery (`tools/list`)

Because the full registry exceeds a single response budget, `tools/list` paginates deterministically:

- Cursor prefix: `tools-v1-<offset>`
- Per-page budget: `TOOL_PAGE_BYTES = MAX_RESULT_BYTES - 1024` (`261,120` bytes)
- Envelope verification: every serialized page is measured and verified strictly below `MAX_RESULT_BYTES` (`262,144` bytes).

Clients must loop while `nextCursor` is present, passing `cursor: nextCursor` on the next `tools/list` request.

Each tool's input schema includes an optional `context` object accepting `request_id`, `replay_scope`, and `idempotency_key`.

## Command discovery tools

- `commands.list`: returns registered active commands and metadata.
- `commands.schema`: returns full JSON Schema for a command ID.
- `effects.catalog.list` / `effects.catalog.inspect` / `effects.catalog.plan` / `effects.catalog.apply`: exposes all `481` Annex B effects.
- `gpu.status` / `gpu.configure` / `gpu.benchmark`: exposes multi-vendor GPU status, configuration, and benchmark.

## Artifact resources (`resources/list`)

- `resources/list` queries authorized verified artifacts in pages of `64` items.
- Returns `nextCursor` when additional pages exist.
- Artifact bytes can be read via the HTTP route `GET /api/v1/artifacts/{id}/bytes` with Bearer header authentication and no query parameters.

## Idempotency and replay

For any durable mutation over MCP:

1. Call `access.replay_scope.create` (or use a scope issued by the owner).
2. Attach `replay_scope` and a unique `idempotency_key` in the tool call `context`.
3. On timeout or disconnect, retry with identical tool name, arguments, `replay_scope`, and `idempotency_key` to recover the original receipt instead of duplicating work.
4. Reusing an `idempotency_key` with different parameters returns `IDEMPOTENCY_CONFLICT`.

## Cancellation

Every MCP request passes a child `CancellationToken` into `service.dispatch_cancel(...)`:

- If the MCP client cancels an in-flight request, the handler stops waiting and returns `CANCELLED` (or cancels the child execution when not past its commit cutoff).
- For credential issuance before completion, cancellation returns `CANCELLED: Credential delivery cancelled before issuance`.
- For running background media jobs, call `jobs.cancel` explicitly.

## Logging and stdout purity

- MCP stdio transport forbids non-JSON-RPC output on stdout.
- All diagnostic logs use structured JSON Lines written to `<data-dir>/logs/owner.jsonl` (rotated to `owner.1.jsonl` through `owner.4.jsonl`, max 5 files x 2 MiB, 16 KiB/record).
- Secrets, bearer headers, tokens, and raw payloads are redacted as `<redacted>`.
- Inspect writer health via `logs.status` or `Numera-Wiz-cli logs status`.

## Related docs

- [Agent setup](../agents/setup.md)
- [Agent compatibility](../agents/compatibility.md)
- [Loopback HTTP API](../http-api.md)
- [CLI reference](../cli/reference.md)
