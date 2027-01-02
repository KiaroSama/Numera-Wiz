# CLI reference

Both executables accept the same flags and subcommands:

- `Numera-Wiz-cli` (`Numera-Wiz-cli.exe`): headless CLI and MCP only. Prints help when called with no subcommand and never opens a window.
- `Numera Wiz` (`Numera Wiz.exe`): opens the Desktop Studio GUI when called with no subcommand, or runs CLI/MCP/server modes when given a subcommand.

All subcommands run against the shared `ACTIVE_COMMANDS` registry (407 canonical donor operations plus existing baseline commands). Run `Numera-Wiz-cli commands list` to inspect the live count and command IDs.

## Global flags

| Flag | Description |
| --- | --- |
| `--data-dir <PATH>` | Local writable NTFS (Windows) or ext4 (Linux) directory for store state and logs |
| `--components-dir <PATH>` | Directory containing `ffmpeg` and `ffprobe` (needed only for bare developer builds without sibling `components/`) |
| `--access-profile <NAME>` | Effective profile for CLI/stdio, or the profile hosted by `serve` / HTTP `bridge` |
| `--help`, `-h` | Print help text |
| `--version`, `-V` | Print executable version (`1.0.0`) |

Diagnostics go to stderr. Command JSON and MCP frames go exclusively to stdout.

## Exit codes

| Code | Meaning |
| --- | --- |
| `0` | Success |
| `2` | Invalid input, validation error, unknown command, or unsupported settings |
| `3` | Missing object/profile/component or unsupported capability |
| `4` | Conflict, stale revision, expired/invalid plan, or busy owner |
| `5` | Authentication, authorization, path denial, or replay scope failure |
| `6` | Internal or unclassified error |
| `7` | Cancelled |
| `8` | Transport error or owner lifecycle failure |
| `9` | Partial batch failure |
| `10` | Resource limit, scratch exhaustion, or output storage full |

See [Agent compatibility](../agents/compatibility.md) for the exact `DomainError` code mapping.

## Command groups

| Group | Subcommands and purpose |
| --- | --- |
| `access` | `replay-scope create`; `profiles {create, inspect, list, update}`; `tokens {issue, revoke}` (`--json` supported) |
| `agents` | `setup --client {claude, codex, cursor, generic} [--output <PATH>]` to emit stdio MCP config |
| `artifacts` | Save an authorized verified artifact to a new client-side file |
| `config` | `import-ffmwiz` to import settings from a legacy FFmWiz config |
| `projects` | `notes`, `update-notes`, `list`, `create`, `inspect`, `package-plan` |
| `bins` | `add`, `rename` |
| `sequences` | `create`, `extract-subsequence`, `inspect` |
| `timeline` | `export-{edl, otio, fcp7, fcpxml, aaf, omf}`, `import-{otio, fcp7, fcpxml, aaf, omf}`, scene application commands |
| `clips` | Clip manipulation commands (move, trim, slip, remove, place patched, copy/duplicate) |
| `tracks` | `remove`, `gain`, `locked`, `enabled` |
| `markers` | Create, inspect, update, and navigate sequence/clip markers |
| `history` | `undo`, `redo` |
| `shortcuts` | `inspect`, `update` |
| `events` | `list`, `clear` |
| `media` | `probe`, `report`, `cut`, `encode`, `retime`, `join`, `split`, `burn-subtitles`, `edit-audio`, `normalize`, `capabilities {inspect, refresh, clear}`, `preview-frame`, `preview-segment`, `analyze-volume`, `analyze-loudness`, `contact-sheet`, `extract-cover`, `add-cover`, `remove-cover`, `replace-cover`, `analyze-stream`, `analyze-scenes`, `compare-video`, `compare-audio` |
| `effects` | `list`, `inspect`, `plan`, `apply` across all 481 canonical Annex B effects |
| `op` | `op <command-id> [--params <JSON> \| --file <PATH>]` to invoke any canonical ID in `CD01` to `CD34` |
| `gpu` | `status [--probe]`, `configure`, `benchmark` for multi-vendor GPU acceleration |
| `previews` | `observe`, `observe-timeline`, `scope {histogram, waveform, rgb-parade, vectorscope}`, `signal-statistics`, `observe-audio` |
| `chapters` | `inspect`, `wave-cues`, `export`, `import`, `remove` |
| `interchange` | `export-ale` |
| `metadata` | `patch` container and stream tags |
| `video-signaling` | `inspect`, `estimate`, `patch`, `patch-sar` |
| `disposition` | `patch` audio/subtitle dispositions |
| `assets` | `register-folder`, `folder-inspect`, `register`, `import-and-place`, `list`, `inspect`, `query`, `view-presets`, `timecode`, `update-timecode`, `scan-availability`, `metadata`, `update-labels`, `update-metadata`, `relink-review`, `relink`, `output` |
| `streams` | `resolve`, `clean`, `add`, `replace`, `extract`, `extract-batch`, `extract-folder`, `report` |
| `plans` | `inspect` |
| `jobs` | `plan`, `wait`, `submit`, `submit-media`, `inspect`, `list`, `cancel` |
| `batches` | `list`, `plan`, `encode-folder`, `plan-folder`, `plan-inspect`, `submit`, `inspect`, `cancel`, `wait` |
| `maintenance` | `plan`, `promotion`, `initialization`, `media-v2` owner data-generation checks and restoration |
| `logs` | `status` |
| `commands` | `list`, `schema` (live registry discovery) |
| `request` | `request [--file <PATH>]` to submit one bounded canonical JSON envelope (max 1 MiB) from file or stdin |
| `bridge` | `bridge [--transport stdio\|http] [--port 1578] [--token-file <PATH>] [--native-owner]` |
| `serve` | `serve [--port 1578] [--token-file <PATH>] [--open-browser]` |
| `doctor` | Report component readiness and FFmpeg/ffprobe fingerprints without opening a GPU or display |

## Key subcommand flags

### `effects`

- `effects list [--domain video|audio|transition|graphic|clip|project_parameter] [--category <TEXT>] [--search <TEXT>] [--gpu-only] [--runnable-only] [--limit 1..100] [--offset <N>]`
- `effects inspect <capability-id>`
- `effects plan <capability-id> [--param key=value]... [--prefer-gpu] [--width 16..16384] [--height 16..16384]`
- `effects apply <capability-id> --project <ID> --clip <ID> [--param key=value]... [--prefer-gpu]`

For Delay, Analog Delay, and Multitap Delay, a decay of zero (including values rounded to zero for FFmpeg) passes audio through without a delayed repeat or an added tail. Positive decay values retain the existing echo filter.

Annex B catalog counts: `481` total (`74` native, `348` composed, `28` component, `11` application, `20` documented unsupported, `461` admitted, `234` GPU-capable).

### `gpu`

- `gpu status [--probe]`
- `gpu configure [--mode max-throughput|balanced|max-quality|cpu-only] [--backend auto|cuda|vulkan|amf|qsv|vaapi|d3d11va|cpu-fallback] [--zero-copy true|false] [--playback true|false] [--decode true|false] [--filters true|false] [--encode true|false] [--render true|false] [--allow-cpu-fallback true|false] [--extra-hw-frames 4..64] [--reset]`
- `gpu benchmark [--codec h264|hevc|av1] [--frames 12..240] [--width <PX>] [--height <PX>]`

### `op`

Invoke any canonical command ID across `CD01` to `CD34`:

```sh
Numera-Wiz-cli op <command-id> --params '{"key":"value"}'
Numera-Wiz-cli op <command-id> --file params.json
```

### `bridge` and `serve`

- Both default `--port` to `1578` on `127.0.0.1`.
- `--native-owner` is valid only with `bridge --transport stdio` and conflicts with `--access-profile` and `--token-file`.
- `serve --open-browser` starts the loopback API and opens the paired embedded Web WASM UI.

## Command domain summary (`CD01` to `CD34`)

All 34 donor command domains map into `ACTIVE_COMMANDS` and can be invoked through typed subcommands, `op <command-id>`, `request`, or MCP.

| Domain | Scope | Example canonical IDs |
| --- | --- | --- |
| `CD01` | `application.preferences_cache` | `settings.schema`, `settings.update`, `cache.inspect`, `cache.prune`, `labels.presets.list` |
| `CD02` | `editing.audio_mixer_automation` | `mixer.inspect`, `mixer.strips.update`, `mixer.controls.update`, `automation.gestures.begin`, `automation.record.start` |
| `CD03` | `editing.audio_profiles` | `audio.profiles.inspect`, `audio.profiles.assign`, `audio.profiles.update`, `audio.profiles.apply`, `audio.profiles.save` |
| `CD04` | `editing.bins_asset_views` | `ui.asset_views.get`, `ui.asset_views.update`, `ui.asset_columns.list`, `assets.query`, `ui.asset_view_presets.save` |
| `CD05` | `editing.captions` | `captions.tracks.add`, `captions.add`, `captions.split`, `captions.merge`, `captions.export` |
| `CD06` | `editing.clipboard_import` | `assets.import_and_place` |
| `CD07` | `editing.clips` | `sequences.create_from_assets`, `bins.add_from_items`, `assets.offline.add`, `clips.attributes.apply`, `clips.attributes.reset` |
| `CD08` | `editing.collect_consolidate` | `projects.package_plan` |
| `CD09` | `editing.color` | `sequences.color.update`, `assets.interpretation.update`, `color.spaces.list`, `assets.color.inspect` |
| `CD10` | `editing.effect_presets` | `presets.list`, `presets.save`, `presets.apply`, `presets.remove`, `presets.rename`, `presets.export`, `presets.import` |
| `CD11` | `editing.graphic_templates` | `graphics.templates.list`, `graphics.templates.apply`, `graphics.templates.export`, `graphics.controls.update` |
| `CD12` | `editing.graphics` | `graphics.layers.add`, `graphics.layers.align`, `graphics.layers.distribute`, `graphics.layers.reorder`, `graphics.layers.reset` |
| `CD13` | `editing.masks_tracking` | `masks.add`, `masks.remove`, `masks.update`, `masks.vertices.update`, `masks.transform` |
| `CD14` | `editing.media_browser` | `assets.browser.roots`, `assets.browser.list`, `ui.media_browser.update`, `ui.media_browser.favorites.update` |
| `CD15` | `editing.multicam` | `multicam.create`, `multicam.angles.cut`, `multicam.angles.select`, `clips.synchronize`, `assets.merge_av`, `multicam.flatten` |
| `CD16` | `editing.music_remix_qualified_analysis` | `audio.remix.plan`, `audio.remix.inspect`, `audio.remix.revert` |
| `CD17` | `editing.narration_and_qualified_tts` | `narration.voices.list`, `narration.create_plan`, `narration.render_plan`, `components.install` |
| `CD18` | `editing.notes_metadata_events` | `ui.events.list`, `ui.events.clear`, `assets.metadata.inspect`, `assets.metadata.update`, `projects.notes.update` |
| `CD19` | `editing.project_sequence_core` | `projects.create`, `sequences.create`, `bins.add`, `assets.generators.add`, `clips.move`, `effects.*`, `markers.*` |
| `CD20` | `editing.project_tools_interchange` | `bins.search.add`, `ui.sequence_tabs.update`, `projects.close_many`, `projects.templates.save` |
| `CD21` | `editing.proxy_ingest` | `proxies.create_plan`, `proxies.attach`, `proxies.detach`, `previews.source_policy.update`, `projects.ingest.update` |
| `CD22` | `editing.relink` | `assets.availability.scan`, `assets.availability.inspect`, `assets.relink`, `assets.relink_plan`, `assets.replace_source` |
| `CD23` | `editing.sequence_tools` | `transitions.apply_defaults`, `audio.mix_peak_normalize.plan`, `sequences.simplify`, `ui.captions.visibility` |
| `CD24` | `editing.sequence_tools_nested` | `timeline.reverse_match_frame`, `clips.join_through_edits`, `timeline.through_edits.list`, `sequences.extract_subsequence`, `tracks.remove` |
| `CD25` | `editing.transcript_and_qualified_asr` | `transcripts.generate_plan`, `transcripts.update`, `transcripts.inspect`, `transcripts.search`, `components.list` |
| `CD26` | `editing.voice_capture` | `capture.settings`, `capture.start`, `capture.synchronize`, `capture.stop` |
| `CD27` | `media.analysis_scene` | `analysis.scenes.plan` |
| `CD28` | `media.analysis_scopes` | `analysis.scopes.request` |
| `CD29` | `media.exports_jobs` | `presets.list`, `presets.inspect`, `presets.save`, `presets.favorite`, `presets.import`, `presets.export` |
| `CD30` | `presentation.dock_workspaces` | `ui.panels.show` |
| `CD31` | `presentation.menus_dispatch` | `ui.layout.update`, `ui.panels.close`, `ui.locale.update`, `previews.transport.update`, `ui.appearance.update` |
| `CD32` | `presentation.shortcuts` | `shortcuts.list`, `shortcuts.inspect`, `shortcuts.update`, `shortcuts.remove`, `shortcuts.conflicts` |
| `CD33` | `presentation_and_edit_dispatch` | `ui.navigation.seek`, `ui.navigation.nested`, `ui.selection.at_time`, `clips.extend_nearest_edit`, `clips.move_tracks` |
| `CD34` | `presentation_and_edit_dispatch` | `ui.window.update`, `ui.focus.navigate`, `ui.focus.set`, `ui.workspaces.apply`, `ui.monitors.update` |

Note: `CD18`, `CD27`, and `CD28` share handlers with existing baseline commands (`ui.events.*`, `assets.metadata.*`, `media analyze-scenes`, `previews scope`). For full recipe examples, see [CLI cookbook](cookbook.md).
