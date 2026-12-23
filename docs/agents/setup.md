# Set up AI agents with Numera Wiz

Numera Wiz exposes its full command registry to AI agents through two transports backed by the same owner service:

- **Stdio MCP** via `Numera-Wiz-cli bridge --transport stdio` (recommended for local clients).
- **Loopback Streamable HTTP MCP** via `Numera-Wiz-cli bridge --transport http --port 1578 --token-file <path>` or `Numera-Wiz serve --port 1578 --token-file <path>`.

`Numera-Wiz-cli` (`Numera-Wiz-cli.exe` on Windows) never opens a desktop window and prints help if invoked without a subcommand. It requires no Python, Node.js, `npx`, or `uvx`.

## 1. Choose a transport

| Transport | Best for | Auth model |
| --- | --- | --- |
| `bridge --transport stdio` | Claude Code, Codex, Cursor, Antigravity, Copilot, Gemini CLI, Hermes, OpenCode, Devin | Named `--access-profile` (defaults to discovery-only `agent`), or explicit `--native-owner` for owner automation |
| `bridge --transport http` / `serve` | Remote-style local HTTP clients on `127.0.0.1` | Exact `Host` + `Origin` validation and scoped Bearer token from `--token-file` |

Default stdio configs always select `--access-profile agent`, which can only inspect commands (`commands.list`, `commands.schema`). Media inspection, timeline edits, and exports require an owner-created profile with explicit filesystem roots.

## 2. Generate client config

Use `agents setup` to emit config wired to your exact executable path and `--data-dir`:

Linux / POSIX:

```sh
Numera-Wiz-cli --data-dir /absolute/numera-data agents setup --client claude
Numera-Wiz-cli --data-dir /absolute/numera-data agents setup --client codex
Numera-Wiz-cli --data-dir /absolute/numera-data agents setup --client cursor
Numera-Wiz-cli --data-dir /absolute/numera-data agents setup --client generic
```

Windows PowerShell 7:

```powershell
$cli  = 'C:\Apps\Numera-Wiz\bin\Numera-Wiz-cli.exe'
$data = 'C:\Media\NumeraData'
& $cli --data-dir $data agents setup --client claude --access-profile operator --output "$env:USERPROFILE\.numera-wiz\claude-mcp.json"
```

Options:

- `--access-profile <name>`: profile hosted by the stdio bridge (ASCII alphanumeric, `-`, `_`, max 128 chars).
- `--components-dir <path>`: include explicit FFmpeg/ffprobe folder for bare developer builds.
- `--output <path>`: write to a new private file without overwriting an existing file.

Generated JSON shape (generic/Claude/Cursor):

```json
{
  "mcpServers": {
    "numera-wiz": {
      "command": "C:\\Apps\\Numera-Wiz\\bin\\Numera-Wiz-cli.exe",
      "args": [
        "--data-dir",
        "C:\\Media\\NumeraData",
        "--access-profile",
        "agent",
        "bridge",
        "--transport",
        "stdio"
      ]
    }
  }
}
```

## 3. Connect over loopback HTTP MCP

First create a scoped profile (see step 4), then issue a token into a new private file:

```powershell
$token = 'C:\Users\you\.numera-wiz\agent-http.token'
& $cli --data-dir $data access tokens issue --for-access-profile operator --out $token --port 1578
```

Start the HTTP MCP bridge or full API server:

```powershell
# Headless HTTP MCP only
& $cli --data-dir $data --access-profile operator bridge --transport http --port 1578 --token-file $token

# Full loopback API + embedded Web UI + HTTP MCP
& 'C:\Apps\Numera-Wiz\bin\Numera-Wiz.exe' --data-dir $data --access-profile operator serve --port 1578 --token-file $token
```

The server rejects requests that omit `Authorization: Bearer <token>`, send a wrong `Host`, or send an unexpected or `null` `Origin`. For Claude Code PowerShell setup, see [CLAUDE-HTTP.md](CLAUDE-HTTP.md).

## 4. Access profiles and grants

Create a profile with explicit read and write roots:

```powershell
& $cli --data-dir $data access profiles create `
  --name operator `
  --read-root 'D:\Media\In' `
  --write-root 'D:\Media\Out' `
  --json
```

Inspect or export the editable grants document:

```powershell
& $cli --data-dir $data access profiles list --json
& $cli --data-dir $data access profiles inspect --name operator --grants-out 'D:\private\operator-grants.json' --json
```

Update a profile safely with optimistic concurrency (`--expected-revision`):

```powershell
& $cli --data-dir $data access profiles update `
  --name operator `
  --expected-revision 1 `
  --grants-file 'D:\private\operator-grants.json' `
  --json
```

Revoke a leaked or retired HTTP token immediately:

```powershell
& $cli --data-dir $data access tokens revoke --token-id '<token-id>' --json
```

To use local owner authority directly on stdio without creating a profile, pass `--native-owner`:

```sh
Numera-Wiz-cli --data-dir /absolute/numera-data bridge --transport stdio --native-owner
```

`--native-owner` cannot be combined with `--access-profile`, `--token-file`, or `--transport http`.

## 5. Replay scopes and idempotency

Durable mutations require two fields in the request context:

- `replay_scope`: issued by `access replay-scope create` (`access.replay_scope.create`).
- `idempotency_key`: caller-chosen unique key per logical mutation.

If a transport call times out or drops after dispatch, retry with the exact same `command`, `params`, `replay_scope`, and `idempotency_key`. The owner replays the original outcome instead of duplicating the job. Reusing the same `idempotency_key` with different parameters returns `IDEMPOTENCY_CONFLICT` (CLI exit code `4`).

## 6. Discover capabilities

Agents should never hardcode command lists. Discover the live registry first:

1. Call MCP `tools/list` and follow `nextCursor` (`tools-v1-<offset>`) until `nextCursor` is absent.
2. Call `commands.list` or `commands.schema` for parameter JSON Schema details.
3. For effects, query `effects.catalog.list` (`domain`, `category`, `search`, `gpu_only`, `runnable_only`, `limit` up to `100`, `offset`) and `effects.catalog.inspect`.
4. For hardware acceleration, call `gpu.status` (with `probe: true` for live FFmpeg checks).

## 7. Standard agent workflow

Follow this five-step loop for every media mutation:

1. **Plan**: call a read-only planning command (for example `effects.catalog.plan`, `jobs.plan`, or `streams clean` preview) to inspect the filter graph, stream outcomes, and `plan_hash`.
2. **Submit**: create a `replay_scope`, attach a unique `idempotency_key`, and call the matching submit command (`jobs.submit`, `jobs.submit_media`, or `effects.catalog.apply`).
3. **Watch**: poll `jobs.inspect` or call `jobs.wait` with a bounded timeout until status reaches a terminal state.
4. **Inspect**: read verified output metadata and list or fetch authorized artifacts via `resources/list`, `artifacts output`, or `/api/v1/artifacts/{id}/bytes`.
5. **Cancel** (when needed): call `jobs.cancel` with the job ID. If the job already finished or passed the cancellation cutoff, expect `CANCELLATION_TOO_LATE` (exit code `4`).

For CLI equivalents of every step, see [CLI cookbook](../cli/cookbook.md). For transport limits and error mapping, see [Agent compatibility](compatibility.md).
