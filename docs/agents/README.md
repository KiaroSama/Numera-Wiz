# Agent and MCP integrations

The repository root doubles as the Numera Wiz agent plugin. Its shared skill ([skills/numera-wiz/SKILL.md](../../skills/numera-wiz/SKILL.md)) documents direct **`Numera-Wiz-cli`** commands, command discovery, scoped MCP workflows, and verified output retrieval. Install the Numera Wiz binary first ([docs/INSTALL.md](../INSTALL.md)) so your client can launch `Numera-Wiz-cli` (`Numera-Wiz-cli.exe` on Windows).

All four surfaces — Desktop GUI, Web Studio, `Numera-Wiz-cli`, and MCP — stay permanently at 100% parity through the shared `ACTIVE_COMMANDS` registry ([ADR-0001](../adr/0001-surface-parity-gui-web-cli-mcp.md)). Agents can call `Numera-Wiz-cli` directly in a shell or connect over MCP; both expose every feature available in the desktop and browser editors.

## Checked-in manifests and configs

| Location | Purpose |
| --- | --- |
| `plugin.json`, `mcp.json`, `.mcp.json` | Agent Plugins 1.0 package and discovery-only stdio server |
| `.claude-plugin/` | Claude Code plugin and marketplace manifests |
| `.codex-plugin/`, `.agents/plugins/marketplace.json` | Codex metadata and marketplace catalog |
| `.cursor-plugin/` | Cursor plugin and marketplace manifests |
| `.antigravity-plugin/plugin.json`, `mcp_config.json` | Antigravity manifest and stdio server |
| `.copilot-plugin/`, `.devin-plugin/`, `.kimi-plugin/`, `.muse-plugin/`, `.hermes-plugin/`, `.opencode/`, `.pi/extensions/`, `gemini-extension.json` | Cross-harness plugin manifests and install guides (all synced at `1.0.0`) |
| `skills/numera-wiz/` | Core command discovery, access, folder intake, and call envelope skill |
| `skills/numera-wiz-ffmpeg/` | FFmpeg workflow recipes and 9 platform delivery templates (adapted from MIT `kajisho5/ffmpeg-skill`, zero Python dependency) |
| `integrations/templates/` | Standalone MCP configs for clients without plugin installers |
| `integrations/claude-http/mcp.json` | Loopback HTTP MCP config for Claude Code on port `1578` |

No `npx`, `uvx`, Python, or shell wrapper is needed for `stdio`. Every client launches the compiled **`Numera-Wiz-cli`** executable directly (`Numera-Wiz-cli.exe` on Windows), which never opens a GUI window and prints help when called with no subcommand. The main `Numera-Wiz` executable accepts the identical CLI and MCP arguments. Portable configs intentionally avoid host-specific `PLUGIN_ROOT`/`PLUGIN_DATA` interpolation and do not bundle a binary inside the plugin cache.

## Supported harnesses (14)

| Harness | Recommended setup |
| --- | --- |
| **Claude Code** | `claude plugin validate . --strict` then `claude --plugin-dir .`, or `claude plugin marketplace add KiaroSama/Numera-Wiz` + `claude plugin install numera-wiz@numera-wiz`; standalone: `integrations/templates/claude-mcp.json` or loopback HTTP via [CLAUDE-HTTP.md](CLAUDE-HTTP.md) |
| **Codex** | `codex plugin marketplace add /ABSOLUTE/Numera-Wiz` + `codex plugin add numera-wiz@numera-wiz`; standalone: `agents setup --client codex` (`integrations/templates/codex-mcp.toml`) |
| **Cursor** | Import the package from disk in Customize or copy the plugin files locally; standalone: `agents setup --client cursor` (`integrations/templates/cursor-mcp.json`) |
| **Antigravity** | `agy plugin validate .` then `agy plugin install .` (`antigravity-plugin/plugin.json` + `mcp_config.json`) |
| **Agent Plugins** | Root `plugin.json` and `mcp.json` following the Agent Plugins 1.0 schema |
| **GitHub Copilot** | Merge `integrations/templates/generic-mcp.json` into the client's MCP configuration |
| **Devin** | Configure stdio MCP using `integrations/templates/generic-mcp.json` and supply `skills/numera-wiz/SKILL.md` |
| **Hermes** | Register the stdio `numera-wiz` bridge via `integrations/templates/generic-mcp.json` |
| **Kimi** | Register the stdio `numera-wiz` bridge via `integrations/templates/generic-mcp.json` |
| **Muse** | Register the stdio `numera-wiz` bridge via `integrations/templates/generic-mcp.json` |
| **OpenCode** | Add the stdio `numera-wiz` bridge entry from `integrations/templates/generic-mcp.json` |
| **Pi** | Add the stdio `numera-wiz` bridge entry from `integrations/templates/generic-mcp.json` |
| **Gemini CLI** | Add the stdio `numera-wiz` bridge entry from `integrations/templates/generic-mcp.json` |
| **Other MCP clients** | Adapt `integrations/templates/generic-mcp.json` to your client's `mcpServers` schema and attach `skills/numera-wiz/SKILL.md` as instructions |

Do not register both a plugin-provided server and a standalone template in the same client.

## Generate a local MCP config

Use `Numera-Wiz-cli` to emit ready-to-paste client configuration with your absolute binary path and `--data-dir`:

```sh
Numera-Wiz-cli --data-dir /absolute/numera-data agents setup --client claude
Numera-Wiz-cli --data-dir /absolute/numera-data agents setup --client codex
Numera-Wiz-cli --data-dir /absolute/numera-data agents setup --client cursor
Numera-Wiz-cli --data-dir /absolute/numera-data agents setup --client generic
```

Pass `--access-profile NAME` to select an operating profile you already created, `--components-dir PATH` for a bare development FFmpeg/ffprobe pair, or `--output PATH` to write a new private file without overwriting existing configs.

## MCP `bridge` transports

### Stdio (default discovery-only `agent` profile)

```json
["--data-dir", "/absolute/numera-data", "--access-profile", "agent", "bridge", "--transport", "stdio"]
```

On Windows JSON configs, escape backslashes or use forward slashes. For deliberate local owner automation on stdio only, the owner can pass:

```json
["--data-dir", "/absolute/numera-data", "bridge", "--native-owner"]
```

`--native-owner` cannot be combined with `--access-profile`, `--token-file`, or HTTP transport. Shipped defaults always stay scoped to `agent`.

### Loopback HTTP on port `1578`

Start a scoped listener with an owner-issued token file stored in a user-only directory:

```powershell
& $app --data-dir $data serve --port 1578 --access-profile operator --token-file $token
```

Or run the direct HTTP MCP bridge:

```sh
Numera-Wiz-cli --data-dir /absolute/numera-data --access-profile agent bridge --transport http --port 1578 --token-file /private/token
```

For Claude Code over loopback HTTP, follow the verified PowerShell 7.4+ launcher in [CLAUDE-HTTP.md](CLAUDE-HTTP.md). It reads the bearer token into `NUMERA_WIZ_MCP_TOKEN` for that child process only and rejects permissive file ACLs.

## Authority, skills, and workflows

- **Discovery vs execution:** default `agent` can call `commands.list` and `commands.schema` only (follow `nextCursor` until the last page). Media edits require an owner-created profile with explicit command, object, and filesystem grants.
- **Durable calls:** retain `command`, `params`, `replay_scope`, and `idempotency_key` across retries so a lost response recovers the same job. See [call envelopes](../../skills/numera-wiz/references/calls.md).
- **Access & routes:** see [access workflow](../../skills/numera-wiz/references/access.md), [route map](../../skills/numera-wiz/references/operations.md), and [bounded folder intake](../../skills/numera-wiz/references/folders.md).
- **FFmpeg workflow templates:** load [skills/numera-wiz-ffmpeg/SKILL.md](../../skills/numera-wiz-ffmpeg/SKILL.md) alongside `numera-wiz` for dry-run/verify recipes and 9 delivery templates (`youtube`, `youtube-shorts`, `reels`, `tiktok`, `podcast`, `linkedin`, `x`, `facebook`, `audiogram`) routed to native Pure Rust `Numera-Wiz-cli` / MCP commands.
- **GPU acceleration commands:** `Numera-Wiz-cli gpu status --probe`, `Numera-Wiz-cli gpu configure --mode max-throughput --zero-copy true`, and `Numera-Wiz-cli gpu benchmark --codec h264 --frames 60` (MCP tools `gpu_status`, `gpu_configure`, `gpu_benchmark`) match the Studio UI GPU Acceleration panel one-for-one.

See [docs/manuals/MCP.md](../manuals/MCP.md#stdio) for full transport, binding, revocation, and retry rules.
