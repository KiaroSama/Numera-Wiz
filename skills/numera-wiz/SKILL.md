---
name: numera-wiz
description: Rust + Tauri v2 + Next.js 16 + wgpu 31 + FFmpeg media editor and utility suite with 100% parity across Numera Wiz (Desktop & Web Studio), Numera-Wiz-cli (dedicated agent CLI), and MCP bridge (stdio and Streamable HTTP on port 1578).
license: GPL-3.0-or-later
compatibility: Requires Numera Wiz or Numera-Wiz-cli v2.0.0 on the same machine. MCP use requires a client that can launch local stdio servers or connect to the loopback Streamable HTTP bridge on port 1578.
metadata:
  version: "2.0.0"
---

# Numera Wiz

Use the installed Numera Wiz v2.0.0 executable. Prefer **`Numera-Wiz-cli`**
(`Numera-Wiz-cli.exe` on Windows) for headless agent CLI commands and MCP
connections; it never opens a GUI window and prints help when called with no
subcommand. The main **`Numera Wiz`** binary (`Numera Wiz.exe` on Windows)
provides the Tauri v2 + `wgpu 31` Desktop Studio GUI, embedded offline Next.js 16 Web Studio UI
(`Numera-Wiz-cli serve`), and the identical CLI and MCP command set.

All four surfaces — Desktop GUI, Web Studio, `Numera-Wiz-cli`, and MCP (`bridge`
over stdio or loopback Streamable HTTP on port `1578`) — stay permanently at
100% parity through the shared `ACTIVE_COMMANDS` registry (see
[ADR-0001](../../docs/adr/0001-surface-parity-gui-web-cli-mcp.md)). Every
GUI/Web feature is reachable via both `Numera-Wiz-cli` and MCP. FFmpeg and
ffprobe handle supported media operations.

For platform-targeted editing recipes (probe -> dry-run plan -> review
effective FFmpeg command -> execute -> verify output) and export templates, pair
this skill with `numera-wiz-ffmpeg`.

## What v2.0.0 provides

- **Studio UI:** Tokenized `Tauri v2 + Next.js 16 + strict TypeScript + Tailwind CSS v4 + wgpu 31 (DX12 / Vulkan)` workspace with a unified 38 px custom title bar, inline `File..Help` menus, built-in `Numera Wiz – Demo Project` (`Ocean_Sunset.mp4`, amber bins, FFmpeg demo media export), Preferences (`Ctrl+,`), 14 palettes + custom hex, 11 accent swatches, `14 px` default font (`Inter`, `JetBrains Mono`, `Vazirmatn`), 15 grouped vector tools with live `Alt` zoom indicator, EN/FA layout-independent shortcuts, centered 3-column Export Studio, Help -> Donate wallet dialog, unsaved-exit guard, `Uninstall.exe`, and accessible ARIA/UIA semantics.
- **Format & preferences commands:** `media.formats.list` (34 FFmpeg 9.1 self-contained families), `ui.preferences.get`, and `ui.preferences.set` synchronized across GUI, Web Studio (Next.js static export), CLI, and MCP.
- **FFmWiz F01–F15 workflow families:**
  - `F01` Interactive encode & subordinate outputs (`media.encode`, `timeline.render`, `timeline.gif`, `timeline.boomerang`, `timeline.thumbnail`)
  - `F02` Configuration execution (`config.import.ffmwiz`, `jobs.plan`, `jobs.submit`)
  - `F03` Copy & accurate cuts (`media.cut`, `media.split_plan`)
  - `F04` Batch encoding (`streams.clean.batch_plan`, `media.encode_folder_plan`, `batches.submit`)
  - `F05` Append tracks (`streams.add`)
  - `F06` Extract streams (`streams.extract`, `streams.extract.batch_plan`, `streams.extract.folder_batch_plan`)
  - `F07` Probe & reports (`media.probe`, `media.report`, `media.analyze.*`)
  - `F08` Cleanup & remux (`streams.clean`, `streams.clean.resolve`, `streams.clean.report`)
  - `F09` Hard subtitles & captions (`subtitles.burn`, `captions.export_vtt`)
  - `F10` Video speed & reverse (`media.retime`)
  - `F11` Audio editing & loudness (`audio.edit`, `audio.normalize`, `audio.mix_peak_normalize.plan`)
  - `F12` Join (`media.join`)
  - `F13` Metadata & signaling (`metadata.patch`, `disposition.patch`, `chapters.*`, `cover.*`)
  - `F14` Capability management (`capabilities.inspect`, `capabilities.refresh`, `capabilities.clear`)
  - `F15` Track manager (`streams.replace`, `streams.remove`, `audio.normalize`)
- **MuxCls stream cleanup:** Pure Rust selection/metadata/disposition engine
  supporting single-file, explicit batch (1–64 assets), and folder snapshot
  cleanup with exact original-index semantics and keep-all safe defaults.
- **NLE timeline & effects:** Project/sequence revisions, linked clip trim,
  split, move, enable/disable/toggle, through-edit joins, subsequence copy,
  marker and gap navigation, source/timeline frame preview, RGB and solid-alpha
  Curves, Minimax morphology, and mixed FFV1/PCM renders.
- **CLI & MCP bridge:** Identical registry over `Numera-Wiz-cli` (and
  `Numera Wiz`), MCP stdio
  (`Numera-Wiz-cli --access-profile agent bridge --transport stdio`), and
  loopback Streamable HTTP (`http://127.0.0.1:1578/mcp` with a file-delivered
  bearer token; no SSE endpoint or public bind).

Always inspect the live registry (`commands.list` / `commands.schema`) for the
installed binary and active profile before calling any operation.

## Direct CLI Quick Reference for Agents (`Numera-Wiz-cli`)

Every Desktop GUI and Web Studio feature is exposed directly by `Numera-Wiz-cli`
(`Numera-Wiz-cli.exe` on Windows) and identically by MCP. Pass `--data-dir
"/absolute/numera-data"` and `--access-profile PROFILE` (default `agent` for
discovery; named operator profile for media work). Add `--help` to any command
group for exact flags.

| Task | Direct CLI command |
| --- | --- |
| Environment check | `Numera-Wiz-cli doctor` |
| Generate MCP config | `Numera-Wiz-cli agents setup --client claude|codex|cursor|generic` |
| Discovery | `Numera-Wiz-cli commands list`, `Numera-Wiz-cli commands schema <id>` |
| Probe media | `Numera-Wiz-cli media probe <input>` |
| Analyze media | `Numera-Wiz-cli media analyze-volume|analyze-loudness|analyze-stream|analyze-scenes ...` |
| Dry-run job plan | `Numera-Wiz-cli jobs plan --asset <id> --file <spec.json>` |
| Submit & wait | `Numera-Wiz-cli jobs submit --plan <id> --plan-hash <sha> --replay-scope <scope> --idempotency-key <key>`, `Numera-Wiz-cli jobs wait <job_id>` |
| Save verified output | `Numera-Wiz-cli artifacts save --artifact-id <id> --expected-sha256 <sha> --out <new_path>` |
| Stream cleanup | `Numera-Wiz-cli streams clean --asset <id> --out <new_path> --intent-file <intent.json>` |
| NLE timeline | `Numera-Wiz-cli projects ...`, `sequences ...`, `timeline ...`, `clips ...`, `tracks ...`, `markers ...` |
| Canonical JSON | `Numera-Wiz-cli request --file <request.json>` (or stdin, up to 1 MiB) |

Use `Numera-Wiz-cli --access-profile agent bridge --transport stdio` when
connecting an MCP client. Run `Numera-Wiz-cli` with no arguments to print help.

## First session

For an MCP client, check that the `numera-wiz` server is connected. Start with
`commands.list` and inspect the schema for the command you need. The bundled
server launches `Numera-Wiz-cli` with the discovery-only `agent` profile.

If the user prefers the direct CLI, launch `Numera-Wiz-cli` with the same data
directory and access profile the client uses. For a discovery-only check:

```text
Numera-Wiz-cli --version
Numera-Wiz-cli --data-dir "/absolute/numera-data" --access-profile agent commands list
Numera-Wiz-cli --data-dir "/absolute/numera-data" --access-profile agent commands schema media.probe
```

On Windows use `Numera-Wiz-cli.exe` and the user's actual state directory. If
the client cannot resolve the executable in its PATH, see
[Access setup](references/access.md) for generating a config with an absolute
path. For optional loopback HTTP on port `1578`:

```text
Numera-Wiz-cli --data-dir DATA --access-profile operator bridge --transport http --port 1578 --token-file NEW_PROTECTED_TOKEN_FILE
```

Start with discovery before proposing a media plan.

## Navigate the editor

Click the timeline to activate its shortcuts. Down and Up move the playhead
between clip boundaries on the selected track within the captured range. For
a paginated range, apply a smaller range first. Select **Decode timeline
frame** to view the new position. Under **Timeline markers**, use **Go to
previous marker** or **Go to next marker** to move on the current captured
sequence. The equivalent `markers.navigate` query returns the destination and
requires the same project read grant and captured revision.

Shift+Semicolon moves to the next sequence gap. Ctrl/Command+Shift+Semicolon
moves to the previous one. Use the buttons in **Gap navigation** if the
host reserves a chord. For exact-range copies, joined cuts and WebVTT
sidecars, see [editor operations](references/operations.md#timeline-edits-and-caption-sidecars).

In **Source frame preview**, select the original video stream and optional
admitted stereo audio. Choose **Save two-second source preview…** to save the
verified MP4. Use a fresh desktop destination or an empty file selected through
a supported browser picker. The CLI's `media preview-segment --out` saves the
same authorized source segment.

To change whether committed clips play or render, select them in **Projects**.
Open **Clip contribution** in **Selected detail** and choose **Enable**,
**Disable**, or **Toggle each**. Linked companions follow the edit. Toggle
flips each clip's own state. Use the current captured revision and recheck
the selection after an accepted edit or Undo.

For a color grade, open **Picture effects** and choose **Add RGB curves**.
For an enabled finite solid in a **Straight-alpha solids (RGB8)** sequence,
open **Alpha** in its sole Curves effect to remap coverage. Use the same curve
points, hold keys and project revision with the CLI or MCP.
See [operation routes](references/operations.md#common-registered-media-queries).

## Run a registered command in the editor

1. Open **Commands** from the workspace switcher bar in the native or browser
   Studio UI. Search by label or exact command ID. Select the command and
   expand **Parameter schema**. Check its qualification and use an operating
   profile with the needed command, object and path rights.
2. Fill **Parameters (JSON)** with the inner command object from the schema.
   Enter the **Project ID** in its separate field when shown. For a project
   write, enter the current **Expected project revision**. Select
   **Review request**, check **Canonical request** (including any effective
   FFmpeg command), and select **Send reviewed request**.
3. Read **Result** and any `receipt_id`. For a stored plan, select
   `plans.inspect` in **Commands** to review its exact scope. Submit via
   `jobs.submit` with the reviewed plan ID and hash, or use the exact
   reviewed plan JSON when required by the schema. Observe the accepted
   job via `jobs.inspect`. If a timeout or disconnect leaves acceptance
   uncertain, use **Retry captured request** to recover the same submission.

## Discover the current contract

1. Connect to the configured `numera-wiz` MCP server, or identify the exact
   executable, data directory, components directory and named access profile.
2. Call `commands.list` with `{"params":{}}`. For each needed command, call
   `commands.schema` with `{"params":{"id":"COMMAND_ID"}}` and read its
   current `state_class`, parameter schema and qualification text. Do not infer
   support from tool names, a donor feature, this skill or an old example.
3. The configured `agent` profile permits discovery and its own replay-scope
   bootstrap only. Tool enumeration is not an authorization grant. For media
   work, use an owner-configured operating profile with explicit command,
   object and path rights. Repeat discovery in that profile before planning.
   Read [access](references/access.md) before setup.
4. Preserve the selected data root/profile across discovery, planning,
   submission, observation and retry. Use the same identified binary/registry.
   Never remove a profile selector to obtain native-owner authority.

The Rust MCP adapter derives every advertised tool from the active registry.
Use newly registered operations only after inspecting their actual schema,
rights and qualification. [Operation routes](references/operations.md) maps
the currently implemented domains to workflows and describes client helpers.

Choose the planner that matches the operation. Packet copy preserves admitted
original packets at keyframe boundaries. Sample edits, retiming, burned captions
and encoding each have their own review and verification rules. Linked timeline
edits use the committed project revision and the project mutation contract.

To add a cover, register the original media and the separate PNG or JPEG.
Review `cover.add` with a fresh output path. A supported original MP4
must have no existing cover. The output retains the reviewed timed tracks
and adds the image as an attached picture. For a supported existing cover,
review `cover.remove` or `cover.replace` using its original stream index.
Read the Matroska or MP4 qualification in the selected plan before submitting.

For a hardware request, inspect the selected profile's qualification and
device identity. Keep CPU, Auto and explicitly required GPU settings
distinct. Use an explicit owner request for device observation and retain
the exact driver, component and reviewed operation. A component capability
check alone does not verify a packaged GPU export.

## Probe, plan and run

1. Confirm the user's input selection, desired stream behavior and absent
   destination. Call `media.probe` for inspection. Register the source through
   `assets.register` with a retained durable identity when a plan is needed.
   Accept exactly one native `path` or verified `upload_id`; a filename from
   an upload is not a native path. `assets.inspect` and `assets.output_suggest`
   help inspect the returned asset and propose a destination.
2. Build an explicit cleanup intent from the actual probe's original stream
   indices. Source index `0` is valid. Preserve independent choices for extra
   video, attached pictures, attachments, data, unknown streams, tags,
   chapters and dispositions. Start from
   [the keep-all intent](examples/cleanup-keep-all.json) only when it matches
   the user's intent. Read the live schema before changing selectors, partial
   orders or Keep/Set/Clear patches; do not invent a donor configuration parser.
3. Use `streams.clean.resolve` for a supplied stream inventory, or
   `streams.clean.report` for 1-64 registered assets. A report previews
   selection; it does not approve output compatibility or submit work.
4. Call `streams.clean` with the registered `asset_id`, authorized `output`,
   complete `intent`, and any explicit `file_times`/`execution_limits`.
   Inspect the returned plan using `plans.inspect`. Review input identity,
   selected/dropped original indices, patches, preservation claim, destination,
   exact argv, timeout policy, warnings and verification scope. Copy, packet
   remux and decoded render have different claims. A metadata-only change
   must not be described as a byte-identical copy.
5. Submit `jobs.submit` with the exact reviewed `plan_id` and `plan_hash`
   using its retained durable identity. Carry out an already authorized
   operation when the reviewed plan matches that scope. Resolve material
   ambiguity or newly required authority before execution; do not silently
   change the user's requested semantics to make a plan admissible.

There is no universal `run` tool. `jobs.submit` runs an admitted single plan;
`batches.submit` runs an admitted batch. Never replace either with a handwritten
FFmpeg invocation or a wrapper in another language.

## Watch, save and cancel

- Inspect `jobs.inspect` at a bounded interval until its returned state is
  terminal. A successful inspection can contain a failed producer job.
  Native CLI `jobs wait ID --timeout-seconds 1800` observes through the same
  query with a finite 1-86400 second waiting budget. Timeout/Ctrl+C stops
  waiting and leaves accepted work with its owner; the terminal wait result
  reflects the job outcome. It is not a new MCP watch/cancel operation.
  Report its actual stage/progress/error and verification/publication outcome.
  A finished FFmpeg progress stream, completed copy counter or exit code zero
  is not proof of published verified bytes. Do not invent duration ratios/ETA.
- Use `jobs.list`, `assets.list`, `batches.list` and `artifacts.list` only with
  their current page/cursor rules. Keep one snapshot's exact limit and cursor.
  Start a fresh snapshot after expiry rather than merging inconsistent pages.
- Obtain `artifacts.manifest` or read the advertised artifact manifest resource.
  Retain its exact digest and authorized artifact identity. MCP byte delivery
  uses `artifacts.read_chunk`: decimal-string `offset`, `length` 1-131072 and
  exact `expected_sha256`. A URI is a lookup location, not a permission.
- To save to the user's selected new local file, use the Rust CLI's
  `artifacts save --artifact-id ID --expected-sha256 SHA --out ABSOLUTE_NEW_FILE`
  under the same data root and named operating profile. Native client saving
  is not an MCP tool or an engine path grant. Without an authorized local
  filesystem/save facility, report that client delivery remains pending;
  provide the manifest and supported chunk route without inventing a save tool.
- Cancel an accepted job with durable `jobs.cancel` before its publication
  fence. Cancelling an MCP request or ending a client session does not cancel
  an accepted job. A cancellation race is resolved by subsequent inspection.
  Cancelling a client artifact save stops the copy, not its producer job.

## Durable identities and error handling

Read [MCP and CLI calls](references/calls.md) before mutating. Create an own
scope through `access.replay_scope.create`; retain the original command,
parameters, request ID, replay scope and idempotency key before first submission.
After an uncertain response, replay that exact identity to resolve its receipt.
Never allocate a new key simply because a timeout or disconnect occurred.

Read `structuredContent.ok`, `error.code`, receipt identity and returned object
facts. Protocol errors and domain errors have different envelopes. Treat
`PERMISSION_DENIED` as a missing or revoked grant; report the required right
without elevating the profile. For `IDEMPOTENCY_CONFLICT`, reconcile the original
request. For stale plans/input identity, re-probe/review rather than changing a
stored hash. For output collision, preserve existing bytes and select another
user-authorized destination. For `RESOURCE_LIMIT`, reduce the explicit set or
page/chunk size. For owner/store/version conflicts, preserve state and report
the typed failure; never delete a lock, state file or protected runtime record.

## Batches and owner administration

For folder intake, use durable `assets.register_folder` and query
`assets.folder_inspect`, following [folder intake](references/folders.md).
Review the immutable snapshot's completeness, every registration/probe failure,
exclusions and inventory-only companions. Use `streams.clean.folder_batch_plan`
to review a complete, failure-free snapshot against an authorized separate
output directory, then inspect its exclusions and ordinary child plans.

For a bounded explicit cleanup batch, inspect `streams.clean.batch_plan` and
the batch schemas, then plan all candidates with explicit failure/unresolved
policies. Inspect `batches.plan_inspect`, including every admitted, skipped or
rejected member, and submit the exact frozen ID/hash once. Observe
`batches.inspect` and child jobs; CLI `batches wait ID` observes without
cancelling accepted work on Ctrl+C. Use durable `batches.cancel` only when
the user's cancellation scope includes those members. This is not an implicit
recursive folder or companion-file scanner.

Access policy/token administration, internal credential issuance, protected
logging and store-generation maintenance require protected local-owner
authority. Do not call them merely to get media work unstuck. For an explicit
administration request, use [access setup](references/access.md) and the current
schemas. Keep credentials in protected new files and out of transcripts/config
commits. Preserve exact revision guards and retained migration/retry documents.
There is no MCP permission to self-select the owner principal.

## GPU acceleration across all surfaces

Use `gpu.status` (`Numera-Wiz-cli gpu status --probe`), `gpu.configure` (`Numera-Wiz-cli gpu configure --mode max-throughput --zero-copy true`), and `gpu.benchmark` (`Numera-Wiz-cli gpu benchmark --codec h264 --frames 60`) to inspect, tune, and measure multi-vendor hardware acceleration (`CUDA`, `Vulkan`, `AMF`, `QSV`, `VAAPI`, `D3D11VA`) across playback, decode, filters, render, and encode. When a host has no verified GPU, Numera Wiz automatically falls back to CPU and reports the exact `fallback_reason`.

## Report the evidence boundary

State the selected profile, plan/job/artifact identifiers, actual outcome,
verified preservation scope and material limits. Do not expose credentials,
protected paths or diagnostics omitted by the scoped view. Full FFmWiz F01-F15,
complete standalone/embedded MuxCls, editing/preview, standard offline packages
and every hardware route remain broader qualification obligations. A generated
schema, this package, a source inspection or successful client startup does not
prove those capabilities. Use the current registry and actual job evidence.
