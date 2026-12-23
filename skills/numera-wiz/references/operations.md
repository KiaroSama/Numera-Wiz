# Registry routes and limits

This is a route map, not a frozen tool schema. Always discover the identified
binary's active registry and read `commands.schema` before use. Commands can be
advertised while the current principal cannot call them. Qualification applies
to each operation/media/transport/package boundary separately.

| Canonical operation | Workflow / authority |
| --- | --- |
| `commands.list`, `commands.schema` | Live implementation/schema discovery. |
| `access.replay_scope.create` | Bootstrap own durable retry identity. |
| `media.probe` | Inspect authorized native media with a finite probe budget. |
| `media.report` | Prepare a bounded UTF-8 inventory from a registered probe in HTML, text or JSON. |
| `media.analyze.volume`, `media.analyze.loudness`, `media.analyze.audio_tracks` | Measure peak, RMS or EBU R128 loudness, or compare decoded signals across selected original tracks. |
| `media.analyze.reference`, `media.analyze.stream` | Measure PSNR and SSIM on aligned video frames or inspect original packets and decoded frames with exact timestamps. |
| `capabilities.inspect`, `capabilities.refresh`, `capabilities.clear` | Read or refresh FFmpeg/ffprobe observations and clear a matching component cache entry. |
| `media.preview_frame` | Decode one frame of an authorized registered video stream when the active registry provides this command. |
| `previews.observe` | Read a lossless image from an authorized source or exact committed sequence frame, or a short original PCM audio interval. |
| `timeline.preview_frame` | Read one exact visible timeline frame when available, with project-context and source grants. |
| `timeline.render_mixed` | Review a committed sequence range for a mixed FFV1/PCM export on an enabled MediaV2 generation. |
| `clips.place`, `clips.move`, `clips.link`, `clips.unlink`, `clips.split`, `clips.trim`, `clips.remove` | Edit exact project clips at the reviewed revision. Trim shortens each linked clip at its start, end or both and keeps later clips at their positions. |
| `clips.update` | Enable, disable or toggle selected clips and linked companions at the captured project revision. |
| `assets.register` | Durably register one native path or verified upload. |
| `assets.register_folder`, `assets.folder_inspect` | Durable bounded native folder snapshot and immutable creator-scoped inspection, including per-file failures/companion inventory. |
| `assets.list`, `assets.inspect`, `assets.output_suggest` | Authorized inventory, details and proposed absent output. |
| `streams.clean.resolve` | Pure explicit original-stream inventory resolution. |
| `streams.clean.report` | Bounded registered-asset selection report. |
| `streams.clean`, `plans.inspect` | Prepare/review one immutable cleanup plan. |
| `streams.extract` | Review packet-copy extraction of one registered stream to a fresh Matroska path. |
| `streams.extract.batch_plan`, `streams.extract.folder_batch_plan` | Review separate Matroska outputs using track types and ordinals. For a folder snapshot inspect the excluded rows and derived destinations. Submit the approved ID and hash via `batches.submit`. |
| `streams.add`, `streams.replace`, `audio.normalize` | Add or replace registered tracks with a verified stream plan, or normalize selected PCM tracks from independently measured loudness. |
| `config.import.ffmwiz` | Parse FFmWiz settings and read field diagnostics from the versioned import report. |
| `jobs.plan` | Review admitted FFmWiz packet-copy, short FFV1 retiming, CPU H.264 or CPU HEVC settings against the matching registered source. |
| `media.cut`, `media.split_plan`, `media.join` | Review original-keyframe cuts, split batches or ordered joins of compatible Matroska segments. |
| `audio.edit`, `media.retime` | Review ordered PCM sample ranges or change a registered short FFV1 picture's speed and direction. |
| `subtitles.burn` | Review embedded or registered SubRip, explicit SDR preservation or HDR tone mapping, and the retained audio tracks. |
| `media.encode`, `media.encode_folder_plan` | Review CPU H.264 or HEVC export with optional AAC, individually or from a retained folder snapshot. |
| `chapters.inspect`, `chapters.export`, `chapters.import`, `chapters.remove` | Inspect exact chapter ticks, export FFmetadata or review chapter replacement or removal. |
| `chapters.wave_cues` | Read original RIFF or RF64 cue offsets, lengths and labels from an authorized asset. |
| `disposition.patch` | Review a stream-copy plan with explicit audio or subtitle flag changes. |
| `metadata.patch` | Review explicit container or original-stream tag changes for a fresh Matroska file. |
| `jobs.submit`, `jobs.inspect`, `jobs.list`, `jobs.cancel` | Run, observe/page and control accepted jobs. Submission/cancellation are durable. |
| `streams.clean.batch_plan`, `batches.plan_inspect` | Review 1-64 explicit batch candidates and frozen member outcomes. |
| `batches.submit`, `batches.inspect`, `batches.list`, `batches.cancel` | Run, inspect/page and cancel a reviewed batch. Submission/cancellation are durable. |
| `artifacts.list`, `artifacts.manifest`, `artifacts.read_chunk` | Authorized verified output discovery and bounded bytes. |
| `access.profiles.create`, `access.profiles.inspect`, `access.profiles.update`, `access.profiles.list` | Protected owner setup; update uses exact revision and full replacement grants. |
| `access.profiles.put` | Legacy protected-owner profile mutation; prefer create/update. |
| `access.tokens.issue`, `access.tokens.revoke` | Protected owner file-delivered audience credentials and selected revocation. |
| `access.credentials.issue` | Internal scoped bridge credential bootstrap; not an agent export mechanism. |
| `logs.status` | Protected-owner logging health only. |
| `maintenance.plan`, `maintenance.migrate`, `maintenance.inspect` | Explicit protected-owner stopped-root generation workflow; preserve raw plan/retry identity. |

The Rust CLI also implements `doctor`, desktop/browser startup, bridge startup,
protected file-delivery helpers and `artifacts save`. They are composition/client
operations rather than additional MCP tools. Accepted-job observation is repeated
`jobs.inspect`; there is no `jobs.watch` MCP operation. `batches wait` is a native
CLI observer over the batch inspection contract. `jobs wait` adds a bounded
native-client observation loop over `jobs.inspect`; it is not a server mutation.

Cleanup selectors preserve original-index semantics, separate audio/subtitle
partial ordering, original language/title predicate matching, ordered per-field
tag patches, independent preservation choices and explicit no-match handling.
Language matching is normalized exact matching (`en` differs from `eng`); title
matching is substring OR, not regex. Unlisted retained streams append in source
order; missing/dropped indices do not reappear. A no-match skip produces no
artifact. Read the current schema for the exact tagged-variant fields.

## Common registered-media queries

- To enumerate FFmpeg codecs and filters while leaving hardware idle, use
  `capabilities.refresh` with `{"params":{"components":true,"devices":false}}`.
  Read `advertised` and `cpu_round_trip` separately. `hardware: "unknown"`
  means the request made no device observation. A device request needs
  explicit native-owner authority and a user request to check the hardware.
- To save a registered probe inventory, call `media.report` with `asset_id`
  and choose HTML, text or JSON. In Stream Cleanup, use **Media inventory
  report**. In the CLI, use `media report --asset ID --format json --out PATH.json`.
  For text or JSON over MCP, check `document_sha256` before delivering the
  UTF-8 bytes in `document`.
- For a chapter-only sidecar, use `chapters.export` with
  `{"params":{"asset_id":"ASSET_ID","include_global_metadata":false}}`.
  Return the `ffmetadata` text and its `sha256`. `chapters.inspect` supplies
  the original ticks and rational time bases for review.
- To import a chapter document when `chapters.import` is active, pass the text
  in `ffmetadata`, the registered `asset_id` and a fresh `.mkv` `output`.
  Set `include_global_metadata` to `true` only to apply the document's listed
  container tags. Review the exact chapter ranges before submitting the plan.
- To make original audio stream 2 the sole default of its type, use
  `disposition.patch` with
  `{"params":{"asset_id":"ASSET_ID","output":"ABSOLUTE_NEW_FILE","patch":{"stream":2,"exclusive_default":true}}}`.
  Confirm the original stream kind in the source probe and check the returned
  flags before submitting the reviewed plan. Its peers lose only `default`.
- To set a tag on original stream 2 when `metadata.patch` is active, use
  `{"params":{"asset_id":"ASSET_ID","output":"ABSOLUTE_NEW_FILE.mkv","patch":{"target":{"scope":"stream","index":2},"set":{"title":"Commentary"}}}}`.
  For a container tag, set `target` to `{"scope":"global"}`. Put tag names to
  delete in `remove`. Review the returned plan before submitting its ID and hash.
- To remove the second audio track from several files, use the shared intent
  in `streams.clean.batch_plan` with `audio_selection` set to
  `{"selector":{"mode":"exclude_type_ordinals","values":[1]},"no_match":"reject"}`.
  Resolve each requested position before reordering streams. Review each
  candidate's outcome and retain the approved output paths, plan ID and hash.
- To read one decoded source frame, query `media.preview_frame` with `asset_id`,
  `stream_index` and zero-based `frame`. The result carries a 160 × 90 RGBA
  frame in `rgba_base64` together with its source content digest.
- To view one timeline frame, discover `timeline.preview_frame` and supply the
  project in `context.project`, plus `sequence_id`, current `revision`, and
  `at` as an exact sequence-frame time. The result identifies the visible
  registered or solid-color occurrence, or a gap.
- For a mixed export, supply the project, committed sequence revision and exact
  reviewed range to `timeline.render_mixed`. Check the returned source bindings
  and output profile. Submit the exact plan JSON as `jobs.submit`'s
  `media_plan_json` and retain it with the replay identity. Use
  `artifacts.manifest` for the accepted job's verified output.
- To trim timeline clips, call `clips.trim` with exact `head` and `tail`
  rational durations and `link_policy: "expand"`. Use a project context with
  the expected revision and a retained mutation identity. Reinspect the
  accepted revision before using its clips in a new plan.
- To change clip contribution, call `clips.update` with captured `clip_ids`,
  `link_policy: "expand"` and `enabled` set to `true`, `false` or `"toggle_each"`.
  Supply the expected project revision and retain the same mutation identity on
  a retry. Use `clips update --clip ID --enabled toggle-each` in the CLI.
  Check the accepted revision and use project Undo if requested.
- In development builds, apply Minimax from **Picture effects** or use
  `effects.add` with `capability_id: "nw.video.morphology.min_max"`.
  Discover the current schema first. Choose minimum, maximum, opening or
  closing, the channels and direction, and a radius of zero to four pixels.
  The hosted Linux CPU test covers a horizontal maximum on red, source-clock
  holds, and matching sequence still and render pixels. Packaged qualification
  for desktop, browser, CLI, and MCP is pending.
- To grade an opaque RGB8 clip, choose **Add RGB curves** in **Picture effects**
  or inspect `effects.add` and `effects.update` for `nw.video.color.curves`.
  Supply the Master, Red, Green and Blue point arrays for `pchip`. Use 2–16
  ordered `input_code` and `output_code` byte pairs per channel, with input
  endpoints at 0 and 255. Master applies after the color channels. The CLI
  accepts `clips add-curves --red 0:0,128:165,255:255` with the ordinary write
  context. On `clips update-curves`, pass the existing effect ID and all
  intended curve flags, bypass and hold keys. Omitted RGB channels use identity.
  On an enabled finite solid in an opted-in RGB8 straight-alpha sequence, add
  an Alpha map to its sole Curves effect with `--alpha '0:0,128:96,255:192'`
  or the matching `effect.settings.alpha` array. Updating without Alpha clears
  its previous map. Bypass and hold keys apply to all curves. Use a plain opaque
  finite solid or black under the composited foreground.
- To review a program audio peak, open **Mix peak review** or query
  `audio.mix_peak_normalize.plan` for an exact range of up to two seconds
  on an admitted 48 kHz stereo sequence. Review the measured peak,
  proposed gain, adjusted peak and source revision. Apply any mix
  changes through a separate reviewed project edit.
- To encode a folder, capture it with `assets.register_folder`, then use
  `media.encode_folder_plan` with its exact ID and hash. Inspect the excluded
  entries and derived output paths. Pass the nested plan ID and hash to
  `batches.submit` and inspect each child job.

Keep-everything can plan a verified Rust byte copy. Current admitted remux uses
FFmpeg and bounded packet/structure/tag assertions with exact rational clocks;
it does not imply universal container/codec or decoded-content identity.
File-time policies are `new`, `preserve_best_effort`, `require_reviewed`; they do
not clone ACLs or change packet clocks. Exact deadlines and file-time snapshots
that affect a plan must be reviewed with its immutable hash.

Batch planning consumes explicit registered candidates with explicit failure and
unresolved-index policies. Per-member execution/verification outcomes remain
visible; partial failure must not be summarized as full success. The bounded
folder intake records at most 32 manifest entries and inventories/excludes
companions; it does not associate/publish companion copies. Full folder and
companion FFmWiz/MuxCls behavior still requires broader implementation/evidence.
Do not synthesize an unregistered conversion/editor command by passing raw
FFmpeg argv through a cleanup schema.

The standard offline payload, complete F01-F15, full MuxCls, editing/preview,
cross-client/package parity and owner hardware qualification remain broader
obligations. They are not supplied by adding plugin metadata. A missing active
command or `CAPABILITY_UNAVAILABLE` is a concrete implementation boundary.

## Timeline edits and caption sidecars

Confirm each command in the live registry and check its grant. Load the
committed project, sequence and revision before building the request.

- **Save committed captions as WebVTT.** Send the read-only
  `captions.export_vtt` command with `sequence_id` and the captured
  `revision` in `params`, and the project ID in `context.project`. Verify
  the UTF-8 `document` against `document_sha256`. A successful query has
  no durable receipt. Save a nonempty cue set to a fresh authorized path. Use
  **Prepare WebVTT**, then **Save WebVTT**. The typed CLI saves the same bytes.

  ```text
  Numera-Wiz-cli timeline export-captions --project PROJECT --sequence SEQUENCE --revision REVISION --format vtt --out captions.vtt
  ```

- **Join through edits in one Undo.** Find eligible cuts with
  `timeline.through_edits.list` on the captured track or use **Through edits**
  in the editor. Send `clips.join_through_edits` with
  `adjacent_clip_pairs`, each with `left_id` and `right_id`, and
  `attribute_equality_policy: "exact"`. Keep every pair in one sequence.
  Include the expected project revision and a retained mutation identity.
  One incompatible or duplicate cut rejects the batch. Check `created.joined_count`,
  the accepted revision and receipt before continuing. The typed command is
  `clips join-through-edits` with a repeated `--pair LEFT,RIGHT`.

- **Copy a timeline range.** Use **Make subsequence** in the editor or
  `sequences.extract_subsequence` with the original `sequence_id`,
  `track_ids`, exact half-open `range`, `name` and `source_removal: false`.
  Both endpoints must align with every selected track clock. Every member of a
  copied current link group must be on a selected track and intersect the range.
  Check `created.sequence_id`, `created.tracks` and the edit receipt. One
  Undo removes the copy. The original stays in place. The typed CLI route is
  `sequences extract-subsequence`.
