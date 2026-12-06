# Agent integrations

The repository root is the Numera Wiz plugin. Its [usage skill](../../skills/numera-wiz/SKILL.md)
covers CLI discovery and scoped MCP workflows. Install Numera Wiz separately
so your client can launch the Rust bridge.

| Location | Purpose |
| --- | --- |
| `plugin.json`, `mcp.json` | Agent Plugins 1.0 package and discovery-only stdio server. |
| `.claude-plugin/`, `.mcp.json` | Claude Code plugin and marketplace. |
| `.codex-plugin/`, `.agents/plugins/marketplace.json` | Codex metadata and marketplace. |
| `.cursor-plugin/plugin.json` | Cursor manifest and component paths. |
| `.antigravity-plugin/plugin.json`, `mcp_config.json` | Antigravity manifest and stdio server. |
| `skills/numera-wiz/` | Shared usage instructions, references and examples. |
| `integrations/templates/` | Standalone MCP configs for clients outside the plugin. |

The portable Windows and Linux packages carry the plugin manifests, skill and
integration guide in their extracted root. Choose the package that matches
your x64 or ARM64 system. Set
the executable's actual absolute path, or make `numera-wiz` available in the
client's launch PATH (`numera-wiz.exe` on Windows). GUI clients can have a
different PATH from a terminal. No package-manager runner such as `npx`, `uvx`,
Python or a shell launcher is needed for stdio.

The configs intentionally omit host-specific plugin-root expansion: current
Cursor does not expand the standard's `PLUGIN_ROOT`/`PLUGIN_DATA` in `mcp.json`.
The command launches an external installed Rust executable directly and does
not assume the plugin cache contains a media binary. No binary is included here.

The app defaults to its executable directory for data. For an existing owner,
edit the selected private config before use to include its exact `--data-dir`;
use the same admitted `--components-dir` where required. Both options precede
`bridge`. For example, this argument vector is still discovery-only:

```json
["--data-dir","/absolute/numera-data","--components-dir","/absolute/admitted-components","--access-profile","agent","bridge","--transport","stdio"]
```

Do not commit machine paths or credentials to the distributed package. On
Windows, JSON backslashes need escaping, or use accepted slash-separated native
paths. The portable package uses its embedded media component by default. For a
development executable, the selected component directory needs both FFmpeg
and ffprobe. Missing components allow discovery and return a typed error for
media work.

## Generate a local MCP configuration

Run the installed binary with the client name and the owner's data directory.

```text
numera-wiz --data-dir /absolute/numera-data agents setup --client codex
numera-wiz --data-dir /absolute/numera-data agents setup --client cursor
```

The command prints Codex TOML or Claude, Cursor and generic JSON with the
absolute command path and explicit stdio arguments. Choose `--output PATH`
to write a new file under a private directory. Existing files stay intact.
Merge the fragment in your client and start a new client session. The default
`agent` profile exposes discovery. Use `--access-profile NAME` for an operating
profile that the owner has already created. Pass `--components-dir` for a
specific admitted FFmpeg and ffprobe pair. Setup generates the fragment before
opening any data root and requires only the installed Rust executable.

## Claude Code

To try the plugin from a local checkout, run these commands from its root.

```text
claude plugin validate . --strict
claude --plugin-dir .
```

For a persistent install from GitHub, add the repository as a marketplace.

```text
claude plugin marketplace add KiaroSama/Numera-Wiz
claude plugin install numera-wiz@numera-wiz
```

Open a fresh session, invoke `/numera-wiz:numera-wiz`, and check `/mcp` for
the connected server. Use `commands.list` to confirm discovery.

### Claude Code over local HTTP

Use an already reviewed operating profile with read permission for the sample,
write permission for a fresh output directory, and only the commands and object
actions needed by the [first export](#first-export-through-mcp). Keep the
existing native-owner app and its data directory separate from the agent's
project. The following example uses the standard loopback port 1578.

Start the listener as the local owner in a separate terminal. Create or use a
private directory for the new token file. Use the actual absolute executable,
data and token paths and select the profile you granted.

```powershell
& $app --data-dir $data serve --port 1578 --access-profile operator --token-file $token
```

Use the [PowerShell launch command](CLAUDE-HTTP.md) from the extracted package
with your native Claude Code executable and the new token file.

The launcher uses the [bundled loopback config](../../integrations/claude-http/mcp.json)
for this session. Claude Code expands its literal bearer header from the
credential provided to the child process. Keep the token file outside shared
project settings. Missing, empty or invalid files stop the launch. If the
listener or owner restarted, issue a fresh token for the same profile and
reopen Claude Code using that new file. Keep any original durable request
identity when checking for a lost submission response.

Open `/mcp` and confirm that `numera-wiz-http` reports a connection before using
media tools. Claude Code 2.1.336 on Linux performed an authenticated no-login
health check against an isolated loopback responder using the same server
shape and literal header through a disposable local configuration. That
diagnostic checked header expansion and protocol startup. Packaged application
and interactive Claude Code verification still require their own runtime checks.

## Codex

Register the repository marketplace from a local checkout on a client that
supports the plugin CLI.

```text
codex plugin marketplace add /ABSOLUTE/Numera-Wiz
codex plugin add numera-wiz@numera-wiz
```

Start a new session and confirm the Numera Wiz skill and its MCP connection.
If your host offers MCP configuration without a plugin browser, use the Codex
template and load the skill through that host's supported method.

## Cursor

Use Customize to import the package from disk when available. For a local
development install, copy the portable package's plugin files to
`~/.cursor/plugins/local/numera-wiz`, including the hidden manifest, skill,
MCP configs, and icon. Reload the window and check the skill and connection in
Customize. An enterprise policy may restrict local imports.

## Antigravity

Run these commands with the local Antigravity CLI from the plugin root.

```text
agy plugin validate .
agy plugin install .
agy plugin list
```

Antigravity reads `.antigravity-plugin/plugin.json` and `mcp_config.json`.
Its validator can report that adjacent manifests belong to other clients.
After installing, open a new session and verify the local `numera-wiz` process
is available before invoking a media workflow.

## Standalone MCP and other agents

Use the client's documented stdio configuration, launching the same Rust
executable directly with this argument array:

```json
["--access-profile","agent","bridge","--transport","stdio"]
```

An owner who delegates local owner operations can instead configure
`["--data-dir","<absolute-root>","bridge","--native-owner"]` in a private
client configuration. This explicit stdio mode uses existing native-owner CLI
authority, including implemented access administration and maintenance. It cannot
be combined with a profile, token file or HTTP transport. The shipped plugin and
standalone defaults remain scoped; a denied tool call does not select this mode.
See the [MCP manual](../manuals/MCP.md#stdio) for its binding and retry rules.
Credential issuance requires its explicit `credential_file` argument and returns
only protected-file metadata; the agent never receives the bearer in a tool result.

| Client | Checked-in configuration / supported destination |
| --- | --- |
| Claude Code without plugin | Merge `integrations/templates/claude-mcp.json` into a requested project `.mcp.json`, preserving existing servers. |
| Codex without plugin | Merge `integrations/templates/codex-mcp.toml` into the client's selected `config.toml`; it uses `[mcp_servers.numera-wiz]`, not `mcpServers`. |
| Cursor without plugin | Merge `integrations/templates/cursor-mcp.json` into a requested project `.cursor/mcp.json` or selected user config. |
| Other MCP clients | `integrations/templates/generic-mcp.json` illustrates conventional `mcpServers`; adapt the enclosing config to that client's documented schema. |

Do not install both a plugin-provided server and its standalone equivalent under
different names in one client. These templates are alternatives; configuration
formats are not universal. A generic client can use MCP tools even if it has
no skill/plugin installer. Supply the included `SKILL.md` as instructions using
that client's supported method; do not claim automatic skill discovery there.
If a client cannot launch local stdio processes, this package cannot provide
local media access on that surface.

Direct Streamable HTTP is separately implemented at the exact local `/mcp`
origin and requires a protected, scoped exported bearer header. See the
[MCP manual](../manuals/MCP.md). There is no shared bearer in these templates,
OAuth claim, legacy SSE route, unauthenticated HTTP fallback or remote host.
Read the client's supported header/secret facility before configuring it.

## Authority and workflows

The default `agent` remains discovery-only. Tool enumeration comes from the
shared active registry. Clients enumerate every `tools/list` page by following
`nextCursor` until the last page. An owner must
create an operating profile, inspect its complete grants and explicitly select
it in the local client. See the packaged
[access workflow](../../skills/numera-wiz/references/access.md).
Command rights, plan/job actions, creator ownership and independent read/write
roots all remain enforced. New command registration never expands an existing
profile's frozen grants. An agent must not remove `--access-profile`, copy
private owner credentials, modify protected state or substitute a new principal.

The skill covers actual probe, registered source/selection, immutable plan
review, exact-hash submit, observation, cancel and verified artifact delivery.
It includes bounded explicit batches and owner-only administration, without
granting owner-only operations to scoped agents. `artifacts save` is a Rust
native-client operation, while MCP transfers use manifest/chunk tools. There is
no invented MCP `save`, `watch` or generic `run` tool. Commands without a CLI
shorthand use canonical `request --file`; live discovery is authoritative.

The packaged route map now covers reviewed cuts and joins, sample edits and
picture retiming, subtitles, CPU encoding, folder exports and linked project
trim. Inspect live tool schemas for the media and project contract.
[Packaged route map](../../skills/numera-wiz/references/operations.md)

Bounded folder intake uses durable `assets.register_folder` and immutable
`assets.folder_inspect`. It retains per-file failures and inventoried companion
identities within a 32-entry manifest. The cleanup review can preserve the
relative paths and include the inventoried companions as verified byte copies.
Read the retained snapshot and the exclusions before submitting its plan.
[Folder workflow](../../skills/numera-wiz/references/folders.md)

Durable calls retain command, params, scope, key and request ID across uncertain
responses. Observe accepted work through jobs/batches; cancelling the MCP call
or observation is not job cancellation. A completed FFmpeg progress stream
does not prove verified publication. Use actual terminal job/artifact facts.

## First export through MCP

Use the generated `examples/quickstart/clip.mkv` from the standalone package.
Use the selected client's stdio or loopback HTTP setup above. The owner grants
read access to the sample directory and write access to a separate output
directory. Grant the required command and object actions to the same profile.
[Human walkthrough](../manuals/QUICKSTART.md) · [Access grants](../../skills/numera-wiz/references/access.md)

1. Enumerate `tools/list`. Read the `media.encode` schema with `commands.schema`.
2. Call `access.replay_scope.create`. Register the sample with `assets.register`
   and retain the returned asset `id`, scope and registration key.
3. Call `media.encode` with the asset ID and an absent output inside the write
   grant. Use the following settings to encode the single picture stream.

   ```json
   {
     "video_stream": 0,
     "container": "mp4",
     "crf": 18,
     "preset": "balanced",
     "audio": {"kind": "drop"}
   }
   ```

4. Call `plans.inspect` with the returned plan ID and review its selected stream,
   destination and hash. Pass that ID and hash as `plan_id` and `plan_hash` to
   `jobs.submit` with a new operation key under the retained scope.
5. Poll `jobs.inspect` with the returned `job_id` until it reports a terminal
   state. For `succeeded`, read `artifacts.manifest` with `artifact_id` formed by
   prefixing the job ID with `job-`. Read the published bytes using
   `artifacts.read_chunk` with the manifest SHA-256 as `expected_sha256` and
   advance the decimal-string offset through the remaining bytes. Verify the
   decoded bytes against the manifest before reporting success. For a failed or
   interrupted job, report its retained error.

Retain the exact original submit request if its response is lost. The same
scope, key and parameters recover the accepted job. [Call envelopes](../../skills/numera-wiz/references/calls.md)

## Validation and remaining qualification

Claude Code 2.1.332 passed strict validation, installed the root marketplace
package in an isolated profile, and reported the stdio server connected. Codex
CLI 0.172.0-alpha.2 installed the same package, discovered the skill, and listed
136 tools through the CI-built Linux executable at `a086926`. The cloud
checkout uses overlay storage, so the executable returned
`RESTORATION_UNAVAILABLE` when asked to start its durable owner. Use a supported
local volume for media commands. [CI executable provenance](https://github.com/KiaroSama/Numera-Wiz/actions/runs/44646711701)

Validate the root portable manifest and MCP config against the published
[plugin schema](https://agent-plugins.org/schemas/1.0.0/plugin.schema.json) and
[MCP schema](https://agent-plugins.org/schemas/1.0.0/mcp.schema.json). Parse all
JSON/TOML/YAML files as data; verify matching names/versions, portable/native
presentation, skill frontmatter, contained references and identical default
server arguments. `claude plugin validate ... --strict` additionally checks the
native Claude layout on a suitable installed client. There is no assumed
universal validator for all native formats.

For each actual target client/version and OS, the qualification run must:

1. Load/install the exact package and identified CI-built executable; record
   versions and package/binary hashes. Verify skill discovery and MCP startup
   with protocol stdout clean and diagnostics on stderr.
2. Call `commands.list` and `commands.schema`. Under default `agent`, confirm
   media work is denied and no broader principal can be selected in tool params.
3. Under an owner-provisioned narrow profile, perform a harmless authorized
   probe, plan/review, submit and observe a small admitted fixture, retaining
   exact durable retry identity. Check a lost-response retry returns the same job.
4. Inspect a verified artifact and save/chunk it through the supported client
   facility; verify digest, absent-output behavior and revoked-read denial.
   Exercise accepted-job cancellation separately from stopping observation.
5. Exercise any advertised batch/folder actions at their actual bounded contract,
   malformed envelopes, denied paths, stale plans and resource limits. Record
   transport/client/package evidence rather than inferring parity from schemas.

The connection checks above cover installation, skill discovery and protocol
startup. Named-client media runs and live Cursor and Antigravity loads still
need verification.

## Official format evidence

The client references document manifest formats and installation commands.

- [Agent Plugins manifest schema](https://agent-plugins.org/schemas/1.0.0/plugin.schema.json)
  and [MCP schema](https://agent-plugins.org/schemas/1.0.0/mcp.schema.json): root
  schema declarations, portable metadata and typed stdio server fields.
- [OpenAI package guide](https://developers.openai.com/plugins/build/plugins):
  fixed portable locations, OpenAI extension precedence, local marketplace root
  resolution and optional Codex compatibility metadata.
- [OpenAI marketplace management](https://developers.openai.com/codex/enterprise/plugin-management):
  native, Claude-compatible and Agent Plugins discovery; local source paths.
- [OpenAI plugin surfaces](https://learn.chatgpt.com/docs/plugins): Codex CLI
  plugin browser, new-session skill loading and IDE-extension availability limit.
- [OpenAI MCP configuration](https://developers.openai.com/codex/mcp): native
  TOML stdio launch fields and plugin-provided MCP distinction.
- [Claude plugin manifest reference](https://code.claude.com/docs/en/plugins-reference)
  and [creation/loading guide](https://code.claude.com/docs/en/plugins/create):
  native layout, validator, one-session `--plugin-dir` and root skill/MCP paths.
- [Antigravity plugin authoring](https://antigravity.google/docs/build-plugins)
  and [manifest schema](https://antigravity.google/schemas/v1/plugin.json).
- [Cursor plugins](https://cursor.com/docs/plugins),
  [plugin reference](https://cursor.com/docs/reference/plugins) and
  [MCP reference](https://cursor.com/docs/mcp): both plugin formats, local copy
  path/reload, native component paths, plugin variable limits, project MCP config.

Repository contract evidence: `apps/numera-wiz/src/main.rs`, `human.rs`,
`access.rs`, `artifacts_cli.rs`, `mcp.rs`, the shared
`crates/nw-domain/src/commands.rs` registry and access/grant types,
`docs/manuals/CLI.md` and `docs/manuals/MCP.md`. Runtime capability remains what
the identified binary's current registry and actual execution evidence admit.
