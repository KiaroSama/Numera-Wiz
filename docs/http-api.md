# Loopback HTTP API

Numera Wiz runs an embedded `axum` HTTP server strictly bound to `127.0.0.1` (default port **`1578`**, configurable with `--port <PORT>`). It never binds to `0.0.0.0` or external interfaces.

```sh
Numera-Wiz --data-dir /absolute/numera-data \
  --access-profile operator \
  serve --port 1578 --token-file /private/token
```

If the requested port is already in use, startup fails with `PORT_IN_USE`.

## Security invariants

Every HTTP response passes through `browser::secure_headers` (`apps/numera-wiz/src/server/browser.rs`):

- Exact `Host` check: must equal `127.0.0.1:<port>` (`403 HOST_DENIED` otherwise).
- Exact `Origin` check: if present, must equal `http://127.0.0.1:<port>` (`403 ORIGIN_DENIED` otherwise). `null` origins are rejected.
- `X-Content-Type-Options: nosniff`.
- `Content-Security-Policy`:
  ```text
  default-src 'none'; script-src 'self' 'wasm-unsafe-eval'; script-src-attr 'none'; style-src 'self'; style-src-attr 'unsafe-inline'; img-src 'self' blob:; media-src 'self' blob:; connect-src 'self'; font-src 'self'; worker-src 'none'; object-src 'none'; base-uri 'none'; frame-ancestors 'none'; form-action 'none'
  ```
- `Cache-Control: no-store` on all dynamic/API responses.
- Immutable embedded WASM assets under `/assets/{name}` return `Cache-Control: public, max-age=31536000, immutable` with their exact MIME type (`web_assets.rs`).
- All authenticated routes require `Authorization: Bearer <token>` header. Query-string tokens are forbidden.
- Maximum command/MCP request body size: `1,048,576` bytes (`MAX_COMMAND_BYTES`).

## Public loopback routes

| Method | Path | Auth | Purpose |
| --- | --- | --- | --- |
| `GET` | `/` | Public static | Embedded Web WASM shell (`index.html`, `no-store`) |
| `GET` | `/assets/{name}` | Public static | Embedded JS/WASM/font/CSS assets (immutable cache) |
| `POST` | `/api/v1/pairing/exchange` | One-use pairing proof | Exchange a 64-hex-char pairing proof for a scoped Bearer token (max 16 KiB body, 10s deadline) |
| `GET` | `/health` | Bearer | Server and owner health probe |
| `POST` | `/api/v1/session` | Bearer | Session health check |
| `POST` | `/api/v1/lease` | Bearer | Refresh active session lease |
| `GET` | `/api/v1/commands` | Bearer | Dispatches `commands.list` |
| `POST` | `/api/v1/commands` | Bearer | Dispatches one canonical JSON request envelope |
| `GET` | `/api/v1/artifacts/{id}/bytes` | Bearer (no query params) | Streams authorized verified artifact bytes |
| `GET` | `/api/v1/previews/{id}/mp4` | Bearer (no query params) | Streams authorized MP4 preview segment |
| `POST` | `/api/v1/previews/program` | Bearer | Opens a program monitor preview session |
| `HEAD` | `/api/v1/previews/program/{id}/monitor` | Bearer | Refreshes active program monitor preview |
| `DELETE` | `/api/v1/previews/program/{id}/monitor` | Bearer | Closes program monitor preview session |
| `POST` | `/api/v1/uploads` | Bearer | Allocates a scoped file upload slot |
| `PUT` | `/api/v1/uploads/{id}` | Bearer | Streams uploaded media bytes into the slot |
| `*` | `/mcp` | Bearer | Streamable HTTP MCP endpoint (`rmcp 3.11.0`, no legacy `Mcp-Session-Id`) |

### Private owner-only listener routes

When the desktop or CLI owner spawns its private internal loopback listener (`127.0.0.1:0`), the following routes are also mounted (authenticated by the private owner bearer, never exposed on the public `serve` port):

- `POST /internal/credential`, `POST /internal/credential/release`
- `POST /internal/lease`, `POST /internal/public`, `POST /internal/pair`
- `POST /internal/native-previews`, `DELETE /internal/native-previews/{id}`
- `PUT /internal/native-previews/{id}/clock`, `GET /internal/native-previews/{id}/{track}`

## Browser pairing exchange

When running `Numera-Wiz serve --open-browser`, the owner performs a one-use bootstrap:

1. Owner creates a 64-character hex pairing proof bound to `http://127.0.0.1:<port>` and the selected profile (TTL: `60` seconds; max `32` concurrent pending proofs).
2. Browser opens `http://127.0.0.1:<port>/#pair=<proof>`.
3. The WASM app posts `{ "proof": "<64-hex>" }` to `POST /api/v1/pairing/exchange` with matching `Origin`.
4. The proof is removed atomically on first use. Response payload:
   ```json
   {
     "bearer": "<token>",
     "principal": "<principal>",
     "root_id": "<store-root-id>",
     "epoch": "<owner-epoch>",
     "expires_in_seconds": 28800
   }
   ```
5. Issued browser tokens expire after `28800` seconds (8 hours) or earlier if revoked.

## Artifact streaming and revocation

- `GET /api/v1/artifacts/{id}/bytes` requires `GET`, Bearer header auth, and zero query parameters.
- Revoking a token or profile immediately denies subsequent artifact reads and monitor refreshes (`401` / `403`).
- Closing a program monitor via `DELETE /api/v1/previews/program/{id}/monitor` releases its server-side preview lease.

## Error payloads

HTTP errors return `application/json` with a typed `DomainError` body:

```json
{
  "error": {
    "code": "REQUEST_TIMEOUT",
    "message": "Bounded request deadline exceeded"
  }
}
```

Common HTTP status mappings:

| HTTP status | Error codes |
| --- | --- |
| `400 Bad Request` | `VALIDATION_ERROR`, invalid/ambiguous JSON, rejected `Mcp-Session-Id` header |
| `401 Unauthorized` | `AUTHENTICATION_REQUIRED`, `PAIRING_INVALID` |
| `403 Forbidden` | `HOST_DENIED`, `ORIGIN_DENIED`, `PERMISSION_DENIED` |
| `404 Not Found` | `NW_ASSET_MISSING` (unknown embedded asset) |
| `408 Request Timeout` | `REQUEST_TIMEOUT` |
| `409 Conflict` | `PUBLIC_LISTENER_REQUIRED`, `IDEMPOTENCY_CONFLICT`, `STALE_REVISION` |
| `413 Payload Too Large` | `RESOURCE_LIMIT` (pairing body > 16 KiB or request > 1 MiB) |
| `503 Service Unavailable` | `OWNER_STOPPING`, `RESOURCE_LIMIT`, `WEB_ASSETS_MISSING` |

## Related docs

- [Browser edition](browser.md)
- [MCP reference](mcp/reference.md)
- [Agent setup](agents/setup.md)
