# Shared media workspace

The shared workspace supports media registration, stream cleanup, selected
project edits and preview. Portable packages embed the Next.js static Web UI
and detect your system FFmpeg automatically (or accept a custom path in
**Preferences -> External FFmpeg**).

## Open and import

Start the extracted executable without a subcommand. On Linux use
`./"Numera Wiz"`. On Windows open `Numera Wiz.exe` or run it from PowerShell 7.
Use `--data-dir` to choose writable local ext4 or NTFS storage. The portable
package supplies FFmpeg and ffprobe. A development build can use an explicit
`--components-dir` with the matching component bundle.

To launch the browser workspace, run `numera-wiz serve --open-browser` with a
named profile whose command, object and filesystem rights match the intended
work. The local owner serves the same Rust interface. See the
[CLI launch guide](CLI.md#start-and-attach). A browser session never interprets an uploaded
file's name as an authorized native filesystem path.

Choose media, drop a file, or enter a granted engine path and select Add media.
The native picker registers the selected path. The browser streams its selected
file to private managed storage, verifies the declared length and seals the
object before registration. Inspect the original stream inventory, including the
absolute source indices; index 0 is valid. The media catalog retains the original
display name even when managed storage uses a content digest.
Use **Probe** beside the input path for the read-only report from the same
`media.probe` command as the CLI. The report identifies the path it inspected.

## Shared commands

Open **Commands** from Stream Cleanup or Projects to use the registered media
and project operations in the native or browser workspace. Filter by name or
command ID. Select the operation to see its input schema and current limits.
Use the explicit project ID and expected revision for project writes. Enter
the parameters, then select **Review request** and **Send reviewed request**.
For example, select `projects.list`, leave the parameters as `{}`, and review
the authorized project list. The CLI uses the same operation and responds with
the same project state under equivalent rights.

The command workspace displays the result and the receipt, when one is issued.
**Save verified file** saves the original bytes of an interchange or chapter
document, or an exact PNG or audio observation. The workspace checks the
returned SHA-256 before opening the file picker.
If the connection fails, **Retry captured request** resends the same request
identity. The workspace obtains its replay scope during submission. Use the
editor for bins, the timeline, preview and reviewed export.

In the native owner workspace, review `access.credentials.issue` or
`access.tokens.issue`, then choose **Choose private credential file**. The
chooser opens in the private application directory when available. Select a
new file path to start issuance, or cancel to leave credentials unchanged. The result shows the file and token
ID. Closing the desktop waits for a started delivery to finish.

Use `access.replay_scope.create` with empty parameters to request an explicit
scope for the current owner. Automatic editor submission keeps its own scope.
See the [CLI command and profile guide](CLI.md) for access profiles and replay
scope use.

## Save an Avid clip log

Select a registered source and open **Avid Log Exchange**. Choose the log FPS
and select **Prepare ALE**. Use **Save ALE** to choose a file, or **Copy ALE** to
copy the verified text. Changing the source or FPS requires a fresh preparation.
Browser saving uses the browser's file picker.

## Review cleanup

Choose audio and subtitle selectors independently: all tracks, no tracks, exact
language codes, original indices, or title fragments. State what a selection
matching nothing means: skip this file, retain an empty selection, or reject it.
An audio-only source is not silently treated as a supported video cleanup job.

Partial order fields use comma-separated original indices. Unlisted retained
streams follow in their original order. Invalid comma-separated numbers reject
the whole entry; empty cells, signs, fractions, exponents and overflow are not
silently ignored. Preservation checkboxes independently
control extra video, cover pictures, attachments, data, unknown streams, tags,
dispositions and chapters. Tag rules match the original inventory and support
Keep, Set and Clear. Choose the explicit stream kind, including video, and use
original indices/languages to limit the rule. Later explicit edits win for each
field. The source is unchanged.

Choose **Remove by track position** in the audio or subtitle selection to remove
the same position across files with different track layouts. Enter `1` for the
second track of that type. The plan shows the original stream indices removed
from each source.

Selection report opens the same owner's source inventory and pure rule preview.
It shows every candidate as ready, skipped or rejected, with separate source and
retained counts. Switch between unique streams and original indices; tables use
pages of 32 rows. Per-file details show original retained indices, matches,
warnings and errors. Escape closes the report. Changing the form invalidates
it. This is registered metadata, not a fresh media probe or a produced output.
The current human form selects one asset; the canonical report also accepts a
bounded explicit set. For an authorized folder, use the [CLI folder workflow](CLI.md#folder-intake)
or its [MCP counterpart](MCP.md#typed-calls-and-retries).

File timestamps has three policies. Preserve timestamps is the default and
records a warning if exact access/modification values cannot be retained.
Require reviewed timestamps freezes the source values in the plan and refuses
publication if exact retention fails. New timestamps leaves the new object's
times. These are filesystem times, separate from packet timestamps. Output
ownership, permissions and ACLs follow owned-staging policy. Reading the output
later can change its access time.

Review the suggested destination or enter an authorized new destination. Review
cleanup plan freezes the selected source identity, component identities, outcomes,
output and invocation. The plan pane shows retained/dropped tracks and the
verification scope. Changing the form invalidates the reviewed plan. An existing
destination is preserved; it is not overwritten by a retry.

## Engine capabilities

Open **Engine capabilities** in the Stream Cleanup workspace. **Inspect** shows
the current component fingerprint and cached result. **Refresh** reads the
declared FFmpeg components and checks a software FFV1 encode/decode round trip.
In the native app, **Probe NVENC** requires an owner connection and checks
H.264 and HEVC encoding on the default NVIDIA device using a generated frame.
On Windows x64, use **Verify H.264 mirror** with the ID of a completed
strict H.264 NVENC mirror job. Keep its source and published output available.
The native owner checks the exact device, driver, media bytes, original
presentation clock and decoded samples. The panel shows the verified job and
error measurements.

Open **Compare verified mirror plans** to check retained CPU and NVIDIA
reviews for the same registered clip and new destination. Enter the IDs and
hashes from both reviews. For the job ID, use a completed **Verified NVIDIA
mirror** on that clip. **Review mirror pair** shows both plan IDs and their
pair SHA-256 after a fresh owner observation.

The current view shows the outcomes until the next capability request.
**Clear cache** removes the selected fingerprint from the owner's memory.

## Media inventory report

For a registered asset, open **Media inventory report** in Stream Cleanup.
Select **HTML**, **Text**, or **JSON**. Choose **Prepare**, then **Save**
for the selected format. The UTF-8 file contains declared container and stream
metadata from the registered probe. HTML opens in a browser.

## Contact sheets, covers, and video declarations

Scroll to the end of Stream Cleanup for these controls.

- **Source contact sheet** accepts a supported short, constant-frame-rate video.
  Select its original stream, choose **Prepare contact sheet**, then **Save
  contact sheet…**. The five tiles show the original frames containing 10, 25,
  50, 75, and 90 percent of the duration. Each row gives the frame index and
  exact presentation time.
- **Attached cover** saves an original PNG or JPEG cover from a registered
  Matroska or MP4-family source. Select its original stream, choose **Prepare
  cover image**, then **Save original cover…** to preserve the image bytes.
- **Add cover** reviews a new Matroska or MP4 output using a separately
  registered PNG or JPEG. Use the same container as the registered video and
  enter a fresh output path. The MP4 profile admits an H.264 High picture and
  optional stereo AAC LC, with supported tags and no existing cover or chapters.
  Review refuses hidden or ambiguous MP4 cover data.
  For an admitted Matroska or MP4 with one trailing PNG or JPEG cover, use
  **Edit cover** to review removing or replacing the original cover. Use the
  source container for the new output and check the original stream index in
  the review before running the plan.
- **Declared video signaling** shows the registered codec, pixel format, range,
  color primaries, transfer function, matrix and sample aspect ratio. Select an
  original video stream and choose **Read declarations**. Unspecified fields
  appear explicitly. Sampled range estimation and signal-only edits have their
  own controls.
- **AVC sample aspect ratio** reviews a new Matroska output. Select an 8-bit
  4:2:0 AVC stream with a known ratio, enter a ratio such as `4/3`, and choose
  **Review sample aspect ratio signal**. The job checks that the original
  packets, clocks and decoded samples match the output.

## Chapters

Open **Chapters** below the original stream inventory for a registered source
with chapters. The panel shows titles, exact ranges in ticks and their time
base. Select **Prepare FFmetadata** for the original document, or enter
retained source ranges and select **Prepare retimed FFmetadata**. Select
**Include container tags in export** before preparing if you want those tags.
Choose **Save FFmetadata** to select a file or **Copy FFmetadata** to copy the
same verified document. Browser saving uses the File System Access save picker.
For a registered WAV file, open **WAVE cues** and select **Read cue metadata**
to see the file's original sample offsets, region lengths and labels.
To replace chapters, enter a fresh `.mkv` destination, expand **Import chapters**
and paste the FFmetadata document. Enable **Apply document's container tags**
to update its listed container tags, then choose **Review chapter import**.
To remove chapters from an output, clear **Chapters** in **Preservation**
before reviewing the cleanup plan.

## Source frame preview

To keep the first two seconds of the selected video stream, choose **Save
two-second source preview…** in **Source frame preview**. Choose **No sound**
or a listed stereo 48 kHz audio stream. The saved MP4 uses the same source
segment as `media preview-segment --out`. Choose a new path in the desktop app
or an empty file in a browser with the File System Access save picker. The
client verifies the saved bytes against the preview before reporting success.

Open **Source frame preview** in the Stream Cleanup form. Select an original
video stream and a zero-based frame index, then choose **Decode frame**. The
preview loads from the registered source and fits the picture in the display.
For a single static PNG or JPEG, add the image with the usual file controls,
then choose **Decode frame** to display its only picture.

In the paired browser, select an admitted BT.709 video stream and choose
**Open two-second video preview**. Select **No sound** or an original stereo
48 kHz audio stream. Use the browser's playback controls to play or seek within
the excerpt. Closing the preview, choosing a different source or hiding the tab
ends playback.

In **Projects**, open **Timeline frame** in the detail pane. Enter an exact
sequence time and choose **Decode timeline frame**. Use **Previous frame**
and **Next frame** to move on the sequence's exact frame grid. The preview
shows the highest visible opaque layer at that time and black in uncovered gaps.

## Append audio and subtitles

Register the original MKV and each external source. Select the original MKV,
set a new `.mkv` destination, then open **Add or replace audio and subtitles**.
Choose the external sources in order. Use **Explicit track selectors** for
individual stream indices, language, title and disposition overrides. Choose
**Review track changes**, inspect the input-to-output mapping, then submit the
reviewed plan. **Remove original tracks** selects audio or subtitle streams to
drop. **Strip global metadata** can be used by itself or with the track changes.

For a supported picture-only H.264 High MP4, open **Append AAC audio**.
Choose one registered AAC-LC M4A source, set a new `.mp4` destination and
choose **Review track changes**. Submit the reviewed plan to preserve the
original picture and added audio packets and timing.

For selected PCM s16le mono or stereo tracks, open **Normalize PCM audio
loudness**, select up to two tracks and set each target and peak limit. Choose
**Measure and review**. The review lists each original measurement and target.

## Packet copy cut

Select a registered Matroska video and enter a new `.mkv` destination. In
**Cut at original packet boundaries**, enter the source start and exclusive end
as integers or fractions of a second. The start must be an original keyframe
on every ordinary picture stream. Choose **Review packet cut** and submit the
reviewed plan. The output keeps the original clock and drops chapters.

## Dispositions

Open **Disposition changes** in Stream Cleanup and choose an original audio or
subtitle stream. Its current flags appear below the stream selector. Use
**Add flags**, **Remove flags** or **Clear all target flags** to set the change.
**Only default of this type** changes the default flag among peers and
preserves their other flags.

Enter a new destination and choose **Review disposition** for one complete
change. This uses the same disposition review command as CLI and MCP. For
multiple disposition changes or changes combined with stream selection and
ordering, choose **Review cleanup plan**.

## Metadata changes

In **Metadata changes**, select the container or an original stream. Expand
**Current tags** to see the registered values. Add the tag edits, mark any tags
to remove, enter a fresh `.mkv` destination, then choose **Review tag changes**.
The review lists the requested changes. Running it verifies the preserved
streams, chapters and unrelated tags before publishing the output.

## Run and inspect

Use Ctrl+Shift+Enter on Windows/Linux or Cmd+Shift+Enter on macOS to review
the current cleanup settings from the cleanup workspace. The shortcut is
inactive while a text field or another workspace has focus.

Run reviewed plan, or press Ctrl+Enter on Windows/Linux and Cmd+Enter on macOS.
This shortcut has the same guard and submission handler as the button: a current
reviewed plan is required, and it is unavailable while a request is unresolved.
If a connection fails, Reconnect and retry the same request keeps its replay
identity instead of creating another job.

The job area shows accepted work, progress states, terminal outcomes and failures.
Cancel requests cancellation before the durable publication fence; cancellation
after that fence is reported as too late. Closing a client releases its client
lease while accepted jobs continue in the owner. Inspect the accepted job through
Job details control for its frozen plan, prepared stages, exact timestamp
outcomes, warnings, verification and published artifact. The summary indicates
recorded warning counts.

For a successful job, Output details requests its currently authorized artifact
manifest and displays verified size, SHA-256 and job identity. Copy manifest URI
copies only a lookup handle; the recipient still needs current job/command rights.
Use the authorized [Save verified output bytes](#save-verified-output-bytes) flow
to save a job's output. That section records the exercised native and browser
save routes.

A true unchanged copy must match complete source/output bytes. Remux must pass
structure and full packet-read verification under the declared clock policy.
Unadmitted framing changes fail verification; decoded fallback is not yet
qualified. A child exit code of zero alone never publishes an artifact.

## Evidence boundary

Hosted Chrome has exercised Choose media, streamed intake, Review and Run with
an independent byte-equality assertion. Hosted Linux X11 has exercised the actual
CI desktop executable, native path entry, registration, Review and keyboard Run,
with independent byte equality. The retained native screenshot and JSON report
identify the candidate head, actual CI merge commit and executable digest.
Run 40079710323 additionally exercised actual native Selection report input,
canonical completion, Escape and the subsequent output workflow; its report
and opened manifest PNGs were personally inspected. Real Chrome report input
was checked against the browser's actual canonical HTTP response. Windows/macOS compilation is separate from native interaction
qualification. Neither screenshot establishes preview, playback, complete
five-surface parity or the full initial application scope.

## Container profiles under qualification

The source adds an initial original-family MOV/MP4 MPEG-4 Part 2 ordinary-video
packet-copy route alongside Matroska. It is undergoing separate media CI. It
never silently drops unsupported retained streams, transcodes, changes brands
or strips required tags. An incompatible combination fails before execution.
See [profile scope](../development/original-container-profiles.md) for exact
limits and pending evidence. This is not full MOV/MP4 or complete F08 support.


## Save verified output bytes

Open Output details, then use Save verified copy. On native desktop, enter a
new absolute client file path or leave the destination blank for the OS Save As
picker. The browser uses its own File System Access save picker. Its selected
folder does not become an engine filesystem grant. The default filename uses
the authorized output basename when it is a safe portable component, otherwise
a bounded artifact-based fallback.

The copy has a separate progress/cancel control. Cancelling it does not cancel
the completed producer. Wait for active writes and cleanup; a request to stop
is not displayed as a confirmed stop. Length and SHA-256 are checked before
client publication. See [scope and limits](../development/client-artifact-save.md).
Actual Linux native destination entry, Save pointer input and the genuine OS
Save As picker passed independent saved/source byte equality in CI79. Chrome
Save and other platform variants are still undergoing hosted qualification.
Previous Output details screenshots alone do not qualify those routes.


Actual hosted Linux native typed-path Save, native OS Save As and headed Chrome
OS Save As all passed independent saved/source equality for the 197983-byte
fixture in run 40100432221, with one producer job. This is scoped runtime
evidence, not qualification of other browsers, operating systems or packages.

Execution limits under the cleanup form select the shared reviewed probe/
operation budgets. Disabled deadlines require protected local-owner authority;
a scoped browser session receives a permission error. Active job rows show
measured copy/verification-stage bytes. See the CLI manual for exact fields,
bounds and the distinction between a stage and the whole job.


## Authorized folder intake

Open Folder intake below Command details. Its separate scrollable window keeps
the form and retained results accessible without pushing the cleanup controls
below the viewport. Enter an absolute path on the engine's computer, select
recursion, exact relative exclusions and companion inventory/exclusion, then
register with the existing durable retry mechanism.
A browser picker uploads selected file bytes; it does not grant a native folder.
Inspect a retained snapshot ID to review its hash, completeness, bounds and
per-file outcomes. Open a successfully registered asset or include it in an
explicit cleanup batch. To review all registered video in a complete,
failure-free snapshot, enter an existing authorized output directory in a
separate tree and select **Review folder cleanup batch**. Choose **Preserve
source tree** to keep relative paths inside matching output subdirectories.
Create those subdirectories before review. Select **Copy inventoried companion
files** to include their verified byte copies. The batch window shows
the frozen snapshot, exclusions and member destinations. Select **Run reviewed
batch** after checking them. **Return to explicit candidates** leaves the
folder review. The
folder-derived review awaits hosted interaction evidence.


## Straight-alpha solids

In **New sequence**, select **Straight-alpha solids (RGB8)** before creating
the sequence. Place a **Finite solid** with an alpha between zero and one on a
higher video track. Where it overlaps a plain opaque solid below, the preview
and mixed render use their stored track order. An uncovered background is
opaque black. An opaque solid above both hides the lower layers. Alpha is
rounded to the nearest byte before blending. The output stays opaque.

This setting admits one translucent generated solid at a time. The foreground
can be a plain generated solid or use one Curves effect with an
[Alpha map](CURVES.md#remap-a-generated-solids-alpha). The opaque base stays
plain. Choose **Mixed picture and sound** to render the sequence or **Save frame PNG**
to save a still. Leave the setting off for the legacy finite and track
interchange workflows.

## Sequence marker navigation

Use [Timeline markers](SEQUENCE_MARKER_NAVIGATION.md) to move the playhead
to a previous or next marker in the active sequence.

## Timeline gap navigation

Click the timeline. Press Shift+Semicolon for the next sequence gap or
Ctrl/Command+Shift+Semicolon for the previous one. If the browser or operating
system uses the chord, open **Visible sequence range (exact seconds)**, then
**Gap navigation**, and click **Previous sequence gap** or **Next sequence gap**.
Select a track to see its own previous and next gap buttons. Gap navigation moves
the playhead to a strictly earlier or later gap start and preserves edit history.

Fresh browser profiles include this operation. For an existing browser
profile, use the owner-only [inspect and update recipe](CLI.md#authority-and-errors)
with `--name browser` and the inspected revision. Add `timeline.navigate_gap`
to `allowed_command_ids` and retain every other field and grant in the
replacement document, including `client_sessions`.

## RGB curves

Use the [RGB Curves guide](CURVES.md#edit-a-clip) for exact color point
controls in the native or browser Inspector. To remap coverage on an opted-in
finite solid, open [Alpha](CURVES.md#remap-a-generated-solids-alpha) in the
same Curves panel.

## Paste selected picture effects

Select a video clip and open **Timeline clipboard** in its details. Choose
**Copy picture effects**, select the effects you want, then select a different
video clip in the same sequence and choose **Paste picture effects**. The
selected effects follow the destination's current effects in their original
source order. Any destination transition stays last. A clip holds up to four
effects including its transition. Paste is one undoable edit.

Use a fresh copy at the displayed revision. Effects with enable holds require
the same source binding, source range and rate on both clips. Existing browser
profiles need an owner-reviewed `clips.attributes.apply` grant alongside their
project read and edit rights. Use the [inspect and update recipe](CLI.md#authority-and-errors)
and retain the other fields and grants.

## Project clip groups

Open Projects and a sequence to use the shared native/browser timeline. Select
beside a visible clip row adds or removes that clip from a group selection without
changing the inspected clip. Select at most 128 clips from the same captured
project, sequence and revision. The details panel shows the count and Clear
selection after Move/Split/Lift. Same-revision paging and track changes can retain
selections; revision/context changes, Refresh and leaving clear them.

Link requires two selected clips. Unlink uses selected clips, or the inspected
clip when it has a recorded group. Existing linked companions are included even
on other pages and tracks. The displayed group identity comes from the inspected
clip; no member count is inferred from a partial viewport. Current owner policy,
locks, source facts and revision still decide whether the edit is accepted.

The controls share the existing canonical mutation and durable retry path. While
loading or stale they cannot submit. Accepted receipt/revision details accompany
the normal projection reload. After a denied or stale request, explicitly Refresh
and review before another edit. An existing browser profile needs owner-reviewed
`clips.link` and `clips.unlink` allowlist entries; the workspace never adds them.

Inspect a timeline clip and open **Trim linked clips** to shorten its beginning,
end or both. Enter exact seconds using a numerator and denominator, then select
**Apply trim**. The edit applies to every linked clip and can be undone in the
project history. It leaves a gap where the removed time had been.

To rename one occurrence, inspect it and scroll to the end of **Selected
detail**. Open **Rename inspected clip**, enter the name, and choose **Rename
clip**. The edit applies to that occurrence at the captured project revision.
Undo restores the previous name.

For a selected registered clip, **Inspect original timecode** reads the
applicable declaration from its original source. **Edit project source
timecode** saves a project-specific interpretation. **Restore original timecode**
clears that interpretation. To check the originals of multiple sources, open
**Source availability** in the bin, select the source bindings, then choose
**Check selected originals**.

The new controls and appended real native/Chrome pointer/keyboard journey await
hosted qualification for this source. The journey places two finite solid-color
clips and independently checks Link/Unlink, exact-group Undo/Redo, unchanged
geometry/source bindings and reopening. It does not qualify mixed registered
video/audio, full C_M1, decoded preview or the full editor. Broader project editing,
playback, resources/fault coverage and full version 1 remain required.
## Stereo width

The Effects catalog **Stereo Width** and **Stereo Expander** share a width
control from 0 to 4 (default 1.5). Width 0 mixes both stereo channels to their
mid signal, 1 retains the original stereo image, and values above 1 increase
the side signal without changing the mid signal.

## Audio levels

Select a registered file in Stream Cleanup and expand **Audio levels**. Choose
the original audio stream to measure. Numera Wiz displays its decoded peak,
RMS, and sample count per channel from FFmpeg.
**Measure loudness** reports EBU R128 integrated loudness, true peak, range and
gate for the selected original track without changing the media.
Select at least two tracks in the same panel to compare their decoded signals.
The result groups matching streams by their original indices.

Expand **Compare video quality** on the reference file, set its start frame and
choose **Use stream as reference**. Open the candidate file, set its matching
start and frame count, and choose its video stream. Each result row identifies
the corresponding original frames and reports PSNR and SSIM.

Expand **Packets and decoded frames**, select the original stream, and choose
**First row** and **Rows** (1–64, default 16). Select **Scan stream** to see the
count reported by ffprobe and up to the chosen number of rows. Packet rows include
payload size and SHA-256. Decoded frame rows show video dimensions or the audio
sample count where available.

## Extract a stream

Choose a registered source, enter a new `.mkv` output path and expand
**Extract one stream**. Select the stream by its original index and review the
retained stream and destination. **Run reviewed plan** copies its packets and
publishes the new file after verification. For a registered Matroska
SubRip track, enter a new `.srt` destination to save standalone UTF-8 cues
on the original millisecond clock. The review lists the container metadata,
track tags and dispositions that SRT omits.

To extract from several files or create multiple outputs from one file, select
media in the library and open **Batch**. Enable **Extract streams**, select the
track type and one-based ordinal for each row, and enter a distinct new
`.mkv` path. **Add output for this file** adds another track from the same
source. Review the resolved original indices and the rejected rows before
running the batch. The batch shows each completed output on its own row.

For a retained folder scan, enter the separate output directory and expand
**Extract a track from each file**. Choose the track type and ordinal, then
review the generated Matroska names and any missing tracks. The ordinary
batch run and inspection controls apply.

## Review a configuration

Select a registered source and expand **Import FFmWiz settings**. Paste the
configuration and set the directory used to resolve media paths. Review the
diagnostics, then choose **Review imported job for the selected source**.
The selected file must match the configuration input. Review the planned
destination and retained streams before choosing **Run reviewed plan**.


On a registered Matroska asset, open **Split into separate packet-copy
files**, enter two or more exact source intervals and choose a new
`.mkv` path for each. The **Packet split** window shows each range and
its eligibility. Run the reviewed batch once all parts pass the checks.


Open **Burn text subtitles into video** on an FFV1 Matroska asset. Choose
an embedded SubRip track or register and select a UTF-8 SRT file. Select
the audio tracks you want to copy. For a tagged PQ or HLG source, choose
the BT.709 tone map and enter the source peak in nits. Enter a new
Matroska destination, review the plan, and run the job.


In **Edit audio samples**, select an original signed 16-bit PCM or FLAC
stream and a new `.wav` or `.mka` destination. Enter the sample intervals
in playback order.
Choose reverse and tempo for each interval. Review the output sample count
and run the job. `.mka` saves the result as lossless FLAC.


Open the first input and expand **Join compatible media in order**.
Select the remaining inputs in playback order. Choose whether to drop
audio or strip metadata. Review the segment offsets, then run the job.


Use **Change picture speed or reverse** for a registered short
Matroska FFV1 clip. Choose the original frame time, exclusive end,
tempo and playback direction. Review the output frame count and
presentation clock before running the job.


Use **Encode video** on a registered SDR FFV1, H.264, HEVC, AV1, VP9 or MPEG-4
asset in Matroska or self-contained MP4/MOV. Choose H.264, HEVC, AV1, VP9 or
MPEG-4, the picture, optional AAC audio, quality and CPU preset. MPEG-4
quality mode uses a quantizer from 1 to 31. Enter a new MP4 or Matroska
destination, then review and run the job.

Choose **Verified CPU mirror** in the same panel to review a horizontal mirror
with no audio. Use a new Matroska destination and a registered H.264 High
Matroska clip of at most 1 MiB with six 192×128 progressive, square-pixel
BT.709 pictures at 25 fps and no B-frames. The review shows the exact bounds
for the decoded comparison required before the output can be published.

Choose **Verified NVIDIA mirror** for the same source and output requirements
on Windows x64 with NVIDIA compute capability 8.9. Enter the full GPU UUID and
review the export. The selected device encodes at CQP 18. Publication requires
a decoded comparison of the exact staged output. A failed NVIDIA attempt ends the job.

Enable **Transform the picture** for crop, rotation, horizontal or vertical
flip and resize. For resize, choose preserve display aspect, square-pixel
stretch or square-pixel fit with padding. **Adjust color and detail**
opens grayscale, color, denoise, and sharpen or blur controls. Drag the
color values for quick changes, or click a value to enter an exact number
or fraction such as `1/16`. Press Enter to apply it, or clear the entry to
reset that adjustment. If an entry is invalid, correct the highlighted
value before reviewing the export.

For a registered folder, open **Encode folder video** in the folder review.
Set an existing destination outside the intake folder, choose the codec,
container, quality and audio handling, and use **Review folder encode**.
The batch preview lists each proposed output and its verification job.
