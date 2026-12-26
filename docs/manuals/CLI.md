# Command-line manual - development implementation

Use an identified GitHub Actions executable. Ordinary builds and tests belong in
GitHub Actions. The current desktop composition includes the shared cleanup UI;
it is not the complete editor, standard portable media package or qualified release.

## Start and attach

Global options include `--data-dir <directory>`, `--components-dir <directory>`
and `--access-profile <name>`. For CLI requests the last option selects the
effective caller; without it native CLI uses protected local-owner authority.
Stdio defaults to agent, while serve defaults to browser. In serve/HTTP bridge
the option selects the stored profile hosted by the owner-controlled listener.
Standalone CPU packages use their embedded FFmpeg and ffprobe helpers. For a
bare development executable, select an admitted `--components-dir` containing
both tools (`ffmpeg.exe` and `ffprobe.exe` on Windows). The Linux-only fixture
profile serves the hosted regression jobs. Discovery remains available when
media preparation reports `COMPONENT_UNAVAILABLE`.

Portable Windows and Linux executables default to the executable directory.
An explicit `--data-dir` can select the existing state used by a previous
development build.
Each root has protected state and runtime subdirectories and one compatible owner.
Use ext4 on Linux or NTFS on Windows. If startup reports
`RESTORATION_UNAVAILABLE`, select a root on a supported volume with `--data-dir`.
`FILESYSTEM_ERROR` during owner startup means a filesystem operation failed.
Check free space and write access. `COMPONENT_CHANGED` means the installed
embedded media differs from the executable. The application leaves the
mismatched profile in place.
An incompatible active binary/registry returns `OWNER_VERSION_CONFLICT`. Accepted
jobs survive a CLI/GUI/stdio client exit; an interrupted owner records recovery
facts. Never delete or replace live state to bypass a lock or version conflict.

| Invocation | Behavior |
|---|---|
| `numera-wiz commands` | Inspect the live shared registry. |
| `numera-wiz request --file request.json` | Submit one canonical request, including supported durable mutations. |
| `numera-wiz request` | Read at most 1 MiB of strict JSON from stdin. |
| `numera-wiz` | Open the human media/cleanup/job workspace in a desktop build. |
| `numera-wiz serve --open-browser` | Open the same-build browser UI with one-use pairing on exact port 1578. |
| `numera-wiz serve --port 1578 --access-profile operator --token-file <new-file>` | Retain the explicit public API/MCP listener and export a scoped token. |
| `numera-wiz bridge --access-profile operator` | Run official stdio MCP under the stored named profile. |
| `numera-wiz bridge --transport http --token-file <new-file>` | Retain direct HTTP MCP under the default discovery-only agent profile. |
| `numera-wiz doctor` | Report configured FFmpeg/ffprobe fingerprints and component readiness from the owner. |

A busy requested port returns `PORT_IN_USE`; it is never incremented silently.
The public listener drains after public client/service/work leases end; private
background jobs and a native editor can continue. Reopening the port invalidates
its earlier credentials. Owner and client requests have finite timeouts and limits.

## Ordinary composable commands

The following commands use the same canonical owner port, access profile,
strict schemas and typed JSON responses as request/MCP. Run any command with
`--help` for its options. Output is JSON. See [channel arithmetic commands](MCP.md#channel-arithmetic).
See the [RGB Curves commands](CURVES.md#use-the-cli) for exact color maps and
optional Alpha maps on generated solids.

To transfer selected effects, save one `clips copy` result as a JSON file and
inspect the source clip's effect IDs. Run `clips paste-picture-effects` with
`--clipboard`, the destination `--clip`, and one `--effect` per source ID.
Supply the same project and captured revision, plus the usual replay scope and
idempotency key. The result lists fresh destination IDs in source order.

| Command | Purpose |
|---|---|
| `commands list` / `commands schema ID` | Inspect the active registry and one parameter schema. |
| `media probe PATH` | Probe an authorized source. |
| `media report --asset ID [--format html\|text\|json] [--out PATH]` | Prepare a declared media inventory and optionally save its verified bytes to a new file. |
| `media contact-sheet --asset ID --stream-index INDEX [--out PATH.png]` | Verify a short registered video clock and prepare five percentage samples as a PNG. |
| `media extract-cover --asset ID --stream-index INDEX [--out PATH]` | Extract one original PNG or JPEG cover up to 96 KiB from Matroska or MP4-family media and optionally save a verified new file. |
| `media add-cover --asset ID --image ID --out PATH` | Review a new Matroska or MP4 output with one separately registered PNG or JPEG cover. |
| `media remove-cover --asset ID --stream-index INDEX --out PATH` | Review removing the original trailing cover from a supported Matroska or MP4 source. |
| `media replace-cover --asset ID --stream-index INDEX --image ID --out PATH` | Review replacing the original trailing cover with a registered PNG or JPEG. |
| `media preview-frame --asset ID --stream INDEX --frame N` | Decode the selected video frame into a bounded 160 × 90 RGBA preview. |
| `previews observe --asset ID --stream INDEX --frame N` | Return an inline PNG from the registered source monitor with exact observation metadata. |
| `previews observe-timeline --project ID --revision REV --sequence ID --at NUM/DEN` | Return the selected committed timeline frame as an inline PNG with sequence and source timing. |
| `previews observe-audio --asset ID --stream INDEX --start-sample START --end-sample END --sample-rate RATE --channel-layout mono` | Return a half-open interval of an original PCM track as inline WAVE with its original sample rate and layout. |
| `media preview-segment --asset ID --video-stream INDEX [--audio-stream INDEX] [--out MP4]` | Prepare a temporary two-second source preview and optionally save its verified MP4. |
| `timeline preview-frame --project PROJECT --sequence SEQUENCE --revision REV --at TIME` | Decode the visible picture at one exact sequence-frame boundary, with `TIME` as an integer or fraction. |
| `media capabilities inspect` | Read the FFmpeg/ffprobe fingerprints and cached component observations. |
| `media analyze-volume --asset ID --stream INDEX` | Measure peak, RMS and decoded samples per channel for one registered audio stream. |
| `media analyze-loudness --asset ID --stream INDEX` | Measure integrated loudness, true peak, range and gating for a registered audio stream. |
| `media analyze-stream --asset ID --stream INDEX --kind packets --first N --limit COUNT` | Scan the stream and read up to 64 rows of exact packet observations. Use `--kind frames` to inspect decoded video or audio frames. |
| `media compare-video --reference ID --reference-stream INDEX --candidate ID --candidate-stream INDEX --frames COUNT` | Measure PSNR and SSIM for aligned decoded video windows. |
| `media compare-audio --asset ID --stream INDEX --stream INDEX` | Compare two to sixteen original audio tracks for matching decoded samples and formats. |
| `media capabilities refresh --force` | Read advertised formats, codecs and filters and check a CPU FFV1 round trip. |
| `media capabilities refresh --devices` | Also check H.264 and HEVC NVENC on the default NVIDIA device with owner authority. |
| `media capabilities refresh --h264-mirror-job JOB_ID` | Verify a completed strict H.264 NVENC mirror on the exact selected Ada device and return a receipt. |
| `media capabilities clear --fingerprint SHA` | Clear the matching component report from owner memory. |
| `chapters inspect --asset ID` | Read exact chapter ticks, time bases and tags from the registered probe. |
| `chapters wave-cues --asset ID` | Read original RIFF or RF64 cue sample offsets, recorded region lengths and labels. |
| `chapters export --asset ID` | Return original or retimed UTF-8 FFmetadata and its SHA-256 digest. |
| `interchange export-ale --asset ID [--asset ID] [--frame-rate 24] [--out PATH]` | Export selected registered asset metadata as an Avid Log Exchange document with its digest. |
| `chapters import --asset ID --out PATH --ffmetadata CHAPTERS.txt` | Review a chapter replacement in a new Matroska file. Add `--include-global-metadata` to apply authored container tags from the document. |
| `chapters remove --asset ID --out PATH` | Review a stream-copy plan that removes chapters and preserves the retained streams and their metadata. |
| `metadata patch --asset ID --out PATH --patch PATCH.json` | Review explicit changes to container tags or to one original stream in a new Matroska file. |
| `video-signaling patch-sar --asset ID --stream N --sar N/D --out PATH.mkv` | Review a signal-only sample aspect ratio edit on one admitted H.264 Matroska stream. |
| `video-signaling patch --asset ID --stream N --range full\|limited --out PATH.mkv` | Review a signal-only range change for one explicitly tagged 8-bit 4:2:0 H.264 stream in Matroska. |
| `disposition patch --asset ID --out PATH --stream INDEX --exclusive-default` | Review a plan that makes an audio or subtitle stream the only default of its type. |
| `assets register PATH --replay-scope SCOPE --idempotency-key KEY` | Register one source with durable retry identity. |
| `assets list` / `assets inspect ID` / `assets output ID` | Page assets, inspect one, or suggest a new output. |
| `streams resolve --streams-file STREAMS.json --intent-file INTENT.json` | Resolve a bounded explicit original-stream inventory. |
| `streams report --asset ID --intent-file INTENT.json` | Inspect selection counts; repeat --asset for up to 64 assets. |
| `streams clean --asset ID --out PATH --intent-file INTENT.json` | Prepare a cleanup plan for separate review and submission. |
| `streams clean --asset ID --out PATH --intent-file INTENT.json --replace-reviewed` | Review explicit replacement of the existing destination. Submit the returned plan and hash to execute it. |
| `streams extract --asset ID --stream INDEX --out PATH` | Review packet-copy extraction of one original stream. Use `.mkv`, `.mka` for audio, or `.srt` for an admitted Matroska SubRip track. |
| `streams extract-batch --file EXTRACTION.json` | Review up to 64 distinct Matroska outputs from registered files, including assets registered from a folder. |
| `streams extract-folder --file FOLDER-EXTRACTION.json` | Resolve one track type and ordinal per source in a retained folder snapshot, with derived Matroska destinations in a separate directory. |
| `plans inspect ID` | Inspect the exact admitted plan and its hash. |
| `jobs plan --asset ID --file IMPORT.json` | Review an admitted FFmWiz packet-copy, FFV1 retime, H.264, HEVC, AV1, VP9 or MPEG-4 job against its registered source. |
| `jobs submit --plan ID --plan-hash HASH --replay-scope SCOPE --idempotency-key KEY` | Submit the reviewed immutable plan. |
| `jobs inspect ID` / `jobs list` | Inspect execution or page authorized jobs. |
| `jobs cancel ID --replay-scope SCOPE --idempotency-key KEY` | Request cancellation of the selected accepted job. |
| `artifacts list` / `artifacts manifest --artifact-id ID` | Page authorized outputs or inspect one exact object. |
| `artifacts read-chunk --artifact-id ID --expected-sha256 SHA` | Read a bounded base64 chunk; optional --offset and --length. |
| `logs status` | Inspect owner log health under current owner authority. |
| `projects list/create/inspect`, `sequences create/inspect` | Discover readable projects; create and inspect durable project/sequence state. |
| `tracks set-enabled TRACK --enabled false` | Disable a track at the expected project revision while preserving clip identities. |
| `tracks remove TRACK --sequence SEQUENCE` | Remove an empty, unlocked track with no live dependents at the expected project revision. |
| `clips update --clip CLIP --enabled toggle-each` | Invert each selected clip and its linked companions. Also accepts `true` or `false`. |
| `timeline remove-gap --sequence ID --track ID --start A --end B` | Close an empty range and move later clips on the selected tracks. Repeat `--track` for linked tracks. |
| `clips place/move/link/unlink/split/trim/slip/remove`, `history undo/redo` | Apply revision-checked project edits and retained history. |
| `markers wave-projection --project ID --clip ID --revision N` | Read original WAVE cues at their exact positions in a committed audio clip. |

`clips trim --clip ID --head 1/4 --tail 0/1` removes a quarter second from the
start of the selected clip and every linked clip. Use the usual project,
expected revision, replay scope and idempotency options. The trim amounts must
land on every affected track's time grid and leave each clip with a positive
duration. Undo restores the original source ranges and positions.

`clips slip --clip ID --delta -1/4` moves the source window of that clip and
its linked companions a quarter second earlier. Each clip keeps its timeline
position and duration. Slip requires sufficient source material and an offset
on each affected track's grid. Supply the same project write options as trim.

Use `sequences create --straight-alpha` to enable the same RGB8 source-over
policy as the New sequence form. The canonical `sequences.create` request
sets `settings.composition` to `encoded_rgb8_straight_source_over_v1`. Use the
fourth `clips place --rgba` channel for straight alpha on a finite solid.
The Program frame, PNG and mixed render blend one translucent generated
solid over a plain opaque solid or black. They return opaque RGB8 output.
The foreground can also use one [Curves Alpha map](CURVES.md#use-the-cli)
with a plain opaque base. The legacy finite render and track interchange
profiles reject this setting.

See the [project command guide](PROJECTS.md) for exact fractions, expected
revisions, typed examples, source rights and bounded snapshot/history behavior.

List commands accept `--limit`, `--cursor` and `--replace-snapshot`.
`numera-wiz projects list --limit 64` discovers the complete authorized catalog
under the current 64-project store bound. It uses `projects.list`, with no project
context, replay scope, idempotency key or durable receipt. Pages default to 128
items (range 1 through 512). The six common-header fields and additive current
authorization observations, ascending UUID order,
current Read filtering, continuation binding, shared quotas and catalog-only
cross-project ticket retirement are documented in the
[project catalog contract](PROJECTS.md#project-catalog). Stored operating profiles
need a deliberate `projects.list` grant through the existing owner-reviewed
[revision-checked policy update](#authority-and-errors).

Cleanup planning accepts `--file-times new|preserve_best_effort|require_reviewed`.
Relative native paths resolve against the CLI process working directory before
the same canonical authorization checks. Input JSON documents are individually
limited to 1 MiB, reject duplicate keys and still share the aggregate request
budget. They are data, never executable configuration.

A practical cleanup sequence is:

1. Run `access replay-scope create --json` and retain its returned replay_scope.
2. Run `assets register INPUT --replay-scope SCOPE --idempotency-key register-1`;
   retain the returned asset ID.
3. Use [cleanup-keep-all.json](../../examples/cleanup-keep-all.json), or edit an
   explicit copy with the desired original-stream selectors and preservation.
4. Run `streams report --asset ASSET --intent-file INTENT.json`, then
   `streams clean --asset ASSET --out NEW_OUTPUT --intent-file INTENT.json`.
5. Review `plans inspect PLAN`, including source/output, selected indices,
   preservation, argv and limits. Submit its exact hash with `jobs submit`.
6. Inspect the returned job, then its artifact manifest; save a verified client
   copy when needed using the command below.

Durable typed commands require an explicit retained scope and operation key.
Without --request-id the request ID is deterministically derived from the command,
scope and key, so a separate CLI retry retains the same identity. An explicit
--request-id can be retained too. Reuse the same scope/key/parameters after a
lost response. Changed content returns IDEMPOTENCY_CONFLICT. These commands
never silently allocate a new mutation scope during a retry.

## Engine capability reports

On Windows x64, the local owner can request an exact observation with
`media capabilities refresh --h264-mirror-job JOB_ID`. Use a completed
`h264_nvenc_cqp18` horizontal mirror job with the six-picture SDR source
described under Verified CPU mirror. Keep its original source and published
output available. The request checks the retained native closure, source and
artifact, driver, device and component identities, presentation clock and
decoded samples. It returns `h264_mirror_receipt` with the observed job and
measurement. Request a fresh observation each time you need it.

To compare two retained verified mirror reviews, use
`media capabilities refresh --h264-mirror-job JOB_ID --h264-mirror-pair pair.json`.
Use a completed **Verified NVIDIA mirror** job as the witness. Review both
routes for the same registered clip and new destination, then put their exact
references in the file.

```json
{
  "cpu": {"id":"<CPU plan UUID>","sha256":"<CPU plan SHA-256>"},
  "nvidia": {"id":"<NVIDIA plan UUID>","sha256":"<NVIDIA plan SHA-256>"}
}
```

The result includes both plan references, the earlier review expiry and one
pair SHA-256 under `h264_mirror_receipt.pair_review`. This command reviews
the pair. Submitting an individual plan uses the normal job command.

Use `media capabilities refresh` to populate the owner process cache. The
fingerprint incorporates the operating system, architecture and both executable
digests. A forced refresh reads fresh lists and runs the fixed software check.
An exercised CPU round trip means one generated frame was encoded to FFV1 in
Matroska, decoded and compared with the expected samples. A failed check is
returned without caching its result.

Ordinary inspection and refresh report hardware as `unknown`. An explicit
`--devices` refresh tries each advertised NVENC encoder using one generated
frame and compares the samples returned by software decode. Results distinguish
an absent encoder, a failed route and a verified round trip. These two results
cover encoding on the default device and are measured again on every request.
On Windows x64, these probes share one NVIDIA slot across Numera Wiz data roots
for the current OS user. If a probe's process tree cannot be confirmed closed,
subsequent NVIDIA requests retain the existing reservation and report an error.
Clear accepts the exact fingerprint from a report and affects only that
in-memory component entry. Restarting the owner resets the cache.

## Import FFmWiz settings

```text
numera-wiz config import-ffmwiz --input config.env --out imported-job.json
```

The command reads up to 64 KiB of UTF-8 and resolves relative media paths
against the configuration file's directory. The report contains the versioned
settings and any malformed, unknown, duplicate or unresolved assignments with
their line numbers. The shipped FFmWiz template leaves its two paths blank.
The `input_valid` field records whether the import has line or path errors.
The report calls out the effective request for `de` audio selection and whether
the configuration groups tags, chapters and dispositions for preservation or
omission. These policy notes apply to the last valid assignment of each field.
The `--out` option creates a new report file.

The desktop and browser workspaces also have an **Import FFmWiz settings** panel
in Stream Cleanup. Paste the configuration and enter its directory on the media
engine to review the same settings and line diagnostics.

Register the media source, then use its ID to review an admitted packet-copy
configuration. The import must name that source and its new output. Set both
codecs to `copy`. FFmWiz numeric track choices start at zero within each
stream type.

For duplicate-only audio selection, use `audio_tracks=d`. The planner keeps
the first original track from each group with matching decoded signal, packet
timing and content, codec, tags and dispositions. It retains small or
uncertain tracks and tracks labeled for different languages. This review
requires current audio analysis and Cleanup access and covers at most 16
original audio streams.

Use `audio_tracks=e` to remove a track only when the FFmWiz sparse rules agree
using both the declared duration and the authenticated original packet span.
This is a packet-size and bitrate check. The planner retains a track when its
timing is unverified or the classifications differ. If every track qualifies
for removal, it retains the first non-empty original track, or the first
original track if all are empty. Use either `audio_tracks=de` or `audio_tracks=ed`
to apply both rules in one review. Both spellings use the same selection.
Duplicate checks preserve tracks with different timing or metadata. Sparse
checks use original packet sizes and clocks.

```text
numera-wiz jobs plan --asset REGISTERED_ID --file imported-job.json
```

The planner returns the same review and semantic hash as an equivalent
`streams clean` request. Submit the reviewed ID and hash with `jobs submit`.
Missing fields and unsupported settings return a field error. Import itself
continues to describe all 40 fields.

## Canonical operations

Use `media contact-sheet` or the **Source contact sheet** control in Cleanup
to save a 3×2 PNG. Images are laid out left to right, then top to bottom at
10%, 25%, 50%, 75%, and 90% of the selected original video's declared
duration. The images use the decoded original orientation. The lower-right
cell is blank. The report lists each exact
percentage position and the actual PTS of the containing frame. The MCP query
`media.contact_sheet` returns the same report and image bytes.

The owner checks all decoded frames for zero-origin constant cadence before
returning the sheet. This route covers 5–100 frames at 1–120 fps, up to 60
seconds, with an exact stream duration, a source file up to 128 MiB and a
decoded raster up to 8,294,400 pixels. Missing timing, irregular cadence, and
incomplete scans fail explicitly.

Use the absolute original stream index for `media extract-cover`. In the
desktop or browser app, open **Attached cover** below **Original stream
inventory**, choose the matching PNG or JPEG stream, then prepare and save
the image. The MCP query `cover.extract` returns the same encoded bytes and
SHA-256. The operation reads the verified registered original without
changing it. The selected stream must be marked as an attached picture in
the registered Matroska or MP4-family source.

Run `media add-cover --asset VIDEO_ID --image IMAGE_ID --out new.mkv`, or
open **Add cover** on the registered video's cleanup panel in the desktop or
browser app. Register the image first. The review names the new output stream and
image SHA-256. Submit its plan ID and hash with `jobs submit`. This route
accepts a Matroska video without an existing cover and preserves its admitted
timed streams, TrueType attachments and chapters.

For an admitted original `.mp4`, use a fresh `.mp4` output. This profile needs
one default 8-bit 4:2:0 H.264 High track, with an optional default 48 kHz
stereo AAC LC track. It requires the supported `isom` brands and tags and an
original with no chapters or cover. Review checks the recorded MP4 cover atoms
and refuses hidden or ambiguous cover data. The job compares the original
packet bytes, clocks, track time bases, codec fields and tags before publication.
The MP4 cover records its image type and exact bytes in a cover atom.

For an admitted Matroska or MP4 file with one trailing PNG or JPEG cover, pass
its original stream index to `media remove-cover` or `media replace-cover`.
For MP4 edits, use the same timed-track profile above and a fresh `.mp4` path.
Review the exact plan in the CLI or the desktop and browser **Edit cover** panel.

`media report` exports declared container and stream metadata from one
registered probe. Choose `--format html` (the default), `text`, or `json`.
Every document is UTF-8 and capped at 32 KiB. The result identifies the
registered source digest and the SHA-256 of the document. To save the exact
document, use a new `--out` path ending in `.html`, `.txt`, or `.json`
to match the chosen format. Use the analysis commands to measure the media.

`media compare-video` accepts one to eight frames. Use `--reference-start`
and `--candidate-start` for zero-based positions in the original video
streams. Choose matching dimensions, aspect ratio, color fields and frame
timing. Each decoded input window has an 8 MiB bound. The result identifies
both sources and reports per-frame PSNR and SSIM in decoded 8-bit RGB.

`media preview-frame` addresses the original stream index and a zero-based
decoded frame index. The JSON result includes the selected asset and content
digest, dimensions and `rgba_base64`. The CPU decoder fits the picture to the
preview area and fills any remaining space with black.

`media preview-segment` takes original stream indices and returns the byte
digest, MIME codec string and fragment offsets for an admitted SDR source. The
manifest expires after 45 seconds. Add `--out source-preview.mp4` to prepare
and save the same bytes the browser plays. The client verifies the byte count
and SHA-256 before publishing a new file. See [preview delivery](MCP.md#source-frame-preview).

For a committed sequence, `timeline preview-segment --project PROJECT --sequence
SEQUENCE --revision REVISION --start 0 --end 2 --out program-preview.mp4`
saves the verified short preview for that exact range. The range can be up to
two seconds and must align with both sequence clocks. Use the exact project and
source grants. The output is a client file and does not create an export job.

Add `--continuous` to save the program stream for a longer aligned range.
The bound is ten minutes and 256 MiB. The owner verifies the media fragments
and rechecks source and project access as it sends them. The CLI verifies all
delivered bytes against the staged file before publishing the new MP4. Ctrl+C
can stop the copy before publication. The scoped profile needs both
`previews.program_playback` and `previews.program_segment`.

Add `--resolution hd720p` to either program preview command for 1280 × 720
output. HD preview accepts an aligned range of up to two seconds at up to
30 fps. Omit the flag or use `--resolution compact` for the 320 × 180
preview.

`timeline export-edl` writes a non-drop picture cut list and returns its reel
map. `timeline import-edl` takes a UTF-8 file and optional JSON reel map, then
applies the cuts as one edit on the selected picture track. The import requires
the track's frame rate and expected project revision. [CMX 3600 commands](PROJECTS.md#export-a-cmx-3600-cut-list)

`assets register` accepts a single static PNG or JPEG of up to 32 MiB and
12,000,000 pixels. File contents determine the input format. For a registered
still, use `media preview-frame --asset ID --stream 0 --frame 0`. Animated
images and image sequences require a separate intake route.

`previews observe` selects the same original registered source stream and
zero-based decoded frame index. Its JSON result contains a 160 × 90 PNG in
`png_base64` and metadata covering the source digest, emitted frame index,
original timing when available, graph and component digests, and the PNG
byte count and digest. The source monitor fits the picture inside black
padding. Each response carries up to 96 KiB of PNG bytes before base64.

`previews observe-timeline` uses the same 160 × 90 frame as the timeline
monitor at an exact sequence-grid position. The result identifies the captured
revision and interval, the visible clip, solid color or gap, and the original
source presentation time where applicable.

`previews observe-audio` returns `audio_base64` and matching metadata for a
registered PCM s16le source. The requested rate and mono or stereo layout
must match the original. Sample indices refer to the decoded track, with the
end index excluded. Inline WAVE delivery is limited to 96 KiB.

Add `--out PATH` to any of these observation commands or to `chapters export`
to save the original PNG, WAVE or FFmetadata bytes to a new absolute path.
The CLI and [GUI Commands workspace](GUI.md#shared-commands) validate the same
byte count and SHA-256 before saving. The CLI still prints the result JSON.

`disposition patch` addresses an original global stream index. Repeat `--add`
and `--remove` for individual FFmpeg flags such as `comment`, `original` or
`forced`. `--clear-all` clears flags on the selected stream before any additions.
`--exclusive-default` changes the default bit on that stream and its peers of
the same type. Review the resolved stream flags before submitting the plan.

### Inspect scene changes

Run `numera-wiz media analyze-scenes --asset ID --stream INDEX --start 0/1 --end 2/1`.
Start and end are original presentation timestamps on the stream's exact
time base. Use `--start=-1/4` for a negative source timestamp. The endpoint
is exclusive. The default threshold is 10 percent.
Set the same value explicitly with `--threshold-milli-percent 10000`. The
report shows the FFmpeg candidates, their original ticks and the arguments used.
The [GUI Commands workspace](GUI.md#shared-commands) and MCP expose the same
`analysis.scenes.plan` operation. Redirect its result to a UTF-8 JSON file.

```sh
numera-wiz timeline apply-scenes --project PROJECT --expected-revision 2 \
  --clip CLIP --mode markers --report scenes.json --tick 1000 \
  --replay-scope SCOPE --idempotency-key KEY
```

Repeat `--tick` for each chosen boundary. The owner repeats the scan against
the original source and exact FFmpeg identity, then checks the saved project
revision and frame grid. `cuts` splits the clip and its linked companions.
`subclips` saves all the resulting ranges as reusable sources in the root bin.

```sh
numera-wiz timeline place-scene-subclip --project PROJECT --expected-revision 3 \
  --subclip SUBCLIP --sequence SEQUENCE --track VIDEO_TRACK --at 4/1 \
  --replay-scope SCOPE --idempotency-key KEY
```

The destination must be a compatible unlocked track with room for the full
subclip. Each application and placement is a separate Undo step. The canonical
commands are `scenes.apply` and `scenes.place_subclip`.

### Append audio and subtitles

Register the original Matroska video and each external input separately. A
UTF-8 SubRip file up to 4 MiB can be registered directly. Save a request such as
the following and run `numera-wiz streams add --file append.json`.

```json
{
  "target": "<registered Matroska video ID>",
  "additions": [
    {"asset_id":"<external audio ID>","selector":{"kind":"all"}},
    {"asset_id":"<registered SubRip ID>","selector":{"kind":"explicit","tracks":[
      {"stream_index":0,"language":"fas","title":"Persian","disposition":["default"]}
    ]}}
  ],
  "output": "/absolute/path/new-output.mkv",
  "conversion": "forbid"
}
```

Review `added_tracks` for the source digest, original stream indices, and first
output index of each group. Submit the returned plan ID and hash through
`jobs submit`. The executor independently compares packet data, timing and codec
parameters for each retained and appended stream before publishing.

For Matroska with a trailing group of TrueType attachments tagged
`application/x-truetype-font`, the review places additions before the original
attachments. The output preserves font bytes, attachment tags and chapter times.

An original MP4/M4V with qualified MPEG-4 Part 2 video can append one AAC-LC
audio track from a registered self-contained M4A. The track must start at zero,
carry mono or stereo at 44.1 or 48 kHz, and have a reproducible language and
default disposition. Keep the output in the original MP4 family.

The same command also accepts an original picture-only `isom` MP4 with
H.264 High, supported tags and an original video timescale. Use a new
`.mp4` destination and one of the qualified M4A inputs. Review rejects a
source with existing audio, another stream, chapters or cover art, and
rejects `.m4v` for this H.264 route. Both inputs must preserve their packet
payloads and clocks before the output is published.

Use `streams replace --file replace.json` with the same `target`, `output` and
`conversion` fields to combine removals and additions. `remove` accepts
`{"kind":"original_index","index":2}` or
`{"kind":"type_ordinal","track_kind":"audio","ordinal":1}` for the second
audio stream. `metadata` accepts `preserve` or `strip_global`. Omit `remove`
and `additions` for a metadata-only job with `strip_global`.

### Normalize two PCM tracks independently

Run `media normalize --file normalize.json` with an authorized registered MKV,
a new `.mkv` destination, and one or two original PCM audio indices. Omitting
settings chooses −16 LUFS, −1.5 dBTP and an 11 LU range limit.

```json
{"asset_id":"ID","output":"/absolute/new.mkv","tracks":[{"stream_index":1},{"stream_index":2}]}
```

The review measures each signal and freezes its gain. On submission, FFmpeg
applies each gain to its own output track. The owner measures the staged
output again and checks its peak, loudness, original start and PCM sample
count before publication. Existing copy validation applies to unselected tracks.

### Cut by original packet boundaries

For a registered Matroska source, use
`numera-wiz media cut --asset ID --start 1/2 --end 3/2 --out /absolute/new.mkv --drop-chapters`.
The start must match an original keyframe on each ordinary picture stream.
The end is exclusive. Original packet presentation times, decode times,
durations and payloads are verified before the job publishes the output.
Audio packets may extend across the end. This command keeps the source clock
and drops chapters. Submit the reviewed plan with `jobs submit`.

### Command envelopes

The active registry contains discovery/schema, pure cleanup resolution, replay-scope
creation, access-profile create/update/inspect/put/list, file-delivered token
issue/revoke, scoped internal credential issuance, media probe, source
registration/list/inspect/output suggestion, bounded cleanup selection reports,
cleanup planning/inspection and job
submit/inspect/list/cancel, artifact list/manifest/chunk retrieval and owner log
status. `commands list` returns all active command IDs, metadata and the registry
fingerprint in one bounded response. Run `commands schema <id>` for the current
parameter schema and any published result schema. The [shared GUI command
workspace](GUI.md#shared-commands) uses the same catalog and envelope for
media and project operations. The `documented_unavailable_effects` list
contains the 20 unsupported primary effects identified in Annex B. Each record
gives the exact effect boundary and why it has no admitted route in the pinned
FFmpeg profile. Each has `runnable: false`. The reasons may mention separate
design alternatives. Use the active command catalog to check current availability.

A query has the following envelope:

```json
{"api_version":1,"request_id":"inspect-1","command":{"id":"media.probe","version":1},"params":{"path":"G:\\Media\\source.mkv"}}
```

First call `access.replay_scope.create` with empty params under the effective
principal. For durable `assets.register`, `jobs.submit`, `jobs.cancel` and
`access.profiles.put`, retain its returned `replay_scope` and add an
`idempotency_key` to the envelope. Retrying the same scope/key/command and params
returns the accepted receipt; changed content returns `IDEMPOTENCY_CONFLICT`.
Do not mint a new identity merely because a connection failed. An expired scope
cannot authorize another acceptance. Query/bootstrap operations reject durable
mutation fields.

Register a source with exactly one `path` or verified `upload_id`. A browser
filename is not a native path. Planning uses `streams.clean` with an `asset_id`,
explicit `output` and typed `intent`. Review its selected original stream indices,
patches, preservation flags, output, argv and verification scope. `jobs.submit`
requires that exact `plan_id` and `plan_hash`; it returns a durable `job_id`.
Inspect jobs until terminal. A no-match skip produces no output artifact. A failed
job remains a successful inspection query with failure facts in the returned job.

## Selection report and filesystem times

Set `audio_selection` or `subtitle_selection` to remove zero-based positions
among that stream type. This example removes the second track of that type.

```json
{"selector":{"mode":"exclude_type_ordinals","values":[1]},"no_match":"reject"}
```

The positions are resolved against original stream order in each file, before
output reordering. A missing position rejects the candidate with `reject` or
skips it with `skip_file`. `allow_empty` keeps processing and records a warning.
The same selection works in a cleanup plan, selection report or batch plan.

streams.clean.report is a query requiring current command, asset and path rights.
It accepts 1-64 distinct explicit asset IDs and the full common intent. For example:

```json
{
  "api_version": 1,
  "request_id": "selection-report-1",
  "command": {"id": "streams.clean.report", "version": 1},
  "params": {
    "asset_ids": ["<registered-asset-id>"],
    "intent": {
      "audio_selection": {"selector": {"mode": "all"}, "no_match": "skip_file"},
      "subtitle_selection": {"selector": {"mode": "all"}, "no_match": "allow_empty"},
      "preservation": {
        "additional_video": true, "attached_pictures": true,
        "attachments": true, "data": true, "unknown": true,
        "global_tags": true, "stream_tags": true,
        "chapters": true, "dispositions": true
      }
    }
  }
}
```

The report includes every resolved, skipped or rejected candidate, original
selected indices, matches, warnings and errors. Unique and original-index
summaries keep source and retained counts separate. This query does not verify
output compatibility or create a plan/job. Requests containing a missing or
invisible asset fail without a partial inventory. A changed access-policy
revision invalidates the result. At most 512 combined summary rows, 64 KiB of
retained text and a 224 KiB report are admitted; request a smaller explicit set
after RESOURCE_LIMIT. Existing profiles need an explicit owner revision update
to add this command; future registry entries never expand stored grants.

streams.clean additionally accepts file_times: new, preserve_best_effort (the
default), or require_reviewed. Required access/modification times are captured
during review and contribute to the plan hash. Best-effort failure records
FILE_TIMES_NOT_PRESERVED; required failure is FILE_TIMES_REQUIRED before the
publication fence. jobs.inspect exposes exact signed decimal-string Unix-epoch
nanoseconds and the observed assertion scope. No floating-point timestamp
conversion or source ACL/permission cloning is implied. Later reads naturally
can change access time. These policies do not alter packet timestamps.

The durable reader supports version-2 roots and explicitly activated version-3
generations. Older version-1 roots are refused and preserved, without automatic
reset or in-place upgrade. The owner-only copy/migration route is described below;
its retained rollback image is not an exposed rollback controller. Never delete
state to bypass a schema or ownership error.

## Human file workflow

Choose a native file or drag/drop it, or enter an authorized absolute engine path.
In a paired browser, selection/drop streams bytes to principal-scoped owned
staging with a 1 GiB file limit, 4 GiB aggregate managed storage limit, 8 concurrent
intakes and a finite expiry. No whole-file WASM buffer is used. Only completed,
length/digest-verified intake can be registered. The browser profile writes to the
owner's managed exports directory; a suggested destination is displayed for review.

Select audio/subtitle rules, original indices, partial ordering and Keep/Set/Clear
language/title patches. Preservation switches remain independent. Review a plan,
then explicitly run it. The queue shows actual job state and cancellation results.
The command-details inspector is supplementary to the human forms.

## Retrieve a produced output

For a successful job, its current single-output artifact ID is `job-<job-id>`.
Use artifacts.list for authorization-filtered summary pages, or request the exact
manifest:

```json
{"api_version":1,"request_id":"output-manifest","command":{"id":"artifacts.manifest","version":1},"params":{"artifact_id":"job-<job-id>"}}
```

Then explicitly request a bounded byte range using the returned SHA-256:

```json
{"api_version":1,"request_id":"output-prefix","command":{"id":"artifacts.read_chunk","version":1},"params":{"artifact_id":"job-<job-id>","expected_sha256":"<64-lowercase-hex-digits>","offset":"0","length":4096}}
```

These are queries and reject replay-scope/idempotency fields. A profile needs the
particular artifact command and current job Read. Its produced-output byte
purpose does not add general read access to the export directory. Existing
profiles need an owner revision update to admit these new command IDs.

Chunks contain base64 for the explicit requested range, at most 128 KiB raw and
256 KiB for the entire response. Only the final chunk may be short; an EOF-offset
query returns empty data and eof true. Wrong digest, substitution of the output,
out-of-bounds offsets, overflow and revoked job rights fail. Large file transfer
uses the existing listener's authenticated bytes route, single Range and strong
SHA-256 ETag/If-Match, rather than repeated media dumps into agent text. The
manifest gives a relative route, never a token. It does not start a listener.
Transfer buffers are bounded and cancellation/revocation stops subsequent frames.
Native/browser Save As streams verified client copies through the shared controls.
The complete retained-artifact lifecycle remains open; see the save instructions
below and the GUI guide for the exercised development scope.

## Extract tracks from registered files

### Extract a standalone SubRip file

Run `streams extract --asset ID --stream INDEX --out subtitles.srt` for one
original SubRip track in a registered Matroska source. Use its original
stream index and a new destination. Review the plan and submit its ID and
hash with `jobs submit`. The millisecond cue timing and packet payloads
must match before the owner publishes the verified UTF-8 file. Standalone
SRT omits Matroska container and track tags and dispositions. Other subtitle
codecs require their admitted Matroska route.

### Extract several tracks or files

Import a folder with `assets register-folder` and use the registered asset IDs
from its report. Give each desired output a separate row and a new `.mkv`
path in an existing destination directory.

```json
{
  "items": [
    {
      "target": {"asset_id": "registered-asset-id", "output": "/exports/audio-2.mkv"},
      "selector": {"kind": "audio", "ordinal": 2}
    },
    {
      "target": {"asset_id": "registered-asset-id", "output": "/exports/video-1.mkv"},
      "selector": {"kind": "video", "ordinal": 1}
    }
  ],
  "failure_policy": "continue_with_rejected"
}
```

Track ordinals start at one within each media type. The review records the
resolved original index for each file. A missing selector produces a rejected
row. Use `reject_all` to refuse the whole batch if a row is rejected. Submit
the reviewed ID and hash with `batches submit` and observe results with
`batches wait`. Each completed file has its own verified result.

## Authority and errors

Create an operational profile under owner authority with explicit directories:

```powershell
numera-wiz access profiles create --name operator --read-root 'G:\Media' --write-root 'G:\Exports' --json
numera-wiz access profiles inspect --name operator --grants-out 'G:\Numera Data\setup\grants.json' --json
```

The created policy has mode operate, owned_object_access true and a frozen
explicit set of the current ordinary commands. Future registry additions do not
expand it. No access-administration, device or network grant is added. Existing
names conflict. Inspection prints the stable principal, effective policy and
revision, and optionally writes a protected no-overwrite replacement grant file.
Edit that document while retaining its existing operation and path grants, then
replace the whole policy at the inspected revision:

```powershell
numera-wiz access profiles update --name operator --expected-revision 1 --grants-file 'G:\Numera Data\setup\grants.json' --json
numera-wiz --access-profile operator commands
numera-wiz bridge --access-profile operator
```

The grant document has enabled, client_sessions, mode, owned_object_access,
allowed_command_ids, object_grants, read_roots and write_roots. Name and revision
belong only in the explicit update arguments. For example, adding
`{"kind":"plan","id":"<existing-plan-id>","actions":["read","submit"]}`
to object_grants admits that plan under the recipient's own input/output rights.
Job read does not imply control. Turning owned_object_access off withdraws
inherited access to creator-owned records; separately explicit grants remain.
Opaque IDs and shared roots do not grant another principal's objects. Legacy
development access.profiles.put remains available; prefer create/update.

While the selected loopback listener is running, deliver a separate token to a
protected new file; the default audience is exact port 1578:

```powershell
numera-wiz access tokens issue --for-access-profile operator --port 1578 --out 'G:\Numera Data\setup\http-token' --json
numera-wiz access tokens revoke --token-id '<returned-token-id>' --json
```

Issue prints token ID, principal, expiry and file location, never its value.
An existing file is preserved without issuing a token. Publication failure
attempts explicit revocation and reports whether it was confirmed. Raw universal
CLI credential requests are rejected before issuance. Revocation invalidates that
credential, preserves the profile principal and leaves other credentials alone.
It does not itself revoke already accepted jobs' durable execution rights.

Asset/job list results are summary pages, default 128 and maximum 512 items with
the 256 KiB ceiling first. Pass the exact next_cursor as cursor with the same
limit. Leases last 30 seconds and bind current principal/profile revision and
projection. Refresh may supply replace_snapshot to retire only its own prior
lease. Counts are exact for authorized items. Expiry discards partial pages;
never append pages from another snapshot. assets.inspect and jobs.inspect fetch
explicit details. Plan/job views omit unauthorized paths and private invocation
internals. Revoked asset-receipt fields return RECEIPT_RESULT_RESTRICTED with
safe immutable receipt status and digest, without rerunning the operation.

Native owner authority comes from the protected runtime record. The default `agent`
profile has discovery and own replay-scope bootstrap only. Named operating profiles
must be explicitly created by the owner with their exact command, object and
canonical read/write roots. Filesystem roots do not grant another principal's
jobs or managed asset bytes. Protected state/runtime/ingest/log namespaces and
managed object output paths cannot be used as media targets.

Strict JSON rejects duplicate keys, unknown context, unsupported versions and
ambiguous source registration. Ordinary JSON request/result limits are 1 MiB and
256 KiB; binary upload routes have separate streaming limits. CLI domain errors
return `ok=false` with a stable error code and the corresponding process status.
Statuses are `0` success/accepted, `2` usage/validation, `3` availability, `4`
conflict/stale state, `5` authorization, `6` execution/verification, `7` cancellation,
`8` transport, `9` partial batch failure and `10` resource exhaustion. Inspecting
a failed job is a successful query with failure facts; it does not itself return
the failed producer job's process status. Diagnostics use timestamped
INFO, WARNING, ERROR and DEBUG on stderr; protocol stdout stays clean. The detached
owner retains protected JSONL with a 32-record queue, 16 KiB record ceiling and
five-file 2 MiB rotation. Owner `logs.status` reports health, limits and omitted/
dropped records through a canonical request. Named profiles cannot administer
these logs. Unknown reserved files are preserved for explicit repair. Actual
job/stage/publication facts remain in the store. Tokens are
never printed. Existing exported token files are preserved, including on Windows,
where the protected ACL adapter is exercised in hosted tests.

The preferred Windows location is `G:\Program Files\Numera Wiz`, with another
selected drive/path supported. Quote paths with spaces in PowerShell:

```powershell
& 'G:\Program Files\Numera Wiz\bin\Numera-Wiz-cli.exe' --data-dir 'G:\Numera Data' commands
```

Full F01-F15, complete MuxCls, editing/preview, package/resource and owner GPU
qualification remain open tasks. The owner GPU harness must eventually match the
CI-built candidate; no ordinary local source build or media test is requested.


## Save an already verified artifact

Obtain its authorized manifest, then select its exact SHA-256 and a new absolute
client destination:

```text
numera-wiz --data-dir DATA artifacts save --artifact-id job-JOB --expected-sha256 SHA256 --out ABSOLUTE_NEW_FILE
```

This streams through the same current principal's private authenticated byte
route; it does not start a public listener or another producer job. The client
destination is a user-selected local file, independent of engine path grants.
The command prints a structured verified-copy receipt. Existing entries are
preserved. Ctrl+C requests cancellation during manifest/transfer preparation or
copying and waits for admitted writes/cleanup; publication already underway is
reported by its actual outcome. See [client artifact saves](../development/client-artifact-save.md)
for limits and qualification status.


## Explicit cleanup budgets and stage progress

Cleanup requests accept `execution_limits` with two typed values:

```json
{
  "probe": {"mode":"finite","seconds":120},
  "operation": {"mode":"finite","seconds":10800}
}
```

Pass this document with `streams clean ... --limits-file LIMITS.json`.

Cleanup preserves existing destinations by default. Explicit replacement
reviews the current target's physical identity, length and full SHA-256.
Use `--replace-reviewed` for a single file or
`"overwrite": "replace_reviewed"` in a cleanup, batch or folder review
document. Replacement needs read and write access to the output and local
ext4 on Linux or local NTFS on Windows. A later conflicting file is preserved.
A completed replacement retains its predecessor in the private job directory.
If a publication conflict interrupts recovery, move only the conflicting file
out of the output path and restart the owner. The original reviewed file can
then be restored if the destination is empty.
The shared GUI exposes the same values under Execution limits. A finite value
is an integer from 1 through 604800 seconds; fractional, negative, zero,
nonfinite and unknown-field encodings are rejected. Explicit
`{"mode":"disabled"}` requires protected local-owner authority. Named profiles,
browser sessions and scoped MCP callers cannot disable a deadline. Current
admission is checked at review, submission and executable/publication boundaries.
No ambient MUXCLS environment setting alters an accepted plan.

The probe budget covers staged-output structure probing; the operation budget
covers the remux process and each full packet scan separately. A copy uses one
operation budget for writing and its two full-byte verification passes. Source
registration and preflight identity reads retain their current independent
finite/cancellation contracts; these fields do not promise a whole-job deadline.
Owned process cancellation/timeout still confirms termination/reaping with the
existing 5-second grace. A Rust copy checks between bounded filesystem calls
and drains an admitted synchronous call before returning; blocked OS I/O is
not claimed to stop immediately.

The selected policies contribute to the immutable plan hash. Historical plans
without these fields retain their serialized shape/hash and their earlier
execution interpretation; they are not silently rewritten. The default reviewed
new copy receives the finite 10800-second compatibility budget.

Job inspection and job-list rows expose the latest bounded `progress` fact for
copy_bytes, verify_staging_bytes and verify_source_bytes. completed_bytes,
total_bytes and elapsed_ms are exact decimal strings for that stage;
coalesced_updates counts suppressed repeated samples. Updates are coalesced to
one per 200 ms plus stage boundaries. A completed copy-stage byte count does
not announce verified or published output. The terminal job/artifact remains
authoritative. Remux time/ETA progress and batch aggregate accounting remain
required work.


## Reported remux progress

A remux reserves FFmpeg stdout for its bounded key=value progress stream:
`-progress pipe:1 -stats_period 0.2`. Process stderr remains independently
drained and bounded. The exact invocation is part of the reviewed plan and
command inspector. Older remux plans with different argv require a fresh review;
their stored plan and hash are never rewritten.

Job inspection/listing adds `remux_progress` with optional
reported_out_time_us, output_bytes and reported_frame_count, plus exact decimal
elapsed_ms/coalesced_updates and process_progress_ended. N/A stays absent.
The reported clock follows FFmpeg's progress/copyts adjustment, rather than
absolute source/sequence time. FFmpeg's first-video frame field is an observed
output counter, not a decoded-frame content oracle. No duration ratio or ETA is
invented. process_progress_ended ends the FFmpeg report stream; verification
and no-replace publication must still succeed before the job succeeds.

The incremental parser admits lines up to 4096 bytes, blocks up to 128 KiB and
1024 distinct bounded keys. It rejects duplicate/malformed known counters and
truncated/missing terminal blocks. Only the latest block is retained and the
shared job observer publishes at most one sample per 200 ms plus the final
boundary. If current authority or the observer fails, the owned process is
cancelled and drained before staging handling. The same bounded facts reach
native/browser rows, CLI and both MCP job APIs.

A tagged policy/selector/tag action rejects fields belonging to another variant,
including extra fields on disabled/all/none/keep/clear. A request cannot silently
discard the ignored part and execute the remainder. Full remux/folder/companion
and packaged five-surface qualification remains required.


## Select the source-probe deadline

Standalone `media probe` and durable `assets register` accept the optional
canonical `probe_timeout` value in their parameter object. They use the same
typed finite/disabled policy and current service admission as cleanup execution.

```text
numera-wiz media probe INPUT --probe-timeout-seconds 30
numera-wiz assets register INPUT --probe-timeout-seconds 30 --replay-scope SCOPE --idempotency-key KEY
```

Protected local-owner callers can explicitly choose --disable-probe-timeout.
Named profiles, browser sessions and scoped MCP callers receive PERMISSION_DENIED
for that choice. Absence retains the finite 120-second compatibility default.
The effective timeout is included in the returned probe, captured asset and
plan review as audit metadata. A completed source probe's timeout does not
change the semantic hash of an otherwise equivalent future execution plan.
The future cleanup execution_limits remain part of that hash. Historical
probe records omit the field and retain their earlier serialized shape/hash.

Retain the selected probe_timeout when retrying durable registration; changing
it with the same accepted scope/key is an idempotency conflict. Source-byte
identity reads, caller transport deadlines and cancellation remain independent
boundaries. This option governs the ffprobe child rather than promising a
whole-command filesystem/transport deadline. Browser upload filenames remain
opaque managed inputs; this field confers no path or object authority.


## Development data generation maintenance

`maintenance promotion plan` is a development native-owner query that reviews an
already-adopted, compatible schema3 source for MediaV1. It returns the actual
source/prefix/guard facts, current build, bounded target profile, hash and
300-second expiry. The canonical `estimated_additional_bytes` is three source-file
sizes plus a 64MiB margin, covering two independent copies and conservative COW
headroom. The available-space check does not reserve that space. The review
preserves logical source records and issues no receipt.
At source `256a98d`, shared-service tests on all four native targets passed the
actual review, literal/hash/privacy controls, browser denial and genuine
legacy/zero-adoption rejection; each target passed all 21 independent schema
checks. The current typed-CLI continuation and complete latest-source gates
still require qualification. That source's remaining native failure was an
unused import, with a separate prepared correction.
The connected development implementation also exposes explicit reviewed
`maintenance promotion accept --plan-file <file>`, `maintenance promotion inspect <id>`
and `maintenance promotion restore plan|accept|inspect` commands. The separate
`maintenance initialization` family handles eligible zero-adoption sources;
truly absent application roots use its genuine genesis path. Accept commands
require the retained `--replay-scope` and `--idempotency-key`; `--request-id` may
also be retained explicitly. Restoration plans take the accepted enablement ID.
These routes are undergoing integrated qualification. Review alone changes no
floor, and the legacy migration below retains its separate contract.

The owner-only commands `maintenance plan`, `maintenance migrate --plan-file
<raw-plan.json> --replay-scope <retained-scope> --idempotency-key <retained-key>`
and `maintenance inspect <id>` use the ordinary canonical owner interface.
Issue your scope before preparing the plan; retain the exact raw plan and retry
identity. A plan expires after300seconds and any intervening durable source
change requires a new review. Accepted jobs/intake must finish or be cancelled.

This explicit schema2-to3 path retains a verified rollback image, fences the
legacy source and activates a separate complete target. Current four-target
ordinary tests exercise same-build typed CLI migration/replay/restart and
schema3 adoption rollback on failed project acceptance. A safe rollback command
and actual prior/new packaged-binary preservation remain required. See [generation migration](../development/generation-migration.md)
for the actual admitted behavior, finite limits and remaining qualification.


## Folder intake

`assets register-folder <absolute-engine-folder>` creates an immutable intake
snapshot and registers successful media candidates. It requires the same explicit
`--replay-scope` and `--idempotency-key` as other durable mutations. Reuse the
exact command and identity after a lost response. `assets folder-inspect <id>`
reads the retained snapshot under current creator/object and root grants.

Options: `--recursive`, repeatable `--exclude-relative <normalized/relative/path>`,
`--companion-policy inventory|exclude`, and the existing explicit probe policy
flags. The default inventories companion identities; it does not copy companions
or create a media job. Exclusion paths use forward slashes, without dot segments.
Symlinks/reparse points are retained as denied outcomes and never followed.

The snapshot includes successful asset IDs, every observed failure/exclusion,
its hash, exact bounds and `complete`. A `complete: false` snapshot is incomplete
even when the command itself was durably accepted. Current bounds are 32 retained
entries, 4096 visited entries, 128 directories, depth 16, aggregate source size
4 GiB and 512 KiB directory-name storage. The scan checks 300 seconds before the
next entry; an active probe keeps its explicit policy. Existing HTTP/client request
deadlines can cancel a longer unaccepted scan; retry the original identity and
inspect any retained receipt before changing parameters. Large paged discovery
and automatic output directory creation remain in development.

Use returned registered asset IDs with `streams report`, `streams clean` and
explicit batch planning. For a complete snapshot, use
`batches plan-folder --file folder-batch.json` to derive a cleanup batch for an
existing separate output directory. The default failure policy rejects failed
intake. Explicit `continue_with_rejected` keeps each failed intake row in the
frozen plan and final result under `folder_intake`, with its snapshot row and
typed error. Successfully admitted files can finish independently. `batches
wait` reports a partial failure if intake included an unsuccessful candidate.
Review the exclusions and submit the returned `plan.id` and `plan.hash`
through the ordinary batch commands. Set
`"output_layout": "preserve_tree"` to mirror the registered source paths under
precreated output subdirectories. An occupied filename gets an available
numbered suffix. Set `"copy_companions": true` to include the inventoried
companion files as individually verified byte copies. The
[folder batch contract](../development/cleanup-batches.md#cleanup-from-a-retained-folder-snapshot)
describes the document and its limits.

## Waiting for one job

`jobs wait <id> --timeout-seconds 1800` observes the existing accepted job through
`jobs.inspect`. The deadline accepts 1 through 86400 seconds. It prints one
canonical JSON terminal response and preserves the job failure category. Failed,
interrupted, cancelled and skipped jobs are not reported as verified success.
Ctrl+C or an observation deadline stops this frontend; the owner retains the
accepted job. To cancel that job, issue the separate durable `jobs cancel` command.

## Finite timeline review in development

```console
numera-wiz timeline render --project <project-uuid> --revision 3 --sequence <sequence-uuid> --start 0 --end 5/2
```

This command reviews the exact current project revision and returns a separate
`media_v1` plan. It reads the complete bounded track/clip/semantic closure and
checks actual installed FFmpeg components. It does not produce a media file or
receipt. The connected initial media job route is undergoing integrated
qualification; exact stills and the general editor pipeline remain unfinished.
This review is separate from a retained cleanup plan.

The initial route supports one enabled video track with opaque solid corner
colors: each RGB channel is exactly 0 or 1, alpha is 1. Gaps are explicitly black;
the output intent requests silence and lossless FFV1/PCM Matroska download.
Registered sources, enabled audio tracks, effects, transparency and overlapping
layers are rejected. The current finite profile admits even dimensions through
1920x1080, rates through 120fps and ranges through 60 seconds. Boundaries must lie
on the exact frame and sample grids. No range is silently rounded or truncated.

### Mixed timeline export

The mixed export uses the selected sequence's registered streams, opaque video
layer order, solid colors and audio windows. Picture gaps render black and
uncovered audio renders silence. Exports are Matroska with FFV1 and PCM s16le.
The first profile supports fixed-size video, unit-rate clips, mono or stereo
audio and ranges of up to 600 seconds aligned to the sequence frame and sample
grid.

Native owners can review this capability with
`numera-wiz maintenance media-v2 initialization-plan` for an unadopted MediaV1
store or `numera-wiz maintenance media-v2 promotion-plan` for an adopted one.
Save the response's `result` object and pass it to `maintenance media-v2 accept
--plan-file` with a retained replay scope and idempotency key. The reviewed
source generation remains available for `maintenance media-v2 restore plan
<enablement-id>` and `restore accept` while the mixed generation remains
unadopted. Job acceptance adopts the generation.

Run `numera-wiz timeline render --mixed --project <id> --sequence <id>
--revision <revision> --start 0 --end 2` to review two seconds of a committed
sequence. Save the `result` object to a JSON file. Submit with
`numera-wiz jobs submit-media --plan-file <file> --replay-scope <scope>
--idempotency-key <key>` and retain that file for exact-byte retries.
The native and browser Projects views can review and queue their displayed
range using **Export timeline range**.

### Finite generator export

The wire query is `timeline.render` with `project:{"id":"<project-uuid>"}` and
required `sequence_id`, canonical decimal `revision`, exact `range` and explicit
`output` in `params`. New media range rationals require canonical reduced strings;
the human CLI normalizes its `numerator/denominator` input. Installed component,
project/schema, source, quota and current authority checks can reject a review.
Delegated callers need explicit `timeline.render` permission and Project Read;
Project Edit does not follow from this command. A returned frame/sample count is
a declared contract, not evidence that a file has been rendered or decoded.

To request execution in the development media generation, save the exact
review response's `result` object in a UTF-8 file of at most 128 KiB, then run:

```console
numera-wiz jobs submit-media --plan-file review.json --replay-scope <issued-scope> --idempotency-key render-1 --request-id render-1
numera-wiz jobs wait <accepted-job-uuid> --timeout-seconds 300
```

The common `jobs.submit` request carries `media_plan_json` as the exact file
string. Keep those bytes, scope and key unchanged on retry. Acceptance checks the
current project again and freezes the reviewed payload; a later edit does not
reinterpret accepted work. Original cleanup submission keeps its existing
`plan_id`/`plan_hash` shape. Job inspection reports render, verification and
publication stages. Retrieve a published `media-<job-uuid>-output` through the
existing artifact manifest/chunk or Save As commands.

Initial execution is narrower than review: each raw decoded stream must fit
the existing 4GiB verifier bound, and video frame intervals must fit Matroska's
millisecond clock exactly. Consequently 24fps and 120fps execution are currently
rejected before acceptance. The fixed worker uses a conservative 1GiB admission
estimate; this is not an OS memory limit or measured peak. Wider clock/resource
routes remain required. These new job and generation paths have pending hosted
qualification; the historical report below covers reviews only.

The [CI249 review evidence](../development/evidence/finite-compiler-review-ci249.json)
records an actual component-backed public review, typed CLI parity and finite
result-schema checks on Linux. It also records real Store admission/reference
controls. This evidence does not qualify a rendered output, media job acceptance,
the standard offline profile or all current CI checks.


### Cut an exact picture interval

`media cut` defaults to copying from an original keyframe. For a picture
start between keyframes, choose an original frame timestamp and run
`media cut --asset ID --start 3/4 --end 5/4 --out /exports/cut.mkv --strategy accurate --video-stream 0 --drop-audio --drop-chapters`.
The accurate mode decodes a bounded Matroska FFV1 selection, encodes it
losslessly, and verifies every retained decoded picture and rebased frame
clock. The source must have at most 64 decoded frames in the admitted
`yuv420p` millisecond profile. The output contains one video stream, with
other streams and chapters omitted by this picture-only policy.

The `media.cut` request uses `"strategy":"accurate"` and
`"picture":{"stream_index":0,"audio":"drop"}`. Review and submit with the
usual job plan ID and hash. An access profile also needs `media.retime`
permission because this mode uses the shared native picture retime plan.

### Retime a chapter document

Save the original chapter document with `chapters export --asset ID --out original.ffmetadata`
if you want to restore the chapter clock later. To work with retained source
ranges, save a JSON array of time windows such as
`[{"start":{"num":"0","den":"1"},"end":{"num":"1","den":"2"}},{"start":{"num":"1","den":"1"},"end":{"num":"2","den":"1"}}]`.
Run `chapters export --asset ID --keep-ranges ranges.json --out retimed.ffmetadata`.
The shared cleanup workspace also accepts that array under **Chapters → Retime
chapter document**. Prepare the owner-verified export, then select **Copy
FFmetadata**. Use **Read chapters** to inspect the registered inventory and
**Include container tags in export** to request the same optional metadata as the
CLI. The **Review chapter removal** control uses the selected output and the
standard plan review. The MCP request uses `keep_ranges` with the same array
of exact times.

The export clips each chapter to the retained ranges, compresses removed gaps,
and preserves its title and tags. A chapter spanning a gap remains one chapter
on the compressed clock. Import the document into a registered output asset
that uses that clock with `chapters import --asset ID --out /exports/titled.mkv --ffmetadata retimed.ffmetadata`,
reviewing the unchanged media streams before submission. The original document
can restore the original chapter times in a new file with the original extent.


### Split a video without re-encoding

Run `numera-wiz media split --file split.json`. Use a registered Matroska
asset, integral or rational source times in ascending order, and one new
absolute Matroska destination per part. This example keeps the original
packet clocks across the two outputs.

```json
{
  "asset_id": "<registered asset id>",
  "chapters": "drop",
  "outputs": [
    {"output": "/exports/part-1.mkv", "range": {"start": {"num": "0", "den": "1"}, "end": {"num": "12", "den": "1"}}},
    {"output": "/exports/part-2.mkv", "range": {"start": {"num": "12", "den": "1"}, "end": {"num": "24", "den": "1"}}}
  ]
}
```

A split requires two to sixteen nonoverlapping intervals. The end of each
interval is exclusive. Each start must already be a keyframe. Inspect the
result, then use `batches submit` with its plan ID and hash. A rejected
part blocks submission and each accepted job independently verifies its output.

To enter cuts instead of the intervals to keep, supply `removed_ranges`
in place of `outputs`. Give it a rational `window` with `start` and `end`
fields, a list of half-open `ranges` to remove, and one `destinations` path
per retained interval in source order. The review clips removals to the window
and combines overlapping removals. A window with no retained intervals has no
output plan. The same keyframe, Matroska and chapter-drop policies apply.


### Burn SubRip captions into a Matroska video

Run `numera-wiz media burn-subtitles --file caption.json`. This route uses
the installed DejaVu Sans font and an ordinary registered Matroska FFV1
picture. Register a UTF-8 SRT file as a separate input, or select an embedded
SubRip stream by its original stream index. The output encodes the picture
in lossless FFV1 and copies each selected compatible audio track.
Use plain Unicode cues. Execution rejects inline formatting, font overrides,
legacy styling commands and explicit positioning with `SUBTITLE_STYLE_UNSUPPORTED`.

```json
{
  "asset_id": "<video asset id>",
  "output": "/exports/burned.mkv",
  "video_stream": 0,
  "subtitle": {"kind": "external", "asset_id": "<registered SRT id>"},
  "audio": {"kind": "copy_selected", "indices": [1, 2]},
  "color": {"kind": "preserve_sdr"},
  "quality": "lossless_ffv1"
}
```

Use `{"kind":"embedded","stream_index":3}` for embedded SubRip.
Audio can also be `{"kind":"copy_all"}` or `{"kind":"none"}`. For tagged
limited-range BT.2020 PQ or HLG, choose
`{"kind":"tone_map_bt709","peak_nits":1000}` and set the reviewed source
peak. The graph uses a 100-nit reference and linear-light Mobius tone
mapping before encoding limited-range BT.709. Inspect the plan and submit
its ID and hash through the usual job commands.


### Edit audio in sample order

Use `numera-wiz media edit-audio --file edit.json` with a registered
signed 16-bit PCM stream in WAVE or Matroska, or an original signed 16-bit
FLAC stream in FLAC or Matroska. Choose a new `.wav` or `.mka` destination.
The ordered pieces use zero-based sample positions and exclusive ends.
The original FLAC stream must declare mono, stereo or standard 5.1. The source
file and its decoded sample bytes are each limited to 1 GiB for FLAC input.

```json
{
  "asset_id": "<registered audio or video asset id>",
  "output": "/exports/edited.wav",
  "stream_index": 1,
  "pieces": [
    {"start_sample": 4800, "end_sample": 24000, "reverse": false, "tempo_hundredths": 100},
    {"start_sample": 26000, "end_sample": 42000, "reverse": true, "tempo_hundredths": 100}
  ]
}
```

WAVE stores one signed 16-bit PCM stream at the original rate and preserves
mono, stereo or explicitly labeled 5.1 layouts. Matroska audio (`.mka`) stores
16-bit FLAC at the original rate for mono, stereo and standard 5.1. FLAC
input requires a decoder, and `.mka` output requires an encoder and decoder.
Standard tempo is 100.
A tempo change requires a source interval of at least one second. Review
the expected output frame count and the declared tolerance for
pitch-preserving tempo processing. Use the returned plan ID and hash
with the ordinary job commands.


### Join compatible Matroska files

Run `numera-wiz media join --file join.json`. Provide two to eight
registered sources in the desired order and choose a new Matroska
destination. The copy profile requires compatible FFV1 and, when audio
is retained, PCM s16le with matching stream indices and clock parameters.

```json
{
  "inputs_in_order": ["<first asset id>", "<second asset id>"],
  "output": "/exports/joined.mkv",
  "audio": "copy_all",
  "metadata": "first_input",
  "strategy": "copy"
}
```

Choose `audio: "drop"` for a picture-only output or `metadata: "strip"`
to remove authored tags. The route drops chapter, subtitle and attachment
streams. Review each segment's offset and submit the returned plan and hash.


### Change picture speed or reverse a short clip

Use `numera-wiz media retime --file retime.json` to review one
registered Matroska FFV1 picture. The original clip may have up to
64 decoded frames. Pick the original frame time as the inclusive start
and enter the exclusive end.

```json
{
  "asset_id": "<registered asset id>",
  "output": "/exports/reversed.mkv",
  "video_stream": 0,
  "range": {"start": {"num": "0", "den": "1"}, "end": {"num": "1", "den": "2"}},
  "tempo_hundredths": 100,
  "reverse": true,
  "audio": "drop"
}
```

The output verifies every decoded FFV1 picture and its retimed,
variable-rate millisecond timestamp. Audio and chapters are dropped.
Review the clock before submitting the plan ID and hash.


For an imported FFmWiz FFV1 picture job, set `audio_tracks=none` and
`subtitle_tracks=none` explicitly. Use `video_speed` and
`reverse_video` to review the registered whole clip through
`jobs plan`. The imported input path must match the registered asset.
Fields outside the picture-only profile receive field-specific errors.


### Encode H.264, HEVC, AV1, VP9 or MPEG-4 with optional AAC

Use `numera-wiz media encode --file export.json` with a registered
SDR FFV1, H.264, HEVC, AV1, VP9 or MPEG-4 picture in Matroska or self-contained
MP4/MOV. Choose a new MP4 or Matroska destination. Use MP4 for original
sub-millisecond timestamps.

```json
{
  "asset_id": "<registered asset id>",
  "output": "/exports/video.mp4",
  "settings": {
    "video_stream": 0,
    "container": "mp4",
    "crf": 18,
    "preset": "balanced",
    "audio": {"kind": "aac", "stream_index": 1, "bitrate_kbps": 128}
  }
}
```

The CPU preset offers fast, balanced and slow settings. Use
`{"kind":"drop"}` for picture only. The output verifies original picture
presentation times and dimensions. Selected AAC retains the original
mono or stereo rate and verifies the coded timing. Review and submit
the returned plan ID and hash.

The default codec is H.264. Set `"codec":"hevc"` for `libx265`,
`"codec":"av1"` for `libsvtav1`, `"codec":"vp9"` for `libvpx-vp9`, or
`"codec":"mpeg4"` for the FFmpeg MPEG-4 Part 2 encoder. MP4 verifies the
`hvc1`, `av01`, `vp09` or `mp4v` sample entry. AV1 takes a raster of at least
64 × 64. MPEG-4 Part 2 uses an original time base of at most 65,535 ticks per
second. Choose `quantizer` from 1 to 31 for MPEG-4 quality mode. For folder
jobs, place `codec` next to `container` and provide `crf` or `quantizer` as
appropriate.

For **Verified CPU mirror**, use the same command with a new `.mkv` output.
Select the picture in a registered H.264 High Matroska clip of at most
1 MiB. The profile takes six progressive 192×128 square-pixel pictures
at 25 fps with a zero-based millisecond clock, limited BT.709 and no B-frames.
Set `container` to `matroska`, `preset` to `balanced`, `audio` to
`{"kind":"drop"}`, `picture` to `{"flip_horizontal":true}`, and `compute`
to `{"mode":"cpu_verified","objective":"h264_sdr_mirror_v1"}`. Omit
`crf`, `quantizer`, and `bitrate`. The review fixes CRF 18 and checks
the selected picture's clock, signaling and decoded fidelity before publication.

For **Verified NVIDIA mirror**, use the same source and output settings with
`"mode":"gpu_verified"` and the full NVIDIA GPU UUID in `compute.device`.
Keep `"objective":"h264_sdr_mirror_v1"`. Review the exact Ada device and bounded
CQP 18 export before submitting. Publication requires the decoded clock,
signaling and mirror comparison on the exact staged output. This mode requires
Windows x64 and NVIDIA compute capability 8.9. A failed NVIDIA attempt ends the job.

For a strict NVIDIA HEVC Main 8-bit export, use a progressive, square-pixel
8-bit H.264 source (64 × 64 through 1920 × 1080, limited-range BT.709) and a
new `.mkv` destination. Select **HEVC Main 8-bit** in the desktop export panel,
or set `"codec":"hevc"`, `"container":"matroska"`, `"preset":"balanced"`,
and `"audio":{"kind":"drop"}` in the typed `media.encode` settings. Omit
`crf`, `quantizer`, and `bitrate`. Under `compute`, set
`"mode":"gpu_required"`, the full NVIDIA GPU UUID in `device`, `"stages":["encode"]`,
and `"profile":"hevc_main_nvenc_cqp18"`. The export uses fixed CQP 18 and
allows horizontal mirroring. Review the returned plan before submitting.
This path requires Windows x64 and NVIDIA compute capability 8.9.

For strict HEVC Main 10, choose **HEVC Main 10-bit** in the same panel or set
`"profile":"hevc_main10_nvenc_cqp18"` with the other HEVC settings above.
Use a progressive, square-pixel, native 10-bit HEVC Main 10 Matroska source
with the same limited-range BT.709 signaling and dimensions. This route uploads P010
surfaces and verifies the output layout, profile and clock before publication.

For a strict NVIDIA AV1 Main 8-bit export, use a progressive, square-pixel SDR AV1 Main
Matroska source with limited-range BT.709 and a new `.mkv` destination. Set
`"codec":"av1"`, `"container":"matroska"`, `"preset":"balanced"`, and
`"audio":{"kind":"drop"}`. Omit `crf`, `quantizer`, and `bitrate`. Under
`compute`, use `"mode":"gpu_required"`, the full NVIDIA GPU UUID in `device`,
`"stages":["encode"]`, and
`"profile":{"av1_main_nvenc_cqp":{"qindex":N}}`. Replace `N` with the desired
AV1 integer from 0 through 255. The desktop AV1 Main 8-bit panel asks for the
same value. Review and submit the retained plan on Windows x64 with NVIDIA
compute capability 8.9. This route uses NV12 and verifies the reviewed layout and clock.

For native AV1 Main 10-bit, choose the desktop 10-bit profile or use
`"profile":{"av1_main10_nvenc_cqp":{"qindex":N}}` with the same other settings.
Choose its qindex explicitly. This route requires a progressive, square-pixel
native AV1 Main 10-bit Matroska source. It uploads P010 and verifies the native
10-bit layout and timestamps.

For an average bitrate, supply `"bitrate":{"average_kbps":2000,"mode":"quality_vbr"}`
in `settings` and omit `crf`. `quality_vbr` uses twice the average as the peak
and four times the average as the buffer. `strict_size` caps the peak at the
average and uses twice the average as the buffer. AV1 uses SVT's low-delay
CBR mode for `strict_size`. VP9 and MPEG-4 use equal minimum, average and
peak rates for `strict_size`. VP9 uses constant-quality mode with zero target
bitrate when a CRF is selected.

`jobs.plan` also accepts a reviewed FFmWiz CPU H.264, HEVC, AV1, VP9 or MPEG-4 profile with an explicit
video bitrate, `use_gpu=n`, `keep_source_metadata=n` and `subtitle_tracks=none`.
Choose `audio_tracks=none` or one original audio ordinal with AAC and an explicit
audio bitrate. Specify crop margins as `crop=top,left,right,bottom` or with
`crop=y` and separate `crop_top`, `crop_left`, `crop_right` and `crop_bottom`
settings. The importer aligns the crop to the 4:2:0 grid. The output retains
the original sample aspect with `resolution=n`. An explicit
`stretch:WIDTHxHEIGHT` emits square pixels.
Without the `stretch:` prefix, `WIDTHxHEIGHT` fits the original display
aspect into a square-pixel frame and adds padding where needed.
Use `width=WIDTH`, `height=HEIGHT` or a preset such as `720p` to size from
the display aspect after crop and rotation. The reviewed plan records the
codec-aligned even dimensions.
The CPU profile imports the admitted `video_look` rotation, flips, grayscale,
color adjustments, denoise, and one of sharpen or blur.

The optional `settings.picture` object accepts an even-coordinate crop,
quarter-turn `rotation`, `flip_horizontal`, `flip_vertical` and a final
`resize`. For example, set `resize` to
`{"width":1280,"height":720,"aspect":"preserve_display"}` to retain the
display aspect through sample aspect signaling. Use `square_pixels` to
make the specified width and height the display aspect. Operations run in
crop, rotation, flip and resize order. Use `fit` for a square-pixel frame that
contains the original display aspect with padding. Original frame timestamps
are verified.
To adjust the resulting picture, add a `look` object under `settings.picture`.
Brightness, contrast, saturation and gamma use rational values such as
`{"num":"1","den":"16"}` for brightness. Denoise and detail each offer light,
medium and heavy strengths. For example,
`"detail":{"kind":"sharpen","strength":"light"}` selects a light sharpen.

### Encode a registered folder

Capture a folder with `assets register-folder`, then run
`numera-wiz batches encode-folder --file folder-encode.json`.

```json
{
  "snapshot_id": "<folder snapshot id>",
  "snapshot_hash": "<folder snapshot hash>",
  "output_root": "/exports/encoded",
  "container": "mp4",
  "crf": 18,
  "preset": "balanced",
  "audio": {"kind": "aac", "ordinal": 1, "bitrate_kbps": 128},
  "failure_policy": "reject_all"
}
```

Choose `"container":"source"` to keep MP4 and Matroska together in the same
batch. Each output matches the admitted container family for its own file.
Unsupported combinations appear as per-file review errors. A fixed `mp4` or
`matroska` value uses that container for every output.

The output directory must already exist outside the intake tree. Inspect
each proposed file and any excluded intake entry. Submit the returned batch
plan ID and hash with `batches submit`, then inspect progress with `batches wait`.

### Verify a signal-only AVC range change

Run `video-signaling patch --asset ID --stream 1 --range full --out /exports/full.mkv`.
The corresponding Cleanup control is **AVC video range signaling**. Both review the
same typed `video-signaling.patch` request, including the original stream index
and declared and requested ranges. The command only prepares a plan. Submit the
reviewed plan and hash through the normal job flow.

The output updates both Matroska and the selected AVC configuration. Publication
requires matching packet payloads and timestamps across all streams and
a SHA-256 match of the selected stream's native decoded YUV samples. The verifier
also reads the coded range independently from the container. Sources with
ambiguous input signaling or in-band changes that alter packet bytes are rejected.


### Edit the AVC sample aspect ratio

Run `video-signaling patch-sar --asset ID --stream 1 --sar 4/3 --out /exports/aspect.mkv`
or open **AVC sample aspect ratio** in Cleanup. Select a registered 8-bit
4:2:0 H.264 stream in Matroska with a known ratio, then review and submit.
The calculated display ratio must fit the exact output profile. The job checks
the Matroska track header and the AVC decoder configuration independently. It
requires identical native decoded samples and all original packets and clocks.
Inputs with sequence parameter sets inside picture packets are refused.

### Export a two-range GIF

```text
numera-wiz timeline export-gif --project PROJECT --sequence SEQUENCE --revision REVISION --first-start 0 --first-end 1 --second-start 2 --second-end 3 --width 160 --fps 10 --boomerang --repeat-count 1 --out /exports/timeline.gif
```

The canonical command is `timeline.gif`. Pass the same two half-open times in
`keep_ranges` and set `settings.palette_policy` to `full_frame`. The CLI,
native and browser panels, stdio and HTTP use the same settings.
Keep range boundaries lie on the sequence's frame grid. On an integer-rate
timeline each range must also span a whole number of GIF frames. For a
fractional-rate timeline such as 30000/1001, each range is rounded to the
nearest GIF frame, with half frames rounded up. A range whose rounded count
is zero is refused. For a rounded export, sampling starts at each range's
first frame and uses only its retained original pictures. Each range's GIF
duration can differ from its timeline duration by up to half a GIF frame.
`--boomerang --repeat-count 1` sets `settings.playback` to
`{"boomerang":true,"repeat_count":1}`. The default omits playback and stores
one forward cycle. A boomerang needs at least three selected frames. A
selection of A B C D produces A B C D C B per cycle.

`--repeat-count N` adds N complete cycles, matching the imported `loop=N`
arithmetic of N+1 total cycles. The maximum is eight additional cycles and
100 stored frames overall. `--loop-forever` independently lets the viewer
replay the stored GIF. The captured picture graph feeds both palette analysis
and encoding. The receipt reports the stored frame count, cadence, byte count,
raster, picture graph and palette digests. With no destination, the bounded
structured response includes the GIF as Base64.

### Estimate original video range

```text
numera-wiz video-signaling estimate --asset ID --stream 0 --stride 30
```

Run `video-signaling inspect --asset ID --stream INDEX` for the registered
video's declared color fields, pixel format and sample aspect ratio. The
result identifies the original stream and its source digest. Absent fields
are null.

The canonical command is `video-signaling.estimate`. Use a stride of 5, 30 or
120 decoded frames. It starts at frame zero of the selected registered stream
and reports sampled frame indices, native Y/Cb/Cr codes, declared range and
median luma extrema. The corresponding Cleanup panel is **Estimate original
video range**.

The CPU profile reads native 8-bit 4:2:0 video up to 2,073,600 pixels from
files up to 512 MiB. It keeps up to 128 samples. The receipt distinguishes
a complete scan at the selected stride from a scan stopped by its sample
budget or processing deadline. Limited-compatible and possible full-range
samples can coexist. The heuristic cannot establish the intended range.

### Require NVIDIA decoding for a source preview

```text
numera-wiz media preview-frame --asset ID --stream 0 --frame 0 --gpu-device GPU-UUID --gpu-profile hevc-main
numera-wiz media preview-frame --asset ID --stream 0 --frame 0 --gpu-device GPU-UUID --gpu-profile hevc-main10
numera-wiz media preview-frame --asset ID --stream 0 --frame 0 --gpu-device GPU-UUID --gpu-profile av1-main
numera-wiz media preview-frame --asset ID --stream 0 --frame 0 --gpu-device GPU-UUID --gpu-profile av1-main10
```

The local Windows x64 owner can select the same profile through **NVIDIA
decode** in the native Source preview. The HEVC and AV1 routes accept one
progressive, limited-range BT.709 4:2:0 stream in Matroska. HEVC Main and AV1
Main at 8-bit use NV12. HEVC Main 10 and AV1 Main at 10-bit use P010. AV1
requires matching depth, color, and chroma declarations in its sequence header.
The original must fit within 1 MiB and 1920 × 1080 pixels with even dimensions. Omitting
`--gpu-profile` retains the H.264 selection for `--gpu-device`. Omitting both
options uses the normal CPU preview. A required NVIDIA request returns a
device or admission error if it cannot produce a verified CUDA frame.
