# Security Model and Controls

Numera Wiz runs as a local media engine serving a desktop GUI, loopback browser UI, CLI, and MCP bridge. Security boundaries prevent untrusted commands, oversized payloads, path escapes, filter injection, and unauthenticated remote requests from executing arbitrary code or leaking host data.

## Trust boundaries

| Boundary | Enforcement |
| --- | --- |
| Local owner service (`nw-service`) | Single authoritative execution port; no surface runs FFmpeg directly |
| HTTP & Web UI (`127.0.0.1:1578`) | Loopback-only binding via `axum`, exact `Host`/`Origin` verification, owner-issued bearer token |
| MCP `stdio` bridge | Dedicated `rmcp 3.11.0` transport; protocol messages on stdout only, diagnostics on stderr |
| Subprocess execution (`nw-engine`) | Structured argv vector (no shell), bounded timeout, capped stdout/stderr capture, process budgets |
| Persistent storage (`nw-store`) | Local NTFS/ext4 requirement, `fs2` lock ownership, atomic writes |

## Principal and access-profile grants

Every request runs under a typed `Principal` (such as `Principal::LocalUser` or scoped HTTP/MCP agent profiles). Command descriptors carry `authorization_requirements` checked centrally before dispatch, so scoped clients cannot invoke privileged maintenance, filesystem, or export actions outside their grant.

## Replay scopes and idempotency

Mutating media jobs require:

- Exact `plan_hash` matching the reviewed plan
- `replay_scope` bounding where an idempotency token applies
- `idempotency_key` committed atomically in `redb` so retried requests return the original outcome instead of duplicating work or corrupting output files

## Path admission and secondary open checks

- Data directories, media inputs, and publication destinations pass explicit path admission before planning or execution.
- Secondary open checks confirm canonical target identity, filesystem support, and absence of unsafe link redirections before reading private inputs or publishing staged outputs.
- Output publication uses staging files and destination claims (`docs/development/destination-claims.md`) so partial renders never overwrite accepted destinations.

## Payload and result bounds

`crates/nw-domain/src/commands.rs` and `json_wire.rs` enforce strict wire caps across all surfaces:

| Control | Limit | Behavior when exceeded |
| --- | --- | --- |
| `MAX_COMMAND_BYTES` | `1 MiB` (`1,048,576` bytes) | Rejected with `RESOURCE_LIMIT` |
| `MAX_RESULT_BYTES` | `256 KiB` (`262,144` bytes) | Paginated (MCP tool lists) or rejected |
| JSON nesting depth | `64` levels | Rejected with `RESOURCE_LIMIT` |
| Duplicate JSON object keys | Forbidden | Rejected during strict deserialization |
| `MAX_REQUEST_ID_BYTES` | `128` bytes | Rejected before dispatch |
| Effect `MAX_PARAMS` / value | `32` params / `|v| <= 1,000,000` | Rejected with `VALIDATION_ERROR` / `INVALID_RANGE` |
| XML interchange | Depth `<= 24`, nodes `<= 4,096` | Rejected before building timeline edits |

## Redacted logging and diagnostics

- Runtime logs write structured JSONL (`owner.jsonl`) with `INFO`, `WARNING`, `ERROR`, and `DEBUG` levels and bounded rotation.
- Stderr diagnostics from FFmpeg and MCP adapters strip tokens, credentials, and control characters before returning errors or writing logs.
- CLI and MCP keep stdout strictly clean for machine-readable output.

## Memory safety and Rust lints

`Cargo.toml` sets workspace-wide compiler gates:

```toml
[workspace.lints.rust]
unsafe_code = "deny"

[workspace.lints.clippy]
await_holding_lock = "deny"
```

Any audited OS FFI call in `nw-platform` requires a local allowance paired with its safety contract.

## Automated security scanning gates

| Gate | Scope | Policy |
| --- | --- | --- |
| `Gitleaks` (`.github/workflows/gitleaks.yml`) | Secret scanning on push, PR, and schedule | Must execute and pass green (never skipped) |
| `CodeQL` | GitHub Actions static security analysis | Runs on repository pushes/PRs |
| `Semgrep` | Local/review & pre-push SAST | Zero unfixed valid findings before push |
| `Snyk` | Local/review & pre-push code/SCA/secret scan | Zero unfixed valid findings before push |

Report vulnerabilities privately through the procedure in [SECURITY.md](../SECURITY.md).
