# FFmWiz cut interval migration validation

This hosted unit compares interval normalization, inversion and segment
intersection with the unchanged `ffmwiz/core/timeline.py` at
`661a0d240ee29ca7cda496b635ae8c50e43d916b`. The original adapter only
exposes the donor's tuple arguments and responses as arrays of paired numbers;
its empty response records malformed pairs and nonfinite coordinates. The
workflow embeds the three unchanged donor function definitions in the recorded
unit and verifies their ASTs. Rust Anything counts the functions actually being
ported in its size check. The workflow also checks the generated PyO3 conversion
file's SHA-256 before updating one fixed-width UTF-16 iterator for Clippy 1.100.
The adapter, PyO3 module and build outputs live under the runner's temporary folder.

The original capture contains 295 admitted interval projections and 231
boundary rejections. It includes disjoint cuts, reversed and out-of-range
endpoints, fractional rates, overlaps, one-microsecond merge edges, unknown
and negative duration, and a full removal. The hosted job separately
compares a new fixed-seed fuzz sample and obtains a Rust Anything gate receipt.

## Connecting the interval unit to Numera Wiz

The existing `media.cut` plans one exact packet-clock interval. `media.split_plan`
reviews two through sixteen ordered disjoint outputs. Both require exact
microsecond timestamps and deliver existing job and publication receipts.
The unit is the source reference for complement and split planning. Keep
Numera Wiz's checked rational timestamps and exact packet-copy boundary claims
in the owner plan. Audio and video offsets, chapter policy, and target identity
remain owner-verifiable implementation work.

The donor's intersection helper substitutes the entire segment when called with
an empty list of keep intervals. For example, cutting `[0,10]` from a ten-second
input and then intersecting with `[2,8]` returns the full `[2,8]` segment. This
case is recorded faithfully before integration. The native planner must carry
an explicit no-content result when the requested removal leaves no kept frames.

F03 acceptance also requires real packaged-media evidence for long GOP copy
versus accurate seek, retained A/V offsets, chapter clipping, and source/output
alias rejection. The interval gate has one pure Rust unit as its scope.

[Pinned donor timeline source](https://github.com/KiaroSama/FFmWiz/blob/661a0d240ee29ca7cda496b635ae8c50e43d916b/ffmwiz/core/timeline.py)
[F03 specification](../../../docs/research-pack/handoff/12-annex-a-complete-ffmwiz-behavior.md#f03--stream-copy-cuts-and-split-files)
