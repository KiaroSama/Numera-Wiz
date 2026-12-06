# Projects and timeline state — development

The implemented project commands store acknowledged edits in the application
database and share one service across CLI, MCP and the shared native/browser
workspace. Human controls provide authorized catalog discovery, project and
sequence creation, solid-color and registered-source placement, move/split/lift,
bounded clip selection, Link/Unlink, Undo/Redo, explicit stale-view Refresh and
catalog reopen. The desktop and browser can play a selected continuous range.
Link and Unlink passed hosted native and Chrome input journeys at the review
checkpoint. Portable project files, full checkpoints and general export remain
in development.

## Commands and identity

| Canonical command | Typed CLI | Behavior |
| --- | --- | --- |
| `projects.list` | `projects list` | Page authorized common project headers in ascending UUID order. |
| `projects.create` | `projects create` | Create a project and root bin at revision `0`. |
| `projects.inspect` | `projects inspect` | Read summary, one entity or a bin page. |
| `projects.package_plan` | `projects package-plan` | Preview direct registered whole-file sources in one sequence at its exact current revision. |
| `bins.add` | `bins add` | Create a child bin in the current project. |
| `bins.update` | `bins rename` | Rename a bin without changing its identity or contents. |
| `assets.query` | `assets query` | Filter project items and sort a selected bin by display name. |
| `sequences.create` | `sequences create` | Create explicit sequence settings and video/audio tracks. |
| `sequences.inspect` | `sequences inspect` | Read sequence detail, tracks or a bounded clip viewport. |
| `sequences.extract_subsequence` | `sequences extract-subsequence` | Copy the exact visible interval on explicit tracks into a new sequence. |
| `markers.update` | `markers update` | Edit a sequence marker and preserve its ID. |
| `tracks.set_enabled` | `tracks set-enabled` | Include or exclude one track from preview and render at the expected revision. |
| `tracks.set_locked` | `tracks set-locked` | Prevent track and clip edits until the track is unlocked. |
| `tracks.remove` | `tracks remove` | Remove one empty, unlocked audio or video track with no dependents. |
| `clips.place` | `clips place` | Place a registered physical stream or finite solid-color source. |
| `clips.move` | `clips move` | Move the selected/link-expanded clips by one exact delta. |
| `clips.link` | `clips link` | Expand complete clip topology and assign one shared opaque group. |
| `clips.unlink` | `clips unlink` | Expand complete clip topology and clear its groups and known link references. |
| `clips.split` | `clips split` | Split one clip and its linked partners at an exact sequence time. |
| `timeline.add_edit` | `timeline add-edit` | Split the selected clips crossing the playhead, or use one focused track. |
| `clips.trim` | `clips trim` | Shorten linked clips from the beginning or end. |
| `clips.slip` | `clips slip` | Move linked source windows while retaining timeline positions and durations. |
| `clips.remove` | `clips remove` | Lift clips without moving neighboring material. |
| `previews.program_segment` | `timeline preview-segment` | Prepare a short picture and sound window from one captured sequence revision. |
| `history.undo` | `history undo` | Apply the retained original inverse at a new revision. |
| `history.redo` | `history redo` | Reapply the retained original at a new revision. |

All writes require a retained replay scope and idempotency key. Except creation,
they also require the project UUID and its expected decimal-string revision.
Every accepted change advances that revision. Undo restores entity identities and
content at a new revision; it does not rewind the revision counter.

After a lost response, repeat the original command, scope, key, project, expected
revision and parameters. Replay returns its recorded receipt before checking a new
revision or source. Changing the expected revision on that retry changes the
request and produces `IDEMPOTENCY_CONFLICT`. After `STALE_REVISION`, inspect the
current state and deliberately submit a new operation identity.

Open **Collection preview** for a selected sequence in the native or browser
workspace, or run `numera-wiz projects package-plan --project PROJECT
--sequence SEQUENCE --revision REVISION`. The same query takes `sequence_id`
and `revision` through MCP. The result lists authorized whole-file size and
SHA-256 values recorded at registration, with referenced stream indices.
Collection execution, nested dependencies, and consolidation remain pending.

Project/sequence inspection queries carry `project.id` without
`project.expected_revision`; omit the latter entirely rather than setting it to
null. The catalog query has no project context. A captured read revision belongs in
`params.revision`. For example, a canonical write has this shape:

```json
{
  "api_version": 1,
  "request_id": "move-1",
  "command": {"id": "clips.move", "version": 1},
  "project": {"id": "<project-uuid>", "expected_revision": "5"},
  "replay_scope": "<retained-scope>",
  "idempotency_key": "move-1",
  "params": {
    "clip_ids": ["<clip-uuid>"],
    "delta": {"num": "1", "den": "4"},
    "collision": "reject",
    "link_policy": "expand"
  }
}
```

## Preview collection dependencies

Select a sequence and open **Collection preview**. **List registered sources**
uses the recorded file identities. **Verify registered file contents** checks
the whole available originals once per registered asset, up to 512 MiB in
total. The result lists unresolved clips and source binding IDs for changed,
unavailable, unsupported or over-budget dependencies. It omits native paths.

```text
numera-wiz projects package-plan --project PROJECT --sequence SEQUENCE --revision REVISION --verify-content
```

MCP uses `projects.package_plan` with `verify_content: true`. The preview
covers direct registered files in one sequence. Nested dependency traversal,
media copying and consolidation require additional project support.

## A small state-editing walkthrough

Use one absolute writable `DATA` directory throughout. Replace uppercase IDs and
`SCOPE` with actual returned values; these are placeholders, not shell variables.
Keep each command and its original retry identity privately.

```text
numera-wiz --data-dir DATA access replay-scope create --json
numera-wiz --data-dir DATA projects create --name "First project" --replay-scope SCOPE --idempotency-key project-1
```

Creation returns `project_id`, `root_bin_id` and revision `"0"`. Retain the project
ID or rediscover it with `numera-wiz --data-dir DATA projects list --limit 64`.
The shared GUI also provides project and sequence creation. For this CLI
walkthrough, create a four-frame-per-second sequence, retaining
`created.sequence_id` and `created.tracks[0].id`:

```text
numera-wiz --data-dir DATA sequences create --project PROJECT --expected-revision 0 --name "Sequence" --width 64 --height 48 --frame-rate 4/1 --sample-rate 48000 --audio-layout stereo --video-track Video --replay-scope SCOPE --idempotency-key sequence-1
numera-wiz --data-dir DATA clips place --project PROJECT --expected-revision 1 --sequence SEQUENCE --track TRACK --rgba 0,0,0,1 --source-duration 4/1 --source-start 0/1 --source-end 4/1 --sequence-start 0/1 --replay-scope SCOPE --idempotency-key place-1
```

Placement returns revision `"2"`, `created.source_id` and `created.clip_ids[0]`.
Call that clip `LEFT`. Split at two seconds; retain the returned right clip as
`RIGHT`. The left ID remains unchanged:

```text
numera-wiz --data-dir DATA clips split --project PROJECT --expected-revision 2 --clip LEFT --at 2/1 --replay-scope SCOPE --idempotency-key split-1
numera-wiz --data-dir DATA history undo --project PROJECT --expected-revision 3 --replay-scope SCOPE --idempotency-key undo-1
numera-wiz --data-dir DATA history redo --project PROJECT --expected-revision 4 --replay-scope SCOPE --idempotency-key redo-1
numera-wiz --data-dir DATA clips move --project PROJECT --expected-revision 5 --clip LEFT --clip RIGHT --delta 1/1 --replay-scope SCOPE --idempotency-key move-1
numera-wiz --data-dir DATA clips remove --project PROJECT --expected-revision 6 --clip RIGHT --replay-scope SCOPE --idempotency-key lift-1
numera-wiz --data-dir DATA projects inspect --project PROJECT
numera-wiz --data-dir DATA sequences inspect --project PROJECT --sequence SEQUENCE --projection viewport --track TRACK --start 0/1 --end 6/1 --limit 128
```

With no competing edits, the final revision is `"7"`. The remaining left clip
occupies `[1,3)` seconds; lift leaves its neighbors in place. Query a clip's entity
projection for its exact source range. A zero-delta move or supported boundary
split returns an accepted `no_change:true` receipt without changing revision,
entity bytes, history or redo. Locks, grids and compatibility still apply.

## Rename a bin

Open the bin in the project sidebar, choose **Rename current bin**, and enter
its new display name. The parent bin and search results show the new name after
the edit is accepted. **Undo** restores the old name and ordering.

```text
numera-wiz bins rename --project PROJECT --expected-revision REVISION --bin BIN --name "Édit selects" --replay-scope SCOPE --idempotency-key rename-bin-1
```

## Label project items and timeline clips

Open **Project label** beside a bin, sequence or source in the project panel.
For timeline occurrences, select clips and open **Timeline clip label** or
**Label selected timeline clips** in Selected detail. The timeline displays the
label alongside the clip ID. In the Inspector, a source's project label and the
original registered asset ID appear separately. Setting a label changes project
metadata only. Source bytes, paths, stream identities and clip timing stay intact.

```text
numera-wiz assets update-labels --project PROJECT --expected-revision REVISION \
  --target PROJECT_ITEM --target CLIP --label-id violet \
  --replay-scope SCOPE --idempotency-key label-selection
```

MCP and Commands expose `assets.labels.update`. A request updates up to 64
explicit targets as one undoable edit. Choose `none` or **None** to clear a
label. Label changes use the project revision and the same lock checks as other
edits. Splitting or duplicating a labeled clip retains its label.

## Project notes

Open **Project notes** in the project panel and select **Load project note**.
Edit the note and choose **Save note** to create one undoable project revision.
An empty note clears the text. A failed save leaves the committed note intact.

```sh
numera-wiz projects notes --project PROJECT --revision REVISION
numera-wiz projects update-notes --project PROJECT --expected-revision REVISION \
  --file note.txt --replay-scope SCOPE --idempotency-key KEY
```

Notes preserve UTF-8 text, tabs and line endings up to 8192 bytes and travel
with the project history. The canonical operations are `projects.notes.get`
and `projects.notes.update`.

To log an asset in a project, select one of its registered clips and open
**Asset logging fields** in **Selected detail**. Load the fields and enter a
description, tape, scene, take or comment. Each field accepts up to 256 UTF-8
bytes. Saving commits the fields as one Undo step in the current project.

```sh
numera-wiz assets metadata --project PROJECT --revision REVISION --asset ASSET
numera-wiz assets update-metadata --project PROJECT --expected-revision REVISION \
  --asset ASSET --file fields.json --replay-scope SCOPE --idempotency-key KEY
```

The JSON document contains `description`, `tape`, `scene`, `take`, and
`comment`. Use empty strings to clear fields. The owner verifies current access
to the registered asset and preserves the original media bytes.

## Recent command events

Open **Events** in the workspace toolbar and choose **Refresh events**. Filter
by completed or failed outcome and by a command prefix such as `clips.`. The
view shows up to 64 matching operations from the current owner session.

**Clear matching events** clears that view through its captured cursor. Newer
events and the durable project, job, and receipt history remain available.

```sh
numera-wiz events list --outcome failed --command-prefix clips.
numera-wiz events clear --owner-epoch EPOCH --through SEQUENCE \
  --outcome failed --command-prefix clips.
```

Use the `owner_epoch` and `through` returned by the list command. The CLI, both
GUIs and MCP use the same principal-bound `ui.events.list` and `ui.events.clear`
operations.

## Link and unlink topology

The native and browser workspaces share the same Rust Link/Unlink controls.
Use Select beside visible clip rows to capture up to 128 distinct clips. Move,
Trim, Lift, Lock and Unlock use that selection across pages and tracks. Clear
the selection to use the inspected clip. Split still uses the inspected clip
and its linked companions. Link needs at least two selected clips. Unlink uses
the selected clips, or the inspected clip when it has a recorded group. The
inspector displays that clip's link group identity.

Selections belong to one captured project, sequence and revision. Same-revision
paging and track changes retain captured selections; changing context or revision,
explicit Refresh, or leaving clears them. Existing linked companions are included
across pages and tracks. The owner validates that expansion, locks, access and
binding facts. While loading, stale or awaiting a response, the controls cannot
submit. Accepted results reload the normal captured projections and show the
actual receipt/revision. A denied or stale edit leaves the displayed topology
unchanged and requires explicit Refresh before another edit. Stored profiles must
explicitly allow both command IDs; the UI does not grant itself those rights.

`clips.link` and `clips.unlink` use the same canonical service through the shared
GUI, typed CLI and MCP. Both accept 1–128 distinct seed `clip_ids` and require
`link_policy:"expand"`; the typed CLI supplies that policy. Repeated `--clip`
flags select seeds. Duplicate seeds reject. Expansion includes complete group
membership and both incoming and outgoing direct clip links, up to 128 resolved
clips, all in the same sequence. Existing locks, compatibility, frozen binding
validation and edit budgets still apply before any no-change acceptance.

Link requires at least two resolved clips, even when one seed reaches the whole
component. It assigns one fresh collision-checked opaque `link_group_id`, retaining
direct links, geometry and source bindings. The ID is not a Group entity. If all
resolved clips already share one non-null group, Link returns that same ID as a
validated no-change without allocating another ID. Unlink needs at least one
resolved clip, expands the whole component, and clears only group values and known
`role:"link"` references. It allocates no IDs; already unlinked members retain
their raw bytes.

The following is an illustration, not a recorded CLI execution, and is independent
of the preceding walkthrough. Starting state: project `PROJECT` is at revision
`"8"`, with distinct unlinked clips `CLIP_A` and `CLIP_B` in one sequence, no direct
links and no other group members. `DATA`, `PROJECT`, `CLIP_A`, `CLIP_B` and `SCOPE`
are placeholders; replace them with an absolute data directory, returned IDs and
a privately retained replay scope. The operation keys/request IDs below are
illustrative, fresh identities in that scope.

```text
numera-wiz --data-dir DATA clips link --project PROJECT --expected-revision 8 --clip CLIP_A --clip CLIP_B --replay-scope SCOPE --idempotency-key topology-link-1 --request-id topology-link-1
numera-wiz --data-dir DATA clips link --project PROJECT --expected-revision 9 --clip CLIP_A --replay-scope SCOPE --idempotency-key topology-link-noop-1 --request-id topology-link-noop-1
numera-wiz --data-dir DATA clips unlink --project PROJECT --expected-revision 9 --clip CLIP_A --clip CLIP_B --replay-scope SCOPE --idempotency-key topology-unlink-1 --request-id topology-unlink-1
numera-wiz --data-dir DATA history undo --project PROJECT --expected-revision 10 --replay-scope SCOPE --idempotency-key topology-undo-1 --request-id topology-undo-1
numera-wiz --data-dir DATA history redo --project PROJECT --expected-revision 11 --replay-scope SCOPE --idempotency-key topology-redo-1 --request-id topology-redo-1
```

With no competing edits, Link advances to `"9"`; the second Link is no-change at
`"9"`. Unlink advances to `"10"`, Undo to `"11"` and Redo to `"12"`. Undo restores
the same group ID and retained entity images; Redo reapplies the stored images,
without generating a replacement group.

Link's `created` value is exactly `{link_group_id, clip_ids}`; Unlink's is exactly
`{clip_ids}`. In each, `clip_ids` is the sorted complete resolved selection,
including unchanged members. These fields describe the resolved topology;
`changed_ids` contains only actual changes. A validated no-change returns an
accepted, replayable receipt with `no_change:true` and empty `changed_ids`, while
revision, raw project/entity bytes, history and redo remain unchanged. Retrying a
lost response uses the exact original identity, expected revision and parameters,
including for no-change; it is different from the fresh second Link above.

## Rejoin a through edit

Select a track and set the viewport range. In **Selected detail**, expand
**Through edits** and choose **Find through edits in view**. Choose **Join
through edit** beside a returned cut. Both timeline and source boundaries
must meet exactly on every linked track, and the editor checks locks and
dependencies. The join keeps each left clip and its group identity. Undo
restores both halves and their original link groups.

The search includes cuts at the range start and excludes cuts at the end.
Narrow the range if it contains more than 64 clips. The search includes the
neighbor needed to qualify a cut at the range start. The result belongs to
the selected track and revision, so search again after changing either.

```text
numera-wiz timeline list-through-edits --project PROJECT --revision REVISION --sequence SEQUENCE --track TRACK --start 0 --end 10
```

```text
numera-wiz clips join-through-edit --project PROJECT --expected-revision REVISION --left LEFT --right RIGHT --replay-scope SCOPE --idempotency-key join-through-edit
```

MCP uses `timeline.through_edits.list` to search and `clips.join_through_edit`
with `left_id` and `right_id` to join. Differing effect stacks or gains,
unmatched linked tracks and discontinuous source windows prevent a match.

Check cuts in the displayed track and choose **Join selected through edits**
to heal them with one Undo. A middle clip shared by two selected cuts is
absorbed into the earliest clip. Each right clip and its owning track must
pass the normal edit checks. One invalid pair rejects the whole batch.

```text
numera-wiz clips join-through-edits --project PROJECT --expected-revision REVISION --pair LEFT,MIDDLE --pair MIDDLE,RIGHT --replay-scope SCOPE --idempotency-key join-through-edits
```

The **Commands** workspace and both MCP transports accept
`clips.join_through_edits` with `adjacent_clip_pairs` containing up to 63
`{left_id, right_id}` objects and `attribute_equality_policy` set to `exact`.
All pairs belong to one sequence. The batch may name cuts on different tracks.
Pass each linked cut once. `created.joined_count` counts the joined boundaries
on all linked tracks. Authorize the new command explicitly in existing scoped
browser or machine grants.

## Make a subsequence

Apply the **Visible sequence range**, expand **Make subsequence**, name the new
sequence and check the source tracks to copy. Choose **Copy visible range to
new sequence**. The editor opens the new sequence at zero. One Undo removes
it, and Redo restores the same IDs. The original sequence and its clips stay
in place.

```text
numera-wiz sequences extract-subsequence --project PROJECT --expected-revision REVISION --sequence SOURCE --track PICTURE --track AUDIO --start 1/4 --end 3/4 --name "Selected range" --replay-scope SCOPE --idempotency-key excerpt-1
```

MCP uses `sequences.extract_subsequence` with `sequence_id`, `range`, `track_ids`,
`name` and `source_removal` set to `false`. The copy uses a half-open interval.
Both endpoints must align with every selected track's clock. It retains the
gain, names and participation of the selected tracks, shares the existing source
bindings and preserves leading gaps. Include every member of each current link
group in the selected tracks and range. The command supports up to sixteen
tracks and sixty-four unit-rate clips. Empty selections, partial groups, explicit
legacy clip links, locked items, clip effects and sequence captions prevent the
copy. Sequence markers
stay in the original. The command requires explicit authorization in an existing
scoped browser or machine grant.

## Slip a source window

In Projects, inspect a clip, open **Slip linked clips**, and enter a signed
source offset in seconds. A positive offset selects later source material.
Source windows move together across linked tracks. Timeline ranges, clip IDs
and link groups retain their identities. Undo restores the original windows.

```text
numera-wiz clips slip --clip CLIP --delta -1/4 --project PROJECT --expected-revision REVISION --replay-scope SCOPE --idempotency-key slip-clip
```

MCP uses `clips.slip` with `clip_ids`, a rational `delta` and
`link_policy: "expand"`. The offset must land on every affected track's grid.
Slip accepts finite solid colors and up to eight distinct registered streams
in one edit. Each registered stream needs a probe-declared interval. The
engine checks the resulting range, current access and the registered source
identity before committing the edit. A zero offset returns a no-change receipt.

## Close an empty timeline range

Open **Visible sequence range (exact seconds)** and enter the start and
exclusive end of an empty region. Use **Close gap on selected track** or
**Close gap across all tracks**. The edit shifts later clips left by the gap
length. Source ranges, clip IDs, link groups and sequence markers retain their
values. Undo restores the complete original timeline positions.

```text
numera-wiz timeline remove-gap --project PROJECT --expected-revision REVISION --sequence SEQUENCE --track VIDEO --track AUDIO --start 1 --end 4 --replay-scope SCOPE --idempotency-key close-gap
```

MCP uses `timeline.remove_gap` with `sequence_id`, `track_ids` and the
half-open `range`. Both endpoints must be on each selected track's grid.
Include every linked companion in the later clips through the selected tracks.
An occupied range returns `GAP_NOT_EMPTY`. One operation covers up to 16
tracks and 128 clips. An empty tail returns a no-change receipt.

## Track participation

In Projects, select an audio or video track and choose **Disable track**.
Preview and render omit that track's clips. Choose **Enable track** to include
them again. The track, clip positions and link groups retain their identities.
Undo restores the previous enabled state.

```text
numera-wiz tracks set-enabled TRACK --enabled false --project PROJECT --expected-revision REVISION --replay-scope SCOPE --idempotency-key disable-track
```

MCP exposes the same edit as `tracks.set_enabled` with `track_id` and
`enabled` parameters. Use its ordinary project write context. The
`sequences.inspect` track page includes each track's committed `enabled` state.

## Lock a track

Select a track and choose **Lock track**. The track stays visible and audible
according to its existing settings. The owner refuses moves, trims, placement
and track settings changes that affect the locked track. Choose **Unlock track**
or Undo to restore editability. A locked sequence protects its tracks.

```text
numera-wiz tracks set-locked TRACK --locked true --project PROJECT --expected-revision REVISION --replay-scope SCOPE --idempotency-key lock-track
```

The MCP command is `tracks.set_locked` with `track_id` and `locked`.
The track page includes `locked: true` for a committed lock.

## Remove an empty track

In Projects, select an empty track under **Tracks**, expand **Remove track**,
and choose **Remove empty track**. The sequence must keep at
least one track. The owner also checks for stored references to the track.
A locked track, a locked sequence, or any dependent blocks the edit.

```text
numera-wiz tracks remove TRACK --sequence SEQUENCE --project PROJECT --expected-revision REVISION --replay-scope SCOPE --idempotency-key remove-empty-track
```

The MCP command is `tracks.remove`. Send `sequence_id`, one ID in `track_ids`,
`content_policy: "require_empty"`, and `reroute_policy: "reject_dependents"`
with the same project write context. The owner checks at most 16 MiB of project
entity records to prove that the track has no live dependents. Undo restores
the original track ID and order. Surviving tracks and clips keep their order,
IDs and contents.

## Enable or disable clips

Open **Clip contribution** in **Selected detail**. Choose **Enable** or
**Disable** to assign the same state to the selection. **Toggle each** flips each
clip's own state, including linked companions, exactly once. Disabled clips
stay editable and keep their place on the timeline. Program preview and export
omit their contribution. An attached dip to black must be removed before
changing a clip's contribution.

```text
numera-wiz clips update --clip CLIP --enabled toggle-each --project PROJECT --expected-revision REVISION --replay-scope SCOPE --idempotency-key toggle-clips
```

Repeat `--clip` to identify multiple clips. Use `true`, `false` or `toggle-each`
on the CLI. MCP `clips.update` takes `clip_ids`, a Boolean `enabled` or the
string `"toggle_each"`, and `link_policy: "expand"`.

## Lock or unlock clips

Select a clip and choose **Lock clip** or **Unlock clip** in **Selected detail**.
The command applies to the clip and its linked companions. A locked track or
sequence blocks the operation. Unlock the enclosing track before changing a
clip lock. Locked clips continue to play and render, and the lock change can be
undone or redone.

```text
numera-wiz clips set-locked --clip CLIP --locked true --project PROJECT --expected-revision REVISION --replay-scope SCOPE --idempotency-key lock-clip
```

Repeat `--clip` for multiple selections. Use `--locked false` to unlock.
MCP `clips.set_locked` takes `clip_ids`, `locked` and `link_policy:"expand"`.

## Roll a cut between adjacent clips

Select the clip before the cut and open **Roll cut to next clip**. Enter a
signed offset on the track's exact clock. The next clip can be on another
viewport page. The two clips retain their IDs and combined timeline extent.
The longer side uses more of its original source.
Every linked track must have a corresponding adjacent pair. Undo restores
the whole cut.

```text
numera-wiz clips roll --left LEFT --right RIGHT --delta 1/24 --project PROJECT --expected-revision REVISION --replay-scope SCOPE --idempotency-key roll-cut
```

MCP `clips.roll` uses `left_id`, `right_id`, `delta` and `link_policy:"expand"`.

## Slide a clip between its neighbors

Select a clip with touching neighbors on both sides of the same timeline track.
They can be on different viewport pages. Open **Slide clip between neighbors**
and enter a signed offset on the exact frame or sample grid. Negative moves
earlier. Positive moves later. The selected clip keeps its duration and source
window. Its neighbors absorb the change at the two cut points so the outer
endpoints stay fixed.

With linked clips, each affected track needs a matching left, center and right
clip in the respective linked groups. This edit supports clips at normal,
forward speed. A gap, a locked clip or track, or insufficient source handles
blocks the whole edit. Undo restores all three clips on every affected track
together.

```text
numera-wiz clips slide --left LEFT --clip CENTER --right RIGHT --delta -1/24 --project PROJECT --expected-revision REVISION --replay-scope SCOPE --idempotency-key slide-left
```

MCP `clips.slide` takes `left_id`, `clip_id`, `right_id`, `delta` and
`link_policy:"expand"`.

## Edit the track lanes

Open a sequence and select **Track lanes**. The shared time rail displays the
captured video and audio tracks against the same visible range. Click a track
name or clip to inspect it. Shift-click a clip to add it to the group selection.

Drag the body of a clip along its track to move it on that track's exact frame
or sample grid.
Dragging a member of the group moves the captured selection by one common delta.
The owner checks the current revision, linked clips, locks and collisions before
one history edit commits. **Undo** restores the original positions.

Select an unlocked clip and drag its left handle right or its right handle left
to shorten it on the track's exact grid. Only visible ends of the inspected
clip have handles. The owner applies the same trim to its linked clips when
they can all accept the edit. Use **Undo** to restore their source windows and
placement. For an exact numeric trim, use the inspector or `clips trim`.

Drag an individual clip into another unlocked track of the same media kind to
change tracks. The clip keeps its identity, duration and source window. Its
linked companions retain their tracks and move by the same signed time delta.
For the same edit from the CLI, name one `--clip` and add `--target-track TRACK`
to the `clips move` command. A zero `--delta` changes tracks at the same time.

Open **Place source…**, choose a source and its physical stream, then set its
source range. For a video stream, decode its frame in the source monitor.
**Mark In** takes the observed presentation time and **Mark Out** uses the
verified end of the presented frame. Both are expressed on the asset's exact
source clock. You can also enter the time range directly.

Select **Use source in track lanes**, then drag the captured source to an unlocked
lane of the matching media kind. The highlighted destination stays provisional
until the owner accepts the exact `clips.place` request. The command-line
equivalents are `clips move` and `clips place` with the same project revision,
track, timing and source range. [Command definitions](#commands-and-identity)

## Page a live timeline

Open **Visible sequence range → Live viewport session** and select **Open live
viewport**. **Previous screen** and **Next screen** move by one visible time span.
The first screen starts at zero. Paging uses the existing viewport projection and
preserves the project revision and edits. In the same panel, make the video or
audio tracks taller or shorter. The change applies to all lanes of that kind in
the live viewport, in 12-point steps between 24 and 240 logical points. All
followers use the owner's acknowledged height, starting at 32 points for a new
session. This setting lasts for the live viewport session.

Copy the session ID and use the same access profile for the CLI. Attach once per
controller. Take the generation, session revision, sequence, next control sequence,
width and exact seconds-per-point scale from the attachment. The GUI follows
acknowledged changes to its named session.

To follow a session opened by the CLI or another editor window, open the same
project and sequence, paste its ID in **Live viewport session**, and select
**Follow viewport**. Use the same owner or access profile and project revision
as the session.

```text
numera-wiz timeline viewport attach --session SESSION
numera-wiz timeline viewport page --session SESSION --generation GENERATION --session-revision SESSION_REVISION --control-stream STREAM --control-sequence SEQUENCE_NUMBER --sequence SEQUENCE --direction next --viewport-width WIDTH --time-scale NUM/DEN
numera-wiz timeline viewport resize-tracks --session SESSION --generation GENERATION --session-revision SESSION_REVISION --control-stream STREAM --control-sequence SEQUENCE_NUMBER --sequence SEQUENCE --media-kind video --direction increase
numera-wiz timeline viewport inspect --session SESSION
numera-wiz timeline viewport detach --session SESSION --generation GENERATION --control-stream STREAM --sequence SEQUENCE
```

The corresponding MCP command is `ui.timeline.track_heights.update`. It uses
`media_kind` and `direction` with the same session, sequence and controller
identities as paging.

For an interrupted command, retry with the same fields. Refresh the session
state before choosing a new control sequence. A project edit requires a new
viewport session. **Stop following viewport** and applying an explicit visible
range release this editor's attachment. Other attached clients can continue
paging. The CLI detach uses the controller identity from its attachment and
reports whether it released that slot. If access is lost, the GUI still stops
following locally. Unused sessions expire after 30 seconds.

## Project keyboard shortcuts

Use Command on macOS and Ctrl on Windows or Linux. Command/Ctrl+Z undoes
the current project edit and Command/Ctrl+Shift+Z redoes it. Both follow the
same revision and access checks as the buttons.

Click the timeline to activate its shortcuts. Down and Up move the playhead
to the next and previous clip boundary on the selected track within the
captured range. With track lanes shown, Shift+Down and Shift+Up search every
captured track. Left and Right step one frame, or five with Shift.
Shift+Home and Shift+End seek to the selected clips' first and final frames.
Apply a smaller range if the viewport has another page. The new position
appears in **Timeline frame** and the status bar. Choose **Decode timeline
frame** to display that frame. [FilmCraft Default bindings](https://github.com/storytold/filmcraft/blob/d643a886650bfbf16f24762274054575aa1e8f20/crates/engine/src/shortcut_presets.rs#L158)

Shift+Semicolon seeks the next gap in the whole sequence. Ctrl/Command+Shift+Semicolon
seeks the previous one. [Gap navigation](GUI.md#timeline-gap-navigation) has buttons
for both directions and for the selected track. Use the buttons if the browser or
operating system uses the key combination.
[FilmCraft sequence gap bindings](https://github.com/storytold/filmcraft/blob/d643a886650bfbf16f24762274054575aa1e8f20/crates/engine/src/sequence_tools.rs#L78-L91)

`D` selects the clip under the exact time shown in **Timeline frame**.
Use **Add Edit** or Command/Ctrl+K to split the selected clips that cross
the playhead. In the browser, Shift+B also invokes **Add Edit**. If none of
the selected clips crosses the playhead, Numera uses the focused track.
Backspace or Delete lifts the selected clip. Edit fields retain their
keyboard input.

On the CLI, run `timeline add-edit` with `--sequence`, an exact rational
`--at`, the project and expected revision. Repeat `--clip` to pass a
selection and provide `--track` for an explicit fallback. MCP takes the
same values as `sequence_id`, `at_sequence`, `selected_clip_ids` and
optional `target_track_id`.

This operation splits plain unit-rate clips. Linked clips are split
together, and locked clips, unsupported attributes or an off-grid
point reject the entire edit. A playhead on a cut or in a gap with
no crossing clip leaves the history unchanged. Undo once to restore
the whole cut.

Command/Ctrl+Left or Right moves the selected clips one frame, or five with
Shift. Add Alt to slip the source window by those frame counts. The left slip
chooses later source content while the clip keeps its timeline position.
Alt+Up or Down moves one selected clip to the adjoining compatible track.
The CLI equivalents are `clips move --delta`, `clips move --target-track`, and
`clips slip --delta` with explicit clip IDs and the same expected revision.

In the Source Monitor, I and O mark the verified frame's In or Out. Comma
inserts patched streams at the playhead and period overwrites there. The
corresponding commands are `previews observe` for verified timing and
`clips place-patched` with `insert` or `overwrite` and the same source marks.

Open **Keyboard shortcuts** in the project status pane. Search by action,
command or key, then select an action to assign a new key and modifiers.
**Unassign** removes its active binding. **Restore this default** also restores
its browser alternative, when it has one. **Save shortcut overrides** applies
the draft to the current profile. Use **Keymap JSON** to edit or copy the same
override document for use with the CLI. A null chord unassigns a binding, and removing
the override restores its default.

Saved overrides load when the editor opens a project. Reload them before
editing if another client has changed the keymap. Overlapping contexts reject
duplicate chords. Text fields, active input composition and other dialogs
retain keyboard input.

CLI `shortcuts inspect` and MCP `shortcuts.inspect` return the current
configuration and effective bindings. CLI `shortcuts update KEYMAP.json
--expected-revision N` and MCP `shortcuts.update` save the same override document
using an explicit mutation identity. The editor uses the preferences retained
for the current principal. If it cannot read those settings, the default
bindings remain available.

## Timeline clipboard and duplicates

Select clips in one sequence and open **Timeline clipboard** in **Selected
detail**. **Copy clips** captures the selected clips and their linked partners.
**Paste at playhead** makes new clips on their original tracks, starting the
earliest copy at the playhead. **Duplicate at playhead** copies the current
selection directly. The timeline shortcuts are Command/Ctrl+C and
Command/Ctrl+V. The controls also work when the browser reserves those keys.

Copies keep relative timing, source ranges, labels and effects. They share
existing source bindings and get new clip and link-group identities. Copy can
precede unrelated project changes. If a copied clip or source binding changes,
copy it again. A locked clip, locked track or destination overlap rejects the
entire edit. Undo removes the whole duplicate, and Redo restores the same IDs.

Use CLI `clips copy --project ID --sequence ID --revision N --clip ID` and save
its JSON output. `clips paste --clipboard PATH --at TIME` accepts that response
or its result object. Use `clips duplicate --sequence ID --clip ID --at TIME`
to duplicate directly. Both writes need `--project`, `--expected-revision` and
the retained mutation identity. MCP uses `clips.copy` and `clips.duplicate`.

## Play a continuous range

Set the visible range and choose **Timeline frame → Play visible range**.
One local FFmpeg process produces the selected picture and sound. The desktop
monitor verifies the encoded stream before playing it in the workspace. The
browser starts playback after you click Play in the monitor and keeps a few
seconds buffered and releases older frames. Close the monitor or select a new
range to start at a different position. Playback follows the selected project
revision and source permissions.

`timeline preview-segment --continuous` and MCP `previews.program_playback`
return the request for a selected project revision. An authenticated
`POST /api/v1/previews/program` returns the AVC/AAC fragmented MP4 stream.
Grant `previews.program_playback` to the paired client for the request and
stream. `previews.program_segment` governs the separate short-window preview.
In the CLI, add `--out program-preview.mp4` to consume that stream and save a
verified new file for the same exact revision and range. In the desktop and
browser workspaces, choose **Timeline frame → Save visible-range preview…**
for the same file. The save verifies the written bytes. Choose a new
destination on desktop. The browser requires a
File System Access save picker and asks for consent before replacing a file.

**Play visible range** accepts up to ten minutes at 60 fps or less in both
workspaces. Choose endpoints on the sequence’s frame and sample grids. The
picture keeps the exact range and sound plays the complete 48 kHz stereo
samples that fit within it. This also works on fractional frame rates when
the range starts or ends between ticks on the playback audio clock.
Portable desktop packages include the decoder. Development builds can select
one with `--components-dir`. **Play timeline window** uses the separate local-owner
monitor for immediate short-range playback.

## Export a CMX 3600 cut list

Select an enabled picture track in a sequence at 24, 25 or 30 fps. Set an
exact visible range, open **Export picture track as EDL**, and prepare the
cut list. **Copy EDL** copies the file text. **Copy reel map** attaches each
short reel name to the registered asset ID, physical stream index and source
digest for relinking.

```text
numera-wiz timeline export-edl --project PROJECT --revision REVISION --sequence SEQUENCE --track TRACK --start 0 --end 8 --out cuts.edl
```

`--out` saves the checked document to a new client-side file. Existing
files are preserved. The CLI and MCP `interchange.edl.export` return the same document and reel
map under `document` and `reels`. Record timecodes use sequence time and source
timecodes use the registered asset origin. The export uses non-drop timecode,
unit-rate cuts and black events for gaps. Color generators and timing outside
the admitted grid return an error. The selected-track export covers picture cuts.

### Import a cut list

Select the destination picture track at the same frame rate. Open **Import
picture cut list**, paste the EDL and its JSON reel map, and choose **Apply cut
list**. Black events become opaque black clips. Every media reel must identify
an authorized registered asset, stream and matching SHA-256 digest. The selected
track must have free space at the original record times. The import accepts up
to 63 contiguous non-drop picture cuts. One Undo or Redo applies to the entire
list.

```text
numera-wiz timeline import-edl --project PROJECT --expected-revision REVISION --sequence SEQUENCE --track TRACK --fps 24 --file cuts.edl --reels reels.json --replay-scope SCOPE --idempotency-key import-cuts
```

Save the export's `reels` array as `reels.json`. Omit `--reels` for a black-only
list. The MCP command `interchange.edl.import` accepts the UTF-8 `document` and
the `reels` array directly, along with the destination sequence, track and frame
rate. The receipt includes the document digest and the created clip IDs in cut
order.

## Exchange a track with OpenTimelineIO

Select an enabled video or audio track at unity gain and open
**OpenTimelineIO**. Prepare the visible range, then copy the OTIO document
and its media bindings. Paste both values on a matching destination track
and choose **Import at range start**. A single Undo or Redo covers the import.

```text
numera-wiz timeline export-otio --project PROJECT --revision REVISION --sequence SEQUENCE --track TRACK --start 0 --end 8 --out timeline.otio
numera-wiz timeline import-otio --project PROJECT --expected-revision REVISION --sequence SEQUENCE --track TRACK --start 0 --file timeline.otio --sources sources.json --replay-scope SCOPE --idempotency-key import-otio
```

The export returns the document, its SHA-256 digest and a `sources` array.
Save the array as `sources.json`. The CLI verifies the document digest before
saving it to a new file. MCP offers the same operations through
`interchange.otio.export` and `interchange.otio.import`.

Every external reference needs a binding from the exact `target_url` to an
authorized registered asset, its physical stream index and content SHA-256.
Numera exports opaque `urn:numera-wiz:asset:` references so an interchange
file carries no local paths. Bind or relink these references in another editor.
Import resolves the explicit binding and checks the held media digest. The URL
itself is treated as an identifier throughout import.

The supported subset includes a `Timeline.1` with one flat video or audio
track, `Clip.1` or `Clip.2` cuts, `Gap.1` and the Numera Wiz solid-color
generator. It accepts integer ticks and positive integer or standard
24000/1001, 30000/1001, 60000/1001 and 120000/1001 rates. Cuts and the full
destination interval must align to the destination track grid. The interval
must be empty, including its gaps. The `--start` option sets the destination
offset. OTIO's `global_start_time` is timecode metadata. Use the exported
range length when selecting a range that includes trailing empty space.

Each import admits up to 63 cuts and a 96 KiB document. Nested tracks,
transitions, effects, markers, alternate references and unresolved media
require separate conversion. The format follows the official OTIO schema.
[OpenTimelineIO schema](https://opentimelineio.readthedocs.io/en/v0.18.1/tutorials/otio-serialized-schema.html)

## Exchange a track with Final Cut Pro 7 XML

Open **Final Cut Pro 7 XML** on a selected track in the Projects workspace.
Prepare the visible range, then copy the XML and its media bindings. The CLI
uses the same selection with `timeline export-fcp7` and `timeline import-fcp7`.
The request parameters match those of the corresponding OTIO commands. MCP
uses `interchange.fcp7.export` and `interchange.fcp7.import`.

The supported xmeml v4 and v5 subset contains one video or audio track with
registered-media cuts on a whole-frame grid. Record positions and duration
preserve the gaps, including trailing empty space. Every imported `pathurl`
must match an explicit registered media binding. The exporter supplies an
opaque placeholder for each source. Relink the files in the receiving editor.
The 96 KiB document and 63-cut limits also apply to this format.
[Apple Final Cut Pro XML reference](https://developer.apple.com/library/archive/documentation/AppleApplications/Reference/FinalCutPro_XML/)

## Exchange a track with Final Cut Pro XML

In the Projects workspace, select a track and open **Final Cut Pro XML**.
Prepare the visible range and copy both the document and media bindings. The
CLI uses `timeline export-fcpxml` and `timeline import-fcpxml` with the same
arguments as OTIO. MCP uses `interchange.fcpxml.export` and
`interchange.fcpxml.import`.

V1.10 export writes a single primary story of registered-media cuts and gaps.
Import accepts that subset in versions 1.8–1.14, including projects in an event.
It reads exact rational seconds and honors the sequence timecode origin, media
start offsets, and leading and trailing gaps. Pick one audio or video component
per clip. The destination grid and the entire empty placement range are checked
before any edit. The URL in each original-media reference requires an explicit
registered binding and is never opened. Relink exported placeholder URLs in
the receiving editor. Each document admits up to 63 cuts and 96 KiB.
[Apple FCPXML documentation](https://developer.apple.com/documentation/professional-video-applications/fcpxml-reference)

## Exchange linked AAF and OMF 2 tracks

Choose **AAF** or **OMF 2** on the selected track in Projects. Set the
timeline range, choose **Prepare track export**, then use **Save AAF…** or
**Save OMF 2…** to save the verified binary file from the desktop or browser.
Use **Copy media bindings** to keep the linked-source JSON with the file.
**Copy Base64 document** is available for pasting the export into an import
panel.

```text
numera-wiz timeline export-aaf --project PROJECT --revision REVISION --sequence SEQUENCE --track TRACK --start 0 --end 1 --out cuts.aaf
numera-wiz timeline import-aaf --project PROJECT --expected-revision REVISION --sequence SEQUENCE --track TRACK --start 2 --file cuts.aaf --sources sources.json --replay-scope SCOPE --idempotency-key import-cuts
```

Use `export-omf` and `import-omf` for OMF 2. Save the returned `sources` array
as a separate UTF-8 JSON file. MCP uses `interchange.aaf.export`,
`interchange.aaf.import`, `interchange.omf.export` and
`interchange.omf.import` with `document_base64` for the binary document.
The SHA-256 covers the decoded file bytes and `--out` saves only after verifying
the digest.

The linked subset preserves one track of unit-rate cuts and gaps, with up to
63 registered cuts. AAF accepts constant-rate picture or integer PCM WAVE/AIFF
audio. OMF 2 accepts audio with matching source and timeline sample rates.
Linked audio export uses mono or stereo and preserves sample positions.
Select a range aligned to the sequence's picture grid for the timecode track.
Export writes portable basenames for relinking. Import treats locators as
registered media binding keys and opens only the authorized registered source
verified by its digest. Embedded essence, effects, transitions and nested
compositions are outside the supported subset. Import accepts up to 512 KiB and
export produces up to 160 KiB to fit the command result envelope.

## Export an Avid clip log

In the media workspace, select a source and open **Avid Log Exchange**. Set
**Log FPS** and choose **Prepare ALE**. **Save ALE** opens the file picker and
**Copy ALE** copies the same verified text. For several registered sources in
one file, supply their IDs to `interchange.ale.export` in **Commands** or
repeat `--asset` on the CLI. The CLI's `--out` verifies the digest and writes
to a new path.

```text
numera-wiz interchange export-ale --asset FIRST --asset SECOND --frame-rate 25 --out selected.ale
```

MCP uses `interchange.ale.export` with `asset_ids` and optional `frame_rate`.
The log uses UTF-8, tab-separated fields and CRLF. Each row describes picture
and audio channels, its Start and exclusive End, source filename and known
tape, scene, take and comment metadata. Pick the log FPS that matches the
source's non-drop timecode. Sources without timecode start at zero and end
at the first log frame that covers their full registered duration. Select
up to 64 assets with a common audio sample rate. The supported rates are
22.05, 24, 44.1 and 48 kHz. Source filenames support manual relinking without
exposing absolute paths. [Avid log specification, Appendix D](https://resources.avid.com/SupportFiles/attach/XpressSupplement_v5_0.pdf)

## Review the mixed audio peak

Open **Mix peak review** alongside the timeline preview tools. Set a program
range of up to two seconds on a 48 kHz stereo sequence and choose a target
between −48 and −1 dBFS. The review measures the overlapping original PCM
sources and the committed track and clip gains. It proposes a linear gain and
measures the adjusted mix again after output quantization. A silent range
has no proposed gain. The review leaves the project unchanged.

```text
numera-wiz timeline mix-peak-review --project PROJECT --sequence SEQUENCE --revision REVISION --start 0 --end 1 --target-centidbfs -602
```

The same query is available through MCP as `audio.mix_peak_normalize.plan`,
with `sequence_id`, `revision`, exact `range`, and `target_centidbfs`.
The scope admits up to two registered 48 kHz stereo PCM s16le originals.

## Audio track gain

Select an audio track and open **Track gain**. Set the gain in hundredths of a
decibel. For example, `-600` is −6.00 dB and `0` restores unity. The committed
value affects all clips on the track before overlapping audio is mixed for
export. Undo restores the original gain.

```text
numera-wiz tracks set-gain TRACK --centidb -600 --project PROJECT --expected-revision REVISION --replay-scope SCOPE --idempotency-key attenuate-track
```

MCP uses `mixer.set_track_gain` with `track_id` and `gain_centidb`, from −9,600
to +2,400. The track page includes the gain for tracks with an adjustment.
Current mixed exports use the FFmpeg `volume` filter for an adjusted track.
The track record carries a codec version that requires gain support from the reader.

## Audio clip gain

Select one or more audio clips on the timeline. Open **Clip gain** in the clip
inspector, choose **Set** or **Adjust**, and enter a value in hundredths of a
decibel. Set replaces each selected level. Adjust adds the entered value to
each clip's current level. For example, `-600` lowers the gain by 6.00 dB in
Adjust mode. Set to `0` to restore unity.

```text
numera-wiz clips gain --clip CLIP --mode adjust --centidb -600 --project PROJECT --expected-revision REVISION --replay-scope SCOPE --idempotency-key lower-clips
```

Repeat `--clip` to target more clips. Both MCP transports use
`audio.gain.update` with `clip_ids`, `mode` and `value_centidb` in the normal
project write request. A scoped profile needs permission for this command and
edit access to the project. The entity projection reports nonzero
`gain_centidb`. The absence of this field means unity.

New default browser profiles include `audio.gain.update`. For an existing
browser profile, use the owner-only [profile update procedure](CLI.md#authority-and-errors)
with `--name browser` and the inspected revision. Add `audio.gain.update` to
`allowed_command_ids` and carry over every other field and grant, including
`client_sessions`, in the replacement profile.

Every resulting clip level must fall between −96.00 dB and +24.00 dB.
The selection is applied as one undoable edit. Linked picture clips keep
their timing and contents. Program playback and mixed export add each
clip's gain to its track gain before mixing.

## Clip picture effects

Add an inversion to an enabled video clip with `effects.add`. Use
`effects.update` with the returned `created.effect_id` to change the settings.
Set `index` on an update to move the effect to a zero-based position in the stack.
Use `effects.remove` with `clip_id` and `effect_id` to delete one. Undo and redo
restore the complete stack, including its ordering and keys. A split gives each
half the same source-clock settings. Joining the halves requires matching stacks.

Use the canonical request below with
`numera-wiz --data-dir DATA request --file invert.json` or open
**Commands** in the desktop or browser workspace and select `effects.add`.
[Channel arithmetic](MCP.md#channel-arithmetic) has typed CLI and MCP examples.
The [RGB Curves guide](CURVES.md) covers color and generated Alpha in the
shared Inspector, CLI and MCP.
For the request below, use your clip UUID, project revision, and replay scope.

To edit directly, select a clip on a video track and open **Picture effects**
at the bottom of **Selected detail**. Add an effect, then select it to edit its
parameters, bypass, or hold keys. Enter
source-clock times as a numerator and denominator, then choose **Apply effect
settings**. The stack's move and remove buttons apply immediately and appear
in the project's undo history.

```json
{
  "api_version": 1,
  "request_id": "invert-clip-1",
  "command": {"id": "effects.add", "version": 1},
  "project": {"id": "<project-uuid>", "expected_revision": "5"},
  "replay_scope": "<retained-scope>",
  "idempotency_key": "invert-clip-1",
  "params": {
    "clip_id": "<clip-uuid>",
    "effect": {
      "capability_id": "nw.video.color.invert_channels",
      "channels": "red",
      "mix_basis_points": 10000,
      "bypass": false,
      "enable_keys": [
        {"id": "e59ca8aa-c571-439b-aa0d-79a0c64001e2", "source_time": {"num": "0", "den": "1"}, "enabled": false},
        {"id": "77b0bd6a-f7e3-4b3b-9b9c-4fb69262808e", "source_time": {"num": "1", "den": "2"}, "enabled": true}
      ]
    }
  }
}
```

This profile inverts `rgb`, `red`, `green`, or `blue` in normalized opaque
8-bit picture. `mix_basis_points` ranges from 0 to 10000. An effect may be
bypassed, and an empty key list applies the effect throughout the clip. Up to 16
keys per effect hold their value on the exact source clock. The first and last
keys extend to the ends of the source. A clip admits up to four effects.

For brightness and contrast, set `capability_id` to
`nw.video.color.brightness_contrast` and `signal_domain` to `rgb8`. Replace
`channels` and `mix_basis_points` with `brightness_steps` and
`contrast_basis_points`. Brightness adds −255 to +255 code steps after
contrast scales each channel about 127.5. Contrast ranges from 0 to 40000,
with 10000 preserving the difference from the midpoint. Each step rounds
half up and clamps to the 8-bit range. Effects apply in the displayed order,
so changing the order can change the picture. The reference contracts are
[FilmCraft Brightness & Contrast](https://github.com/storytold/filmcraft/blob/d643a886650bfbf16f24762274054575aa1e8f20/crates/project/src/effect.rs#L344)
and [EffectCraft Brightness & Contrast](https://github.com/storytold/effectcraft/blob/9db7f3b21700fd821f215782ed1c82afe077880f/crates/effects/src/color_fx.rs#L907).

**Add horizontal flip** reflects the picture left to right. **Add vertical
flip** reflects it top to bottom. Both keep the same frame size and timing.
In a canonical request use `nw.video.geometry.flip_horizontal` or
`nw.video.geometry.flip_vertical` as the `capability_id`, with `bypass` and
optional `enable_keys`. [FilmCraft flip definitions](https://github.com/storytold/filmcraft/blob/d643a886650bfbf16f24762274054575aa1e8f20/crates/project/src/effect.rs#L605-L606)

Timeline frame observation, program playback, and mixed export use the same
channel calculation. Choose mixed media export to retain the picture result.
Cut-only interchange and the original finite render contract reject a selected
picture effect they cannot carry.
The channel models were reviewed in [FilmCraft](https://github.com/storytold/filmcraft/blob/d643a886650bfbf16f24762274054575aa1e8f20/crates/project/src/effect.rs#L511),
[EffectCraft](https://github.com/storytold/effectcraft/blob/9db7f3b21700fd821f215782ed1c82afe077880f/crates/effects/src/channel.rs#L666),
and the [FFmpeg LUT implementation](https://github.com/FFmpeg/FFmpeg/blob/n9.0.2/libavfilter/vf_lut.c).

### Black and white

Open **Picture effects** and choose **Add black & white (sRGB)**. The effect
interprets the current 8-bit RGB codes as sRGB. It decodes the sRGB transfer,
computes Rec.709 luminance in linear RGB, and encodes that luminance back to
sRGB for all three channels. It preserves alpha and rounds the result to
the nearest code. Apply it to sRGB material or to a picture already converted
to sRGB. Source-clock hold keys and bypass work as for other picture effects.

```text
numera-wiz clips add-monochrome --project PROJECT --expected-revision REVISION --clip CLIP --replay-scope SCOPE --idempotency-key monochrome-1
```

In the canonical request, use `nw.video.color.monochrome` with
`method: "luminance_matrix"` and `signal_domain: "srgb8"`. The filter
uses the luminance-matrix variant from the pinned FilmCraft operator.
[FilmCraft Black & White](https://github.com/storytold/filmcraft/blob/d643a886650bfbf16f24762274054575aa1e8f20/crates/render/src/gpufx.rs#L207)

### Luma range (Extract)

Choose **Add luma range** in **Picture effects**, then select the new effect
to edit its cutoffs. Low and high are sRGB luma codes from 0 to 255. With
softness at zero, pixels strictly between the cutoffs become white. Pixels
at either cutoff or outside the interval become black. Increase softness to
feather both edges. **Invert mask** reverses the grayscale selection. The
effect preserves alpha and uses the existing source-clock hold keys and bypass.

```text
numera-wiz clips add-luma-range --project PROJECT --expected-revision REVISION --clip CLIP --low-luma 90 --high-luma 160 --softness-basis-points 5000 --replay-scope SCOPE --idempotency-key extract-1
```

Use `nw.video.color.luma_range_visualizer` with `signal_domain: "srgb8"`
in `effects.add` or `effects.update`. The `settings` object accepts
`low_luma`, `high_luma`, `softness_basis_points` from 0 to 10000, and
`invert`. The effect uses the project's admitted sRGB8 picture route.
[Pinned FilmCraft Extract](https://github.com/storytold/filmcraft/blob/d643a886650bfbf16f24762274054575aa1e8f20/crates/render/src/gpufx.rs#L736-L749)

### Posterize

Open **Picture effects**, choose **Add posterize**, and set **Levels per RGB
channel**. Choose 2 to 255 levels. Each display RGB code rounds to the
nearest of the levels and back to the nearest 8-bit code. Alpha, frame
timing, and sound are preserved. Stack order, bypass, and source-clock hold
keys work as for other picture effects.

```text
numera-wiz clips add-posterize --project PROJECT --expected-revision REVISION --clip CLIP --levels 7 --replay-scope SCOPE --idempotency-key posterize-1
```

In the canonical request, use `nw.video.color.posterize`, set
`signal_domain` to `rgb8`, and supply an integer `levels`. The CLI and
Inspector default to seven levels. [Pinned FilmCraft Posterize operator](https://github.com/storytold/filmcraft/blob/d643a886650bfbf16f24762274054575aa1e8f20/crates/render/src/gpufx.rs#L216)

### Gamma correction

Open **Picture effects**, choose **Add gamma**, and set the exponent in
tenths. The exponent ranges from 0.1 to 2.8. The effect raises each
normalized display RGB code to that exponent and rounds to the nearest
8-bit code. Values below 1.0 brighten midtones. Values above 1.0 darken
them. The default 1.0 keeps the picture unchanged. Alpha, frame timing,
and sound are preserved. Source-clock hold keys and bypass work as for
other picture effects.

```text
numera-wiz clips add-gamma --project PROJECT --expected-revision REVISION --clip CLIP --exponent-tenths 20 --replay-scope SCOPE --idempotency-key gamma-1
```

In the canonical request, use `nw.video.color.gamma`, set `signal_domain`
to `rgb8`, and supply an integer `exponent_tenths`. The example sets a
power of 2.0. [Pinned FilmCraft Gamma Correction operator](https://github.com/storytold/filmcraft/blob/d643a886650bfbf16f24762274054575aa1e8f20/crates/render/src/gpufx.rs#L728)

### Levels

Open **Picture effects** and choose **Add levels**. Set input black and white
to clip each display RGB channel at the chosen codes. Set output black and
white to map the clipped signal into a new range. Crossing the output
handles reverses that range. Equal or crossed input handles place the
transition just above the input black code. Codes range from 0 to 255.

The midpoint power is 100 divided by the gamma control, which ranges from
10 to 1000. At 100 the change between the endpoints is linear. The default
full input and output ranges preserve the original picture. Alpha and
sound are preserved. Source-clock hold keys and bypass work as usual.

```text
numera-wiz clips add-levels --project PROJECT --expected-revision REVISION --clip CLIP --input-black 20 --input-white 200 --output-black 12 --output-white 230 --gamma-hundredths 200 --replay-scope SCOPE --idempotency-key levels-1
```

In the canonical request, use `nw.video.color.levels`, set `signal_domain`
to `rgb8`, and supply the four endpoint codes and `gamma_hundredths` in
`settings`. [Pinned FilmCraft Levels operator](https://github.com/storytold/filmcraft/blob/d643a886650bfbf16f24762274054575aa1e8f20/crates/render/src/gpufx.rs#L732)

### Two-color tint

Open **Picture effects** and choose **Add tint (sRGB)**. Choose the colors
for black and white, then set the amount. The effect computes Rec.709
luminance in linear RGB, encodes it to sRGB, and uses it to interpolate
between the two colors. It mixes the result with the original picture in
sRGB and rounds after the mix. Zero keeps the original
picture and 10,000 applies the full tint. The default endpoints are black
and white. Apply this control to sRGB material. Alpha, frame timing, and
sound are preserved. Source-clock hold keys and bypass work as usual.

```text
numera-wiz clips add-tint --project PROJECT --expected-revision REVISION --clip CLIP --black-rgb 102040 --white-rgb E0C0A0 --amount-basis-points 2500 --replay-scope SCOPE --idempotency-key tint-1
```

In the canonical request, use `nw.video.color.two_color_tint` with
`black_rgb`, `white_rgb`, and `amount_basis_points` in `settings`.
Each endpoint is an array of three integer sRGB codes in red, green, blue
order. [Pinned FilmCraft Tint operator](https://github.com/storytold/filmcraft/blob/d643a886650bfbf16f24762274054575aa1e8f20/crates/render/src/gpufx.rs#L658)

### Channel Mix

Open **Picture effects** and choose **Add channel mix**. Each output row
has weights for the input red, green, and blue channels, followed by an
offset. All four values are in basis points. A weight of 10,000 uses the
input channel at full scale, and an offset of 10,000 adds one full-scale
code range. Each value accepts −20,000 through 20,000. The sum clips to the
8-bit output range and rounds to the nearest code. The default matrix
passes the original picture through.

Use **Use red row for all channels** for a monochrome mix. The green and
blue rows stay saved for later edits. Alpha, frame timing, and sound are
preserved. Source-clock hold keys and bypass work as usual.

```text
numera-wiz clips add-channel-mix --project PROJECT --expected-revision REVISION --clip CLIP --red 5000,3500,1500,1250 --green=-10000,10000,0,-500 --blue 0,0,20000,-2500 --replay-scope SCOPE --idempotency-key channel-mix-1
```

In the canonical request, use `nw.video.color.channel_matrix`, set
`signal_domain` to `rgb8`, and supply the `red`, `green`, and `blue` rows
and `monochrome` in `settings`. [Pinned FilmCraft Channel Mix operator](https://github.com/storytold/filmcraft/blob/d643a886650bfbf16f24762274054575aa1e8f20/crates/render/src/gpufx.rs#L845)

### Position and right-angle rotation

Open **Picture effects** and choose **Add position and rotation**. Rotate
the current picture around its center by 90° in either direction or by
180°. Horizontal and vertical position move the rotated picture along the
canvas axes. A position of 1250 basis points moves it 12.5% of that axis.
The offset rounds to a whole pixel, with half-pixel ties away from zero.
Positive values move right or down.

The canvas size stays fixed. A quarter turn on a rectangular canvas clips
pixels outside its bounds and fills exposed space with opaque black. Use
source-clock hold keys to enable or disable the transform.

```text
numera-wiz clips add-transform --project PROJECT --expected-revision REVISION --clip CLIP --rotation clockwise-90 --vertical-basis-points -1250 --replay-scope SCOPE --idempotency-key rotate-1
```

In the canonical request, use `nw.video.geometry.transform` with
`placement.rotation`, `placement.horizontal_basis_points`, and
`placement.vertical_basis_points`. The angles are `none`, `clockwise_90`,
`counterclockwise_90`, and `half_turn`. Set `bypass` and optional
`enable_keys` as for other clip effects. [Pinned FilmCraft transform definition](https://github.com/storytold/filmcraft/blob/d643a886650bfbf16f24762274054575aa1e8f20/crates/project/src/effect.rs#L609)

### Crop with a black matte

Open **Picture effects** on the video clip and choose **Add crop**. Select
the new effect and enter the left, top, right, and bottom margins. A margin
of 2500 basis points masks 25% of that dimension. Opposite margins must
total less than 10,000. Each margin rounds down to the nearest pixel in the
preview or export raster. The selected rectangle stays in place and the
edges become opaque black. Use hold keys to enable or disable the crop at
exact source times.

```text
numera-wiz clips add-crop --project PROJECT --expected-revision REVISION --clip CLIP --left-basis-points 2500 --top-basis-points 1250 --replay-scope SCOPE --idempotency-key crop-1
```

In the canonical request, use `nw.video.mask.crop` with `margins`, `bypass`,
and optional `enable_keys` in the same effects stack. This profile retains
the canvas and uses a hard matte edge. [Pinned FilmCraft crop definition](https://github.com/storytold/filmcraft/blob/d643a886650bfbf16f24762274054575aa1e8f20/crates/project/src/effect.rs#L593)

## Dip to black

Select the outgoing clip of a cut with both clips visible. Open **Picture
transitions**, set **Frames per side**, and choose **Dip to black with next
clip**. Use **Remove dip to black** on either clip to remove the complete
transition. Undo and redo apply to the pair.

This transition uses adjacent opaque video clips on one enabled track. The
outgoing picture fades from full strength to black at the cut. The incoming
picture starts at black and fades to full strength. Each side uses 1–120
frames at the sequence frame rate. The incoming clip needs a frame beyond
the fade for the full-strength endpoint. The original source frames stay on
their exact source clocks when you seek or export a shorter range. The
transition uses the clips' existing picture and preserves audio timing.
Remove the dip before changing either clip's position or source interval.

```text
numera-wiz timeline add-dip-to-black --project PROJECT --expected-revision REVISION --outgoing-clip OUT --incoming-clip IN --frames-per-side 2 --replay-scope SCOPE --idempotency-key dip-1
numera-wiz timeline remove-dip-to-black --project PROJECT --expected-revision REVISION --clip CLIP --transition TRANSITION --replay-scope SCOPE --idempotency-key remove-dip-1
```

The canonical commands are `transitions.add_dip_to_black` and
`transitions.remove_dip_to_black`. The add command returns
`created.transition_id`. [Pinned FilmCraft transition definition](https://github.com/storytold/filmcraft/blob/d643a886650bfbf16f24762274054575aa1e8f20/crates/project/src/vtransition.rs#L146)

## Blur a clip

In the clip Inspector, open **Picture effects** and choose **Add box blur**.
Set **Blur strength** to Light, Medium or Heavy. These perform one box pass
with a radius of 2, 5 or 10 pixels on each display RGB channel and retain alpha.
Each canvas axis needs at least twice the selected radius. The monitor uses
its preview raster. A sequence PNG and the sequence export use the same
sequence raster.

```text
numera-wiz clips add-box-blur --project PROJECT --expected-revision REVISION --clip CLIP --strength medium --replay-scope SCOPE --idempotency-key blur-1
```

The canonical `effects.add` request uses capability `nw.video.blur.box` and
`signal_domain: "rgb8"`. Bypass, effect order and source-clock hold keys use the
same controls as other clip effects.

## Export a sequence frame

Set the exact time under **Timeline frame**. Choose **Prepare frame export**,
then **Save frame PNG**. The exporter uses the original-media picture graph
and writes the PNG at the sequence width and height. Anamorphic originals fit
the square-pixel sequence canvas using their display aspect before clip
effects. The same geometry applies to the lossless sequence export. The monitor's smaller
preview raster is independent. A frame in a gap renders as opaque black.

```text
numera-wiz timeline export-frame --project PROJECT --sequence SEQUENCE --revision REVISION --at 1/25 --out /absolute/path/frame.png
```

The canonical operation is `media.frame.export`. The response records the
sequence revision, selected time, source identity, dimensions, and PNG hash.
Use it to save a still or a poster image from the edited sequence. This
profile delivers an inline PNG up to 96 KiB and retains up to four admitted
originals for the captured frame.
Registered clips use the visible span's output cadence before the selected
frame is taken. This preserves duplicate pictures when the sequence runs
faster than the original. The registered clip's cadence context is bounded
to 600 seconds. The source metadata records the mapped original clock
position, which can fall between physical source frames.

## Export two edited ranges as a GIF

In **Timeline frame**, open **Export two timeline ranges as GIF**. Enter the
start and exclusive end of each range as exact times. The ranges must be
ordered and separated. Choose a width and frame rate. **Boomerang** appends the
selected interior frames in reverse order and needs at least three selected
frames. A selection of A B C D plays as A B C D C B for each cycle. Choose
**Additional repeats** from zero to eight to store that many more complete
cycles. **Loop forever** lets the viewer replay the resulting GIF. Choose
**Prepare timeline GIF** and **Save GIF**.

The GIF uses the committed timeline picture, including its enabled clip effects.
The palette analyzes all output frames. The excluded interval never enters
either palette analysis or GIF encoding. The receipt binds the captured revision,
settings, picture and palette digests, and the final verified GIF.

This inline profile admits a bounding interval up to eight seconds and a total
retained duration up to four seconds. Each range must span a whole number of
frames at the chosen GIF rate. Width and height must fit within 320 pixels on
each axis, with a minimum requested width of 16. The output must fit within
100 stored frames and 96 KiB. Supported rates are 1, 2, 4, 5, 10, 20 and 25 fps.

## Signal scopes

Use **Signal scopes** under **Timeline frame** to render the luma histogram,
luma waveform, RGB parade, or chroma vectorscope for the selected exact frame.
The scopes read the picture after enabled clip effects, including matte or
gap pixels. The luma and chroma scopes analyze the displayed 8-bit picture
after conversion to limited-range BT.709. The RGB parade plots full-range
RGB code values in three panels ordered red, green, and blue. The waveform
plots luma codes by image column, and the vectorscope plots Cb horizontally
and Cr vertically in a reduced preview raster.

```text
numera-wiz --data-dir DATA previews scope --project PROJECT --sequence SEQUENCE --revision REVISION --at 1/25 --kind waveform --out /absolute/path/scope.pam
```

The same command is available through the shared registry as
`analysis.scopes.request`. Its result records the project, revision, interval,
source identity, filter graph, component, and input/output hashes. The CLI
and Commands workspace can save the verified RGBA scope as a lossless PAM
image. Accepted CLI kinds are `histogram`, `waveform`, `rgb-parade`, and
`vectorscope`.

Use **Signal statistics** to read the minimum, 10th percentile, mean, 90th
percentile, and maximum code values for Y, Cb, and Cr in the same captured
frame. The displayed picture is converted to 8-bit limited-range BT.709
before FFmpeg measures it.

```text
numera-wiz --data-dir DATA previews signal-statistics --project PROJECT --sequence SEQUENCE --revision REVISION --at 1/25
```

The CLI and MCP return these measurements and their frame provenance through
`analysis.scopes.statistics`.

## Native timeline playback

Open **Timeline frame**, set the exact sequence time, then choose **Play
timeline window**. The native owner sends decoded RGBA and optional stereo
48 kHz PCM on separate local streams. When **Sound** is selected, the display
follows the output device's predicted playout timestamp. Turn off Sound for
picture playback on the monotonic display clock.

The selected window runs for up to two seconds. The owner needs an audio
device that supports stereo output at 48 kHz when Sound is selected.
**Stop playback**, a new frame inspection or a project edit closes the active
view. Native OS audio playback still needs hosted device qualification.

## Browser timeline playback

Open **Timeline frame** in the browser workspace, set **Sequence time (seconds)**
and choose **Prepare timeline playback**. The browser presents a play control
once the selected window is ready. The start and exclusive endpoint share the
sequence's frame and sample grids. The window runs for up to two seconds.

The owner composes enabled tracks with the same graph used by mixed export.
Playback uses 320 × 180 limited-range BT.709 AVC and stereo 48 kHz AAC when the
browser supports that MediaSource profile. The original material and export
settings stay attached to the project. This short-window route accepts up to
four registered originals, a 1920 × 1080 sequence and 60 frames per second.
For a longer selection, use [Play a continuous range](#play-a-continuous-range).
Native audio playback still requires device qualification.

The typed CLI returns the browser playback manifest.

```text
numera-wiz timeline preview-segment --project PROJECT --revision REVISION --sequence SEQUENCE --start 0 --end 2
```

MCP exposes `previews.program_segment` with the project context, exact range
and revision. The same principal fetches the short-lived bytes from
`/api/v1/previews/{segment_id}/mp4` with its HTTP bearer. The owner checks
project revision and source authority again at delivery. An existing access
profile needs an explicit grant for the new command.

## Inspect a source before placement

Open **Place source**, choose **Registered media**, then select **Inspect
source** for the asset. Open **Source frame preview** to decode a frame before
setting the source in/out and placement time. This uses the same registered
source and `media.preview_frame` request as the CLI and the cleanup workspace.

## Detect and apply scene changes

Select a registered video clip. In **Selected detail**, open **Scene changes in
source clip** and enter the original stream's start and exclusive end as exact
seconds. Select **Preview scene candidates** to see the detected source ticks
and scores. Check the boundaries you want to use.

- **Cut selected scenes** splits the selected clip and its linked clips.
- **Mark selected scenes** adds sequence markers at the matching program times.
- **Create scene subclips** saves reusable source ranges in the root bin.
  Choose a video track and set the program time, then use **Place at program
  time** on the subclip row.

The owner repeats the scan on the original file and checks its identity and the
current project revision. Boundaries must fall inside the clip and on the exact
sequence grid. All selected edits commit together and can be undone together.
The same options are available from the CLI. [Scene commands](CLI.md#inspect-scene-changes)

## Export an exact timeline range

Set **Visible sequence range** with an exact start and exclusive end, then
open **Export timeline range**. Choose **Mixed picture and sound** for
`timeline.render_mixed` or **Solid color with silence** for `timeline.render`.
Both modes produce Matroska with FFV1 and PCM. Review the range and plan, queue
the reviewed export, and save the verified result from its job.

The typed CLI uses `timeline render --start NUM/DEN --end NUM/DEN`. Add
`--mixed` for the mixed mode. Equivalent settings produce the same reviewed
media contract through the GUI and CLI.

## Sequence captions and SubRip sidecars

Select a sequence, then open **SubRip captions** in the project panel and
choose **Load sequence captions**. Set the language and choose **Open SubRip
file**, paste text, or edit cue numbers, times and text directly. Choose
**Apply caption edits** to commit one undoable change. An empty document clears
the current cues. Reload the committed sequence captions to use **Save
committed sidecar**.

Open **Edit committed cues** on the loaded captions and choose a cue.
**Split and keep text on both cues** creates two cues with the original text
and a shared boundary at the chosen interior millisecond. **Set cue times**
changes the start and end while preserving the original text. Both actions
create undoable project edits. Reload after editing to see the new one-based
cue numbers. Changing start times can reorder cues. Overlapping cues retain
their exact intervals.

Open **Merge consecutive cues** and choose the last cue. The merge keeps every
cue's text in order, joined by a newline or a space. The result begins at the
first cue's start and ends at the last cue's end. Choose **Show merged text
during gaps** to keep it visible across gaps. Overlapping cues cannot merge.
Undo restores the original individual cues, including their text and times.

To delete individual cues, open **Move or remove cues**, select them by number and
time, then choose **Remove selected cues**. Cues can be anywhere in the
sidecar. The remaining text and times are preserved. Undo restores every
selected cue in one edit.

To move the selection within the same track, enter a positive or negative
**Time offset**, then choose **Move selected cues**. Every selected cue shifts
by that amount. The edit requires every resulting interval to fit the
SubRip clock.

Use **Add cue** for a plain-text cue with explicit start and end times in
milliseconds. This also works on an empty saved track. It uses the committed
language and keeps existing cues in start-time order.

Use UTF-8 files up to 12 KiB with up to 128 cues in start-time order. Cue times
have exact milliseconds in `HH:MM:SS,mmm` format. Export preserves cue text and
times, normalizes line endings to LF, and renumbers cues in order. Language
is stored with the sequence and returned in JSON. SubRip files carry cue text
and timing.

To export the same committed cues as WebVTT, load the sequence captions,
choose **Prepare WebVTT**, then choose **Save WebVTT**. The sidecar keeps
millisecond timing and multiline UTF-8 text. Markup characters are exported
as literal text. WebVTT is available for export. Caption import and editing
use SubRip. The owner can add `captions.export_vtt` to an existing browser or
agent profile with the [profile update procedure](CLI.md#authority-and-errors).

```text
numera-wiz timeline update-captions --project PROJECT --expected-revision REVISION --sequence SEQUENCE --language fa-IR --file input.srt --replay-scope SCOPE --idempotency-key captions-update
numera-wiz timeline export-captions --project PROJECT --revision ACCEPTED --sequence SEQUENCE --out captions.srt
numera-wiz timeline export-captions --project PROJECT --revision ACCEPTED --sequence SEQUENCE --format vtt --out captions.vtt
numera-wiz timeline split-caption --project PROJECT --expected-revision REVISION --sequence SEQUENCE --cue-number 1 --cue-start-ms 125 --cue-end-ms 625 --at-ms 375 --text-split-policy duplicate --replay-scope SCOPE --idempotency-key cue-split
numera-wiz timeline retime-caption --project PROJECT --expected-revision REVISION --sequence SEQUENCE --cue-number 2 --cue-start-ms 375 --cue-end-ms 625 --start-ms 900 --end-ms 1375 --replay-scope SCOPE --idempotency-key cue-retime
numera-wiz timeline merge-captions --project PROJECT --expected-revision REVISION --sequence SEQUENCE --cue 1:125:375 --cue 2:375:625 --join-text-policy newline --gap-policy require_contiguous --replay-scope SCOPE --idempotency-key cue-merge
numera-wiz timeline remove-captions --project PROJECT --expected-revision REVISION --sequence SEQUENCE --cue 1:125:375 --cue 3:750:1500 --replay-scope SCOPE --idempotency-key cue-remove
numera-wiz timeline add-caption --project PROJECT --expected-revision REVISION --sequence SEQUENCE --start-ms 625 --end-ms 750 --text "Next line" --replay-scope SCOPE --idempotency-key cue-add
numera-wiz timeline move-captions --project PROJECT --expected-revision REVISION --sequence SEQUENCE --cue 1:125:375 --cue 3:750:1500 --delta-ms -100 --replay-scope SCOPE --idempotency-key cue-move
```

MCP clients use `captions.export_vtt` with the project context and the captured
`sequence_id` and `revision`. The result includes the UTF-8 document and its
SHA-256. The format is explicit in the command ID.

Use cue numbers and original intervals from the sidecar at the expected
revision. MCP uses `captions.update_srt`, `captions.export_srt`,
`captions.split`, `captions.update`, `captions.merge`, `captions.remove` and
`captions.add` and `captions.move` with the same captured revision and caption data.

### Embed selectable captions in Matroska

Choose **Mixed with SubRip captions** in **Export timeline range**, review
the cue count and language code, then queue the reviewed export. This
mode uses the mixed-media generation and includes one selectable SubRip
track alongside FFV1 picture and PCM sound. It clips cues at the range
boundaries and starts their output clock at zero. Choose whole
millisecond boundaries with at least one overlapping saved cue. If two
identical cues would share the same output interval, the review asks you
to resolve the duplicate.

```text
numera-wiz timeline render --mixed --mux-captions --project PROJECT --revision ACCEPTED --sequence SEQUENCE --start 0 --end 2
```

In MCP, set `output.captions` to `"subrip"` on `timeline.render_mixed` and
submit the reviewed plan. The review retains the full saved language
tag. The Matroska track uses its ISO 639-2 code for Arabic, Chinese,
English, French, German, Italian, Japanese, Korean, Persian, Portuguese,
Russian, Spanish, Turkish, or undetermined. Regional and script
subtags remain in the project and review. For example, `fa-IR` becomes
`per` in the Matroska track. This mode preserves SubRip text and exact
timings as selectable cues. Cleanup also offers a separate burn-in
workflow for a standalone subtitle source.

## Timeline markers

Select a sequence and open **Timeline markers** in Projects to add or remove
an annotation. A marker has a name, color, position and length. A zero length
marks one point. Position and the end of a region must lie on the sequence
frame grid. Markers stay at their sequence positions when unrelated clips
move. Undo and Redo restore the marker and its original identity.

Choose **Cue** as the marker kind to store a timed cue, such as a dialogue
handoff. The name, color and optional comment belong to the project marker.

Use `numera-wiz markers place` with `--project`, `--sequence`,
`--expected-revision`, `--name`, `--at` and the retained mutation identity.
`--length` defaults to zero and `--color` defaults to blue. `markers remove`
takes the owning sequence and exact marker ID. The `marker_page` projection of
`sequences.inspect` lists markers in frame order, then by ID. The CLI and MCP
use the same project authority and replay rules.

**Load markers** opens a separate page even when the selected clip fills the
main project view. In the CLI, use `sequences inspect --projection marker_page
--marker-snapshot` with the project, sequence and exact revision. In MCP, pass
`marker_snapshot: true` and the revision to `sequences.inspect`. For the next
page, repeat the query with its returned cursor. If the project changed before
the first page opened, refresh to its current revision and try again.

Pass `--kind cue` and an optional `--comment` to place a cue from the CLI, or
send `kind: "cue"` and `comment` to `markers.place` from MCP. Marker updates
preserve the kind when the request omits it. The sequence read reports cues
as `marker_kind: "cue"`.

Select a registered WAVE audio clip and choose **Read WAVE cues in selected
clip**. The CLI equivalent is
`numera-wiz markers wave-projection --project ID --clip ID --revision N`.
MCP exposes the same query as `markers.wave_projection`. Results retain the
original sample offset, region length and label, plus exact source and
sequence intervals. A point at the clip's exclusive out-point is omitted,
and a region that crosses the in-point or out-point is clipped to the selected
source span. The query requires project and source access and leaves the
project's frame-aligned markers unchanged.

### Export sequence markers as CSV

Open the sequence and expand **Export sequence markers as CSV**. Enter marker
IDs or leave the selection blank to include all markers. **Load marker IDs**
offers IDs from the current marker page. Choose **Prepare marker CSV**, then
**Save marker CSV…** to save the verified UTF-8 bytes.

```text
numera-wiz markers export --project PROJECT --sequence SEQUENCE \
  --revision REVISION --marker MARKER --out markers.csv
```

Repeat `--marker` to select several markers. Omit it for all sequence markers.
MCP and Commands expose `markers.export` with CSV bytes and their SHA-256.
One export includes up to 128 markers and 96 KiB. Rows follow start frame, then
marker ID. They retain exact rational times and rate, frame counts and
zero-origin, non-drop sequence labels at the nominal rate. The nominal rate
rounds a fractional sequence rate up to the nearest whole frame per second.

The sequence name, marker name and comment use a leading apostrophe to protect
formula-like spreadsheet input. Existing leading apostrophes also get an
escape. Remove one leading apostrophe in those text fields to recover the
original value.

## Sources, time and authorization

### Check registered original availability

Open **Source availability** in the project bin and select the source bindings
you want to check. The Inspector offers **Check original file** for the selected
clip's source. Each scan compares the held original's bytes with its frozen
registration. The scan records state for the captured project revision, so run
it again after changing files or project sources.

```text
numera-wiz assets scan-availability --project PROJECT --revision REVISION \
  --source SOURCE_BINDING_A --source SOURCE_BINDING_B
```

MCP and Commands expose `assets.availability.scan`. A result contains the
selected binding IDs and their states. **Missing** means the authorized,
retained parent exists and the registered file entry is absent. **Changed**
means verified identity differs. **Unavailable** covers insufficient source
access or a location that cannot be safely observed. Generated sources are
unsupported. Each scan admits up to 32 bindings and 512 MiB of held content.

### Recover a moved original

Register the relocated file in Cleanup or upload it through the browser
and register the managed copy. Select a timeline clip that uses the original
and open **Relink registered source**. Enter the new asset ID and review the
candidate. The owner checks its bytes, probe and physical stream against the
original source binding and lists the clips that share it.

**Apply reviewed relink** updates the binding in one revision. It keeps the
clip IDs and edits. A different file with the same name fails review. If the
project or candidate record changes, review again. Undo and Redo restore
the prior bindings. External files remain at their existing locations.

Use `assets relink-review --project ID --revision N --source BINDING
--candidate-asset ASSET` to save the reviewed JSON. Apply it with `assets
relink --review PATH --project ID --expected-revision N` and the retained
mutation identity. MCP exposes `assets.relink.review` and `assets.relink`.
This workflow uses a named, already registered exact candidate. [Pinned FilmCraft relink workflow](https://github.com/storytold/filmcraft/blob/d643a886650bfbf16f24762274054575aa1e8f20/crates/engine/src/relink.rs)

### Source timing

Times use exact integer fractions. Video positions must lie on the declared frame
grid and audio positions on the sample grid. Registered source spans may include
negative source PTS; timeline positions stay nonnegative. Current mappings are
forward unit-rate and reject collisions. Existing explicit/incoming/group links
expand together; a linked interior split must be interior to every member.

For registered media, replace `--rgba`/`--source-duration` with
`--asset ASSET --stream-index INDEX`. Use the physical original stream index,
including valid index `0`. Source Monitor marks use asset-relative seconds from
the earliest audio or picture start. For manual entry, choose **Source times
relative to asset start**, pass `--asset-relative` in the CLI, or supply
`source_clock: "asset_relative"` to `clips.place`. With the setting off, manual
entry uses the original presentation clock and accepts signed timestamps.
A placement on a verified nonzero source origin keeps its entered range and
records the range clock in its source binding. The clip details show that clock.
Preview and export translate the range to the same physical original frame or
audio sample. Slip and other source-window extensions check the declared stream
interval for each linked clip. If an older clip returns
`SOURCE_CLOCK_REVIEW_REQUIRED`, inspect the original timestamps and place the
source again using the intended clock. Existing project and history bytes stay
intact.
Registration and placement require the current asset
and native source rights. The binding captures asset ID, content/probe digests,
physical index and media kind; `extent_verification:"pending"` is not decoded
coverage proof. Project reads expose no copied native source path or full probe.
Move/lift/history operate on retained project facts; undo can restore a binding
whose external file is offline without granting access to its bytes. Both Link and
Unlink are topology-only edits over frozen admitted binding facts. They require
current command permission and Project Edit at acceptance, but do not open source
bytes, add a fresh Asset Read/path-grant check or establish current-byte validity
or decoded extent. Registered placement and media-consuming operations retain
their current source rights and held-source preflight requirements.

### Match a selected clip to its original frame

Select a registered picture clip and set the playhead to a picture position in
that clip. Under **Visible sequence range**, choose **Match selected clip frame**.
The Source preview opens the actual physical video stream at its observed frame
index. The timeline playhead stays in place.

```text
numera-wiz timeline match-frame --project PROJECT --sequence SEQUENCE --clip CLIP --revision REVISION --at 9/4
```

MCP uses `timeline.match_frame` with `sequence_id`, `clip_id`, `revision` and
exact `at` in `params`. Put the project ID in the project context. The result
records the original asset ID, source digest, stream index, decoded frame index,
time base and observed source PTS. The `duration` can be unknown. This is a
project and registered-source read without a durable receipt. Scoped profiles
need the new command grant and source read rights. Opening the source in the
editor also uses `assets.inspect` and `media.preview_frame`.

The selected sequence time must be inside the clip on its picture grid. The
admitted registered streams share a proven zero origin, and the clip maps
forward at unit rate. Gaps, disabled clips, generated clips, stills and unsupported
clock profiles have explicit errors. The exact source scan allows up to 45
seconds and 128 MiB of probe records. A point between observed frame starts
returns `FRAME_UNAVAILABLE`. The editor publishes the new source only after
its frame is decoded and checked.

## Find a source frame in the timeline

Select a picture track, open a registered video in the Source Monitor and
choose **Decode frame**. **Reverse Match Frame on selected track** selects the
clip at that frame and moves the playhead. Your Source Monitor In and Out marks
stay set. The query requires read access to both the project and the original.

```text
numera-wiz timeline reverse-match-frame --project PROJECT --revision REVISION \
  --sequence SEQUENCE --track TRACK --asset ASSET --source-sha256 SHA256 \
  --stream-index 0 --frame 2
```

Read the current digest with `assets inspect ASSET`. The CLI and MCP command
`timeline.reverse_match_frame` return the clip ID, original source timestamp and
exact timeline position at the requested revision. The frame number is a
zero-based decoded ordinal. The lookup scans the selected picture track up to
128 clip occurrences. It requires a verified zero source clock, a unit-rate
clip and a timeline position on the picture grid. Repeated occurrences on the
same track, unsupported clocks and frames outside every source span produce an
error. The clip Out point is exclusive.

### Inspect original source timecode

Select a timeline clip with a registered picture stream. In Selected detail,
choose **Inspect original timecode**. The report shows the original declared
start timecode and exact tagged rate for that physical stream. A container tag
can supply it when the original has one picture stream. Conflicting tags,
unsupported rates and invalid codes have separate results. Missing tags have no
timecode value.

```text
numera-wiz assets timecode --project PROJECT --revision REVISION --clip CLIP
```

MCP and Commands expose `assets.timecode.inspect`. The query checks project,
original asset and path grants. It reads registered metadata and returns the
source binding and recorded media digests, without reading source bytes. The
reported frame count measures the tagged timecode since midnight. It does not
establish a decoded frame clock or change clip timing, source interpretation or
file metadata.

### Set a project source timecode

Inspect the registered picture's original timecode, then open **Edit project
source timecode**. Enter a start label in `HH:MM:SS:FF` form, or give a frame
count since midnight. A semicolon marks a drop-frame timecode. For a numeric
entry, select **Drop-frame count**. An optional tape name is saved with the
project label. Save the edit, then inspect the source again to see the original
and project values side by side. **Restore original timecode** removes the
project interpretation and its tape name. Undo and Redo restore either version.

```text
numera-wiz assets update-timecode --project PROJECT --expected-revision REVISION \
  --source SOURCE_BINDING --asset ASSET --start 00:01:00:12 --rate 25/1 \
  --tape "Tape B" --replay-scope SCOPE --idempotency-key source-timecode
```

Use the source binding ID, asset ID and rate returned by `assets timecode`.
For a numeric drop-frame start, pass `--drop-frame`. Use `--reset` in place
of the start, rate and tape arguments to restore the original. MCP and Commands
expose `assets.timecode.update` with the same project revision and identity checks.

This interpretation belongs to the selected source binding and its existing
occurrences. Its rate must match the declared original picture stream. The
Inspector reports the project label alongside the registered metadata. Playback,
clip source ranges, placement and interchange clocks continue to use their
existing exact timing.

### Import and place a file

Select a sequence track and open **Place source**. Enter the source start,
source end and placement time. Expand **Import and place a file** and choose
one file up to 1 GiB. The browser uses a verified upload and desktop uses the
native file picker. Enter the original physical audio or video stream index,
such as 0 for the first stream, then select **Import and place on selected
track**. Source times count from the asset start.

Use the same operation from the CLI:

```text
numera-wiz assets import-and-place --project PROJECT --expected-revision REVISION \
  --path FILE --sequence SEQUENCE --track TRACK --stream-index 0 \
  --source-start 0 --source-end 1 --at 12 \
  --replay-scope SCOPE --idempotency-key KEY
```

Use `--upload-id` with a verified upload owned by the same session. MCP and
Commands expose `assets.import_and_place` with the same exact times, stream and
destination. Restricted sessions need both this command and `assets.register`,
Project Edit and current source access. An existing restricted profile can
grant the command when its administrator chooses to enable it.

Registration and placement share one receipt. A collision, incompatible
track or stale project revision leaves the library and timeline unchanged.
A verified browser upload remains available until it expires. Undo removes
the timeline placement and keeps the registered asset available for reuse.

### Source patches, insert and overwrite

In the Source Monitor, select and patch each stream you want to place. Choose
its destination track, asset-relative In and Out, and sequence offset. A video
and audio pair forms one linked edit, including when an offset creates a J- or
L-cut. Choose the policy before dragging to a patched lane or placing at the
exact position in the source form.

- **Place in empty space** rejects overlap. Each patch keeps its exact source
  window and destination.
- **Insert** opens time through the end of the last patch. Clips spanning the
  insert point split, following clips move together, and any additional selected
  tracks and markers participate. Other tracks and markers keep their times.
- **Overwrite** replaces each patched destination interval, retaining any
  surviving clip sections with their original source-time mappings. Following
  clips and markers keep their sequence positions.

The owner checks all affected tracks, sources, locks and linked clips before
accepting one revision. If a linked group cannot undergo the same complete
transformation, adjust the patches or the explicit sync track selection. Undo
restores the previous clips, clip counts, link groups and markers together.

Use `numera-wiz clips place-patched` or MCP `clips.place_patched` with one
registered asset, a sequence, exact sequence start, and a collision policy of
`reject`, `insert`, or `overwrite`. Add one CLI `--patch` JSON object per
stream with `stream_index`, `track_id`, `source_range` and `offset`. The same
objects form the `patches` array in MCP. Optional `--sync-track` and
`--shift-marker` values apply to inserts and correspond to `sync_track_ids`
and `shift_marker_ids`. All intervals are half-open and each destination must
land on its frame or sample grid.

Command permission and Project Read/Edit are separate. Native owner and browser
profiles are different principals. A browser's owned-object access does not grant
an owner-created project. The owner can explicitly add a project object grant with
`actions:["read","edit"]` through revision-checked profile update, preserving its
other grants. Project access does not add asset or filesystem rights. Existing
profiles do not automatically receive newly registered command IDs. The owner
must explicitly review and add `clips.link` and `clips.unlink` to a stored profile's
command allowlist while preserving its unrelated grants; discovery never widens
it. Project Edit grants no filesystem authority. See the
[CLI authority instructions](CLI.md#authority-and-errors).

One cooperating writer holds a user-scoped lease for each project UUID, independent
of data directory. Summary writer availability is advisory, not Edit permission.
Unknown project majors remain readable within supported projections and reject
writes; unsupported enabled semantics block their affected closure. Admitted
opaque payload text is retained; duplicate members and unsafe overlays are rejected.

## Project catalog

`numera-wiz projects list` lowers to the canonical `projects.list` query used by
MCP. It accepts `--limit` (default 128, range 1 through 512), `--cursor` and
`--replace-snapshot`. It takes no ProjectRef, replay scope or idempotency key and
returns no durable receipt. For example, a canonical request is:

```json
{
  "api_version": 1,
  "request_id": "catalog-1",
  "command": {"id": "projects.list", "version": 1},
  "params": {"limit": 64}
}
```

Each item retains `id`, `name`, decimal-string `revision`, `schema_major`,
`envelope_version` and `compatibility`, and adds `authorization` as described below.
Items are ordered by ascending canonical
project UUID (`id`); there is no arbitrary sorting or recency order. Compatibility
is `supported` or `read_only_unsupported`, describing common schema/envelope
readability. Unsupported common headers can remain visible without promising
editing support. Effective authority, enabled semantics and writer availability
have their own checks. The catalog reads headers, not entities, history, source
paths or writer leases. Its outer `project_revision` and `event_cursor` are null;
row revisions are independent captured facts.

Current Project Read rights filter rows before items and exact counts are
computed. The current store limit is 64 projects, so `--limit 64` returns the
complete authorized catalog in one unretained page. Smaller pages can retain a
continuation bound to principal, profile, policy revision, projection and limit
for an absolute 30 seconds. Pass the exact `next_cursor` with the same limit;
expiry or a policy change requires a fresh query. Paged queries are ordinary
queries without a durable exact-replay guarantee: a lost-response retry can
allocate another retained snapshot, subject to quota and expiry.

For this catalog command alone, `--replace-snapshot SNAPSHOT_ID` may retire an
owned catalog snapshot or project read ticket, including one for another project
or an older policy revision. Ownership requires the exact principal and profile;
native owner has no bypass for another caller's ticket. Current `projects.list`
permission is required, but current Read on the old project is not. The returned
catalog is always filtered under current rights. Same-profile tabs share this
ownership boundary and can expire each other's handles. Cursor and replacement
cannot be supplied together. Unknown, foreign and expired replacement tokens
return no existence information; removing a real owned ticket can legitimately
free quota. Other inventories and inspect replacement behavior are unchanged.

Catalog and project tickets share four retained snapshots per principal, 32
globally and a 16 MiB metadata/serialization reserve. Results remain bounded to
240 KiB inside the 256 KiB response envelope. An unretained catalog does not need
a count slot, even at capacity; it still undergoes byte-budget checks.

Stored operating profiles must deliberately add `projects.list` to their command
allowlist. Use the existing [owner-reviewed grant update](CLI.md#authority-and-errors):
inspect with `--grants-out`, preserve principal/profile, roots and unrelated rights,
then update with the captured `--expected-revision`. Discovery and adapters never
silently widen grants. Command permission and Project Read remain separate.

## Current authorization observations

Catalog rows and every project/sequence inspection result include an additive
`authorization` object with `schema_version:1`. It contains canonical decimal
strings `policy_revision` and `observed_project_revision`, independent
`current_read` and `current_edit` observations, and 11 project-target `actions`.
Each right/action is either `unavailable` or `requires_request_validation`.
The latter means that the observed predicates pass; it never means an edit is
ready or already authorized. Each action names its exact command and reports
finite `reasons` and `unchecked_gates`.

Command allowance, Read and Edit remain separate. A Read-only profile can see
Link as unavailable for `project_edit_not_granted` even when `clips.link` is
allowed. Granting Edit does not add `clips.link` to its command allowlist.
Unsupported headers or an already-observed busy writer can block write actions
without changing the independent Edit observation. Summary reuses its existing
writer observation; catalog and other projections do not probe writer leases.
Even an available writer leaves `writer_lease` unchecked. Source rights/path,
revision, selection/affected scope and history are validated by the actual fresh
request where applicable, rather than by catalog discovery.

One captured policy filters and annotates a page. A policy change before
publication rejects the response instead of publishing mixed old/new rights.
Retained content remains at its captured `project_revision`; its authorization
can observe a newer `observed_project_revision`. Missing metadata or an unknown
authorization schema version means unknown authority. Clients must not derive an
Edit grant from legacy `read_only`, compatibility or writer-status fields.

The 13 project-family descriptors also publish static
`authorization_requirements`. These describe project action and request gates,
without caller facts. Authenticated runtime `commands.list` adds a separate
13-action `authorization` overlay that observes exact command allowance only;
without a project context, Read/Edit remain unchecked. `commands.schema` returns
the full static descriptor for a single catalog entry. Pure static discovery and MCP tool metadata never
manufacture owner authority. Live observations do not enter the static registry
fingerprint.

## Command contracts and qualification

The command table above lists 13 implemented project-family handlers.
All 13 publish `result_schema` through `descriptor_schema_version:2`; historical
descriptors without that additive member remain readable. Result documents are
self-contained and describe the emitted result, including flattened entity
payloads, explicit nullable fields and omitted no-change flags.
[Run 43288625608](https://github.com/KiaroSama/Numera-Wiz/actions/runs/43288625608)
validated six service batches on all four native targets plus actual typed CLI,
official stdio and both HTTP transport journeys with a separately locked JSON
Schema validator. Its whole CI run was not green; these are scoped result-contract
observations before the newer authorization/input changes.

Input descriptors declare finite projection/sort/edit-policy values, query-specific
required fields, page/selection bounds and explicit sequence settings. They retain
existing optional nulls and defaults. JSON Schema character lengths do not replace
runtime UTF-8 byte bounds, and exact time/grid/closure/source validation remains
runtime work. Noncanonical accepted input fraction strings are not normalized in
the original request or its retry digest.

[Run 43315700376](https://github.com/KiaroSama/Numera-Wiz/actions/runs/43315700376)
validated 94 independent literal input cases and 34 authorization-output cases
against the 13 published schemas on each of the four native targets. Existing
parser, public-profile and final-publication race assertions passed in the shared
service tests. These are scoped observations; the whole run later failed at an
unrelated MCP test-module path. Later source changes still require current checks.

The MCP tools now publish whole-Response output schemas. Actual CLI, official
stdio and both HTTP lifecycle responses passed their independent schema batches
in [run 43324562802](https://github.com/KiaroSama/Numera-Wiz/actions/runs/43324562802).
The same run retained and independently checked actual stdio frames on all four
native targets: a complete 52-tool standard list result of 144107 bytes and its
144151-byte JSON-RPC line, including the newline. All 13 project output-schema
hashes matched the actual CLI, stdio and HTTP validation documents. This evidence
is for source `438b06c`; the run still failed at the new media-promotion regression
and formatting. Later source changes require fresh checks, and full v1 remains
unfinished.

## Edit timeline markers

Open **Timeline markers**, choose **Load markers**, then choose **Edit** on the
marker. Edit its name, exact position and duration, color, and optional comment.
The markers land on the sequence frame grid. **Save marker** makes one
undoable project edit and preserves the marker ID. Omit the comment in a CLI
update to clear it.

```sh
numera-wiz markers update --project PROJECT --sequence SEQUENCE --marker MARKER --expected-revision REVISION --name "Dialogue pickup" --at 5/4 --length 1/2 --color violet --comment "Check the cut" --replay-scope SCOPE --idempotency-key marker-edit-1
```

MCP uses `markers.update` with the same explicit marker and sequence IDs.
This operation edits markers on the program timeline. [Pinned FilmCraft marker editor](https://github.com/storytold/filmcraft/blob/d643a886650bfbf16f24762274054575aa1e8f20/crates/engine/src/commands.rs#L2464)

## Bounded reads and history

Project inspection offers `summary`, `entity` and `bin_page`. Sequence inspection
offers `entity`, `track_page` and `viewport`. Pages default to 128/max512 and target
240 KiB inside the 256 KiB response envelope. Pass the exact cursor with the same
query fields and limit. A live ticket captures one revision for 30 seconds and
supports eight query bindings. Project and inventory tickets share 32 global/four
per-principal limits and a 16 MiB metadata/serialization reserve.

Open a parent bin in the Projects workspace. Choose **New bin**, enter its
name, and select **Create bin**. The edit uses the current committed project
revision and joins its Undo history.

```text
numera-wiz bins add --parent PARENT --name "Clips" --project PROJECT --expected-revision REVISION --replay-scope SCOPE --idempotency-key create-clips-bin
```

MCP uses `bins.add` with `parent_id` and `name`.

To search the direct children of a bin by display name, use **Search** in the
project bin panel or set `query` on the `bin_page` projection. Matching uses a
case-insensitive substring and preserves label/ID ordering. The query accepts
1–128 UTF-8 bytes without control characters. **Clear search** restores browsing.

```sh
numera-wiz --data-dir DATA projects inspect --project PROJECT --projection bin_page --bin BIN --query "assembly"
```

Use **Filter items** in either GUI to combine up to eight conditions. Each
condition matches the display name or item kind. For a kind, enter `bin`,
`sequence`, or `source_binding`. **Match all conditions** requires every
condition to match. Clear that checkbox to match any condition. **Match case**
uses the original text; otherwise the match uses Unicode lowercase. The
default scope is the selected bin's direct children. Enable **Search all
project bins** to include nested items. Project-wide pages follow the bin ID,
then the display name and item ID in each bin. In a selected bin, choose
**Display name descending** to reverse the display name and item ID order.
Leave the filter text blank to apply just the sort. Opening another bin resets
these view options.

Save the criteria as UTF-8 JSON to run the same filter from the CLI.

```json
{
  "conditions": [
    {"field": "name", "operator": "contains", "text": "assembly"},
    {"field": "kind", "operator": "equals", "text": "sequence"}
  ],
  "match_all": true,
  "case_sensitive": false
}
```

```sh
numera-wiz --data-dir DATA assets query --project PROJECT --bin BIN --filter filter.json
numera-wiz --data-dir DATA assets query --project PROJECT --bin BIN --descending
```

The stdio and HTTP MCP tools use `assets.query` with `bin_id` and `filter`
under `params` and the project ID under `project`. Set `sort` to `name_desc`
with an explicit `bin_id` to reverse the order. The filter is optional. Omit
`bin_id` in MCP or `--bin` in the CLI to search all project bins. Keep the bin,
filter, sort and limit unchanged when requesting another page.

In **Filter items**, open **Saved asset views** and select **Refresh presets**.
Enter a name to save the current bin's filter and display order. Select a saved
view to apply it to the currently open bin at the captured project revision.
Use **Manage** beside an existing preset to rename or remove it. Each authorized
principal has a private settings catalog with a separate revision. The catalog
holds up to sixteen active presets and retains up to 1,024 catalog changes for
restoration. Renaming preserves the preset ID and its saved filter and order.
Removing a preset prevents fresh queries from applying it. Existing cursors
use the options captured on their snapshot until its ordinary expiry.

From the CLI, put `filter` and/or `sort` in a UTF-8 `options.json` file. Omit
`filter` to save only an order. Use the catalog revision from the list response
and a replay scope when saving a new preset.

```sh
numera-wiz assets view-presets list
numera-wiz assets view-presets save --name "Assembly" --expected-revision REVISION --options options.json --replay-scope SCOPE --idempotency-key save-assembly
numera-wiz assets view-presets rename --preset PRESET_ID --name "New name" --expected-revision REVISION --replay-scope SCOPE --idempotency-key rename-assembly
numera-wiz assets view-presets remove --preset PRESET_ID --expected-revision REVISION --replay-scope SCOPE --idempotency-key remove-assembly
numera-wiz assets query --project PROJECT --bin BIN --preset PRESET_ID
```

MCP uses `ui.asset_view_presets.list`, `ui.asset_view_presets.save`,
`ui.asset_view_presets.rename` and `ui.asset_view_presets.remove` for the catalog.
Apply a preset using `assets.query` with `bin_id` and `preset_id`. Profiles
also need list permission to edit or apply presets.

A filtered page can be empty while a cursor remains. Each request examines at
most `limit` bin summaries within the existing byte budget, plus one index entry
to detect the next page. Follow the cursor with the same query and limit until
`next_cursor` is null. Search totals are cumulative lower bounds until the last
page reports the exact count.

Use the same captured `--revision` for coherent projections. Asset queries
and project or sequence inspections can retire your previous ticket. Pass
its `snapshot_id` as `--replace-snapshot` to open a fresh capture.
Use `--cursor` without `--replace-snapshot` to continue the existing capture.
Expired cursors require an explicit refresh. A revision without a live ticket
cannot be reconstructed from the latest head. Observed file growth and
conservative write estimates can expire tickets early; they are not hard
instantaneous disk or RSS limits.

Edits admit at most 128 entity changes, 512 index/reference writes and a 128 KiB
original forward/inverse patch pair. History retains at most 256 originals/32 MiB
and 128 distinct source identities; complete oldest originals may be evicted earlier
to keep branch edits bounded. New edits clear redo atomically. Live bindings remain
referenced independently of retained history. The operation journal has its own
512-record/8 MiB bound, reported separately from the history floor.

The historical [backend evidence](../development/evidence/project-core-43056099112.json)
records four-target state regressions and that source's 13-job CI checkpoint.
Actual prior/current packaged-binary preservation has qualified the unlinked
project scenario and the positive group-only Link/Move/Unlink/Undo fixture within
their exercised scope. In run 43288625608, the pinned old/current packages passed
seven owner epochs on each native target, preserving the same group, two exact
dependency rows, eight receipts and original raw/rollback checks. This does not
qualify mixed audio/video, registered sources or other dependency roles.
Shared native/Chrome project input journeys
passed in [run 43232250861](https://github.com/KiaroSama/Numera-Wiz/actions/runs/43232250861)
for the controls described above. That run also reached the integrated Link/Unlink
assertions on all four native targets before a separate later Split failure;
[run 43237451380](https://github.com/KiaroSama/Numera-Wiz/actions/runs/43237451380)
subsequently exercised the complete focused Split model on all four targets.
These are scoped observations, not claims that those whole runs or current CI
are green. The newly appended shared native/Chrome journey uses actual pointer/
keyboard input to place two finite solid-color clips, select them, Link, Unlink,
Undo/Redo and reopen, with independent entity and source-binding observations.
It has not yet executed on HOST for this source. Earlier GUI runs do not qualify
these new controls. Its solid pair does not qualify mixed registered audio/video,
full C_M1, or the complete editor. Linked GUI HOST qualification, mixed audio/video
and media variants, portable project files/full checkpoints,
decoded preview/export, named external agent runtimes and the complete
media/editor release remain open.
