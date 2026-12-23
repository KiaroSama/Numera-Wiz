# Initial preview direction · 2026-11-30

Prepare Linux and Windows portable packages for x64 and ARM64. Merge the
reviewed branch after qualification and green CI, then publish the unsigned
initial release from the qualifying `main` commit. The
[completion ledger](completion.json) tracks the rest of the Version 1
mandate. The review branch remains the source of the current implementation.

The work includes root plugin packaging, native build recipes and a fix for
observing MediaV2 jobs in the CLI. The native ARM64 recipes require hosted
first-launch and first-export evidence. Earlier entries below record their
own source commits and platform scope.

# Earlier owner direction — 2026-11-18

The scope at this point was the complete attached version 1 mandate, Pure Rust
with FFmpeg, plus repository-owned agent skills/plugins and full CLI/MCP
access to implemented capabilities. Work stayed on `rewrite/rust-completion`
for review. Earlier branch-only
and no-close policies below are historical and superseded by the owner's explicit
request to consolidate other branches/PRs and remove local-only planning/source
files from Git history. A local pre-cleanup Git bundle preserves recovery.

## Verified package checkpoint

The [first-export walkthrough](../manuals/QUICKSTART.md) includes a generated
four-frame source and Linux, macOS and PowerShell examples. Each standalone
packager runs the same typed CLI sequence with the shipped media sample. It
records the reviewed plan hash and independently compares the published and
downloaded files. On `241ca51`, the Linux x64 standalone application completed
the first export and verified the saved bytes. Archive inspection matched the
sample, manual, six agent manifests and the packaged executable.
[Linux first-export artifact](https://github.com/KiaroSama/Numera-Wiz/actions/runs/44515441775/artifacts/14526695217)

The Apple Silicon archive matched the same fixture, guide and six manifests.
Its packaged CLI completed the first export and matched the saved output
digest. The Windows runner completed the same application check before upload.
Its ZIP exceeded the independent connector's 512 MiB limit. Windows artifact
upload now uses level-one ZIP compression and retains the generated plugin
dotfiles. [Apple Silicon artifact](https://github.com/KiaroSama/Numera-Wiz/actions/runs/44515441775/artifacts/14527572249) · [Windows hosted result](https://github.com/KiaroSama/Numera-Wiz/actions/runs/44515441775/job/135532000722)

On the same commit, a folder cleanup batch kept the relative paths of two
Unicode-named videos and published the exact companion bytes. The CLI and both
MCP transports produced the same review hash. A changed companion was refused
before acceptance and existing destination files kept their original bytes.
[Folder cleanup evidence](https://github.com/KiaroSama/Numera-Wiz/actions/runs/44515441775/artifacts/14527335519)

The official MCP run on `241ca51` exercised inline PNG timeline observations
and PCM WAVE delivery. It compared the decoded PNG to the original rendered
pixels and checked the captured sequence interval and source presentation time.
The WAVE requests preserved the selected original samples and produced standard
audio content over stdio and direct HTTP. [MCP transport run](https://github.com/KiaroSama/Numera-Wiz/actions/runs/44515441775/job/135538118743)

All four standalone packages from `aed3798` passed the CPU FFV1 first launch
on their target runners. Download verification matched the GitHub archive
SHA-256, the application identity and executable architecture, FFmpeg and
ffprobe identities, and the matching source archive. All 13 Rust CI jobs and
Gitleaks passed on that exact source. The run exercised the real native and
Chrome workspaces, both official MCP transports, and large-artifact HTTP
publication, cancellation and revocation. [Verified packages and CI results](https://github.com/KiaroSama/Numera-Wiz/actions/runs/44505869064) · [Gitleaks](https://github.com/KiaroSama/Numera-Wiz/actions/runs/44505868812)

At the same source, the owner-batch report confirms the original packet
digests for extracted tracks, preservation of missing-track and scan failures,
and matching reviews across the three CLI and MCP entry points. Reordered
H.264 input retained its original decoded presentation times in the export.
[Owner-batch evidence](https://github.com/KiaroSama/Numera-Wiz/actions/runs/44505869064/artifacts/14520063769)

At `a7f01b5`, Windows x64, Linux x64, macOS Apple Silicon and macOS Intel
passed their native regressions and each standalone package's first-launch
CPU FFV1 exercise. Each archive was checked against its GitHub digest,
executable architecture, embedded FFmpeg and ffprobe hashes, and corresponding
source archive. [CI386 packages](https://github.com/KiaroSama/Numera-Wiz/actions/runs/44491743131#artifacts)

The same commit passed the actual source media and official CLI/MCP transport
journeys. SubRip rendered from SDR, PQ and HLG fixtures. The lossless renders
retained the selected audio packets and original sample aspect. CPU H.264/AAC
in MP4 and Matroska retained all six variable presentation times. Two inputs
with the same basename also produced independently verified folder outputs.
[Owner batch evidence](https://github.com/KiaroSama/Numera-Wiz/actions/runs/44491743131/artifacts/14514885603)

[CI379](https://github.com/KiaroSama/Numera-Wiz/actions/runs/44471710173#artifacts)
built standalone packages for Windows x64, Linux x64, macOS Apple Silicon and
macOS Intel at `fd71c4c`. Each hosted first launch exercised its embedded CPU
FFmpeg. Independent archive checks matched the architecture, SHA-256 and size
of the application and both media helpers, and the corresponding source archive.

[CI380](https://github.com/KiaroSama/Numera-Wiz/actions/runs/44476059887) at
`91bafa1` passed the browser build and real Chrome journey, Gitleaks, the official
CLI/MCP transport journey, the Linux workspace tests, and the signed Ubuntu
capture. The external-subtitle plan failed when reopened for job submission.
The new decoder preserves the stored plan while restoring the integer stream
indices. A macOS cancellation regression also exposed a race between observing
the original child and signaling its process group. The revised supervisor keeps
the child waitable through that race and requires the group to settle.

## Metadata, preview and hosted evidence

The same owner registration and source preview now admit single-file PNG and
JPEG by signature, using explicit image-pipe demuxers on the held `fd:`.
An independent build of the pinned Linux fixture confirms one decoded
packet/frame and a 160 × 90 RGBA preview per format, including PNG alpha.
Production and fixture configurations explicitly enable zlib. Exact-source
hosted application and platform package results, image sequences and general
timeline still rendering remain open.

The headless `previews.observe` inline route accepts an explicit registered
source and decoded frame index. It uses the source monitor graph and returns
the exact selected frame with a bounded lossless PNG. Timed sources report
the frame's original presentation time and duration when present. Official
MCP returns standard image content with a separate metadata envelope. The
independent FFmpeg 9.0.2 fixture compared decoded PNG and raw monitor pixels.
Sequence-revision observation, audio, observation artifacts and expiry,
manifest fallback, and hosted application verification remain open.

[CI357](https://github.com/KiaroSama/Numera-Wiz/actions/runs/44432799736) at
`6442c80` passed the native Linux workspace, browser workspace, large HTTP
artifact delivery, owner batch, CLI and both official MCP transports.
The pinned Linux FFmpeg component passed its relocation and media exercises.
The standalone Linux app linked with the embedded component and failed its
first-launch capability check. The Windows app also linked with embedded
media before first-launch qualification failed. The Apple Silicon ordinary
desktop build and tests passed, with portable packaging still failing.
[Gitleaks](https://github.com/KiaroSama/Numera-Wiz/actions/runs/44432799721) passed
on that commit. The portable jobs now retain bounded failure reports, and
the macOS Intel job has its own pinned inputs.

[CI359](https://github.com/KiaroSama/Numera-Wiz/actions/runs/44439728409)
found an unresolved reference in the offline bootstrap worker. The worker
now calls the shared failure reporter. The staged Unix media directory is
created with owner-only permissions, as required by its existing verifier.
The Linux first-launch exercise uses the same protected-directory helper.

The MacPorts input lock's upstream revision and digest refer to a public
archive verification key. That Ed25519 key was downloaded from the pinned
official MacPorts revision and independently verified all 64 locked vendor
archives. Gitleaks still reports both historical matches. The classifier
reviews them only at those two lines, with the matching rule and the
complete verified historical file digest.

[CI361](https://github.com/KiaroSama/Numera-Wiz/actions/runs/44440612517)
passed the ordinary Linux build and regressions, the web build, the exact
dependency lock and the offline FFmpeg component. The active Gitleaks run
passed. The separate synthetic scanner check exposed a test fixture binding
error, which is corrected in the current source.

The Apple Silicon packaging report located a permissions error before FFmpeg
configuration. The pinned Homebrew archives contain 113 read-only pkg-config
files that need path relocation and 106 read-only dylibs. The packager grants
owner write access to staged metadata and copied libraries before relocating
them. Linux portable qualification now runs with its verified media input and
the same-source web bundle. The fixture-dependent test jobs keep their own
results when portable packaging fails.

The Windows and Intel macOS packages each started their embedded application.
The application attached to its local owner and the first command exited
successfully on both runners. The packaging verifier could not read an
usable capability envelope from standard output. It now owns a temporary
response file, checks the file's byte limit and JSON envelope, and still
requires a verified FFV1 round trip using the exact embedded tools.
[Windows](https://github.com/KiaroSama/Numera-Wiz/actions/runs/44440612517/job/135281407252) · [Intel macOS](https://github.com/KiaroSama/Numera-Wiz/actions/runs/44440612517/job/135281407264)

[CI365](https://github.com/KiaroSama/Numera-Wiz/actions/runs/44447677067) at
`ff72f4f` built the offline Linux component and started the standalone app. Its
first launch attached to the protected owner and returned a valid 17,488-byte
capability response. The compact FFmpeg build omits the optional descriptions
for FFV1, rawvideo and Matroska. The old parser consequently discarded those
rows and skipped the CPU exercise. With the exact CI-built helper, the required
listing rows are present and the existing FFV1 command decodes all 384 expected
YUV bytes. The parser now uses the name and flags for codecs and container
formats. Filters still require pad signatures, and pixel formats still require
a component count. The first-launch gate continues to require the exercised
CPU round trip and matching embedded component hashes on each platform.

The four native builds at `4db81a61634d0f24db4d705354df173afd63e67c`
passed their ordinary regressions and standalone first-launch FFV1 exercises.
Independent verification checked the Linux and Windows x64, Apple Silicon
and Intel macOS artifact ZIP digests, executable architecture and digest,
corresponding-source archive, and exact FFmpeg and ffprobe hashes recorded
by the application. [CI367](https://github.com/KiaroSama/Numera-Wiz/actions/runs/44450379802)

All 13 jobs in that run passed, including the actual native and Chrome
workspace journeys, typed CLI and both official MCP clients, the media and
scanner fixtures, and the larger-than-memory HTTP transfer. Gitleaks also
passed on the exact source. [Gitleaks](https://github.com/KiaroSama/Numera-Wiz/actions/runs/44455302458)

[CI329](https://github.com/KiaroSama/Numera-Wiz/actions/runs/44388206616) passed
all thirteen required jobs on `cbc8c9d`. It verified the four native builds
and regressions, real native and Chrome input, registered frame and original
WAVE cue queries through official clients, and larger-than-memory HTTP
delivery. The same commit passed [Gitleaks](https://github.com/KiaroSama/Numera-Wiz/actions/runs/44388206665).

The mixed timeline export adds a typed review for opaque video layering and
overlapping audio windows. The implementation binds the original source asset
and probe, verifies the captured revision and FFmpeg identities, uses per-job
staging and decodes every output frame and audio sample before publication.
The MediaV2 promotion and restoration share generation-copy and control
transactions with the earlier lifecycle. Restoration requires zero business
adoption on the mixed target and retains accepted replay records. The pinned
FFmpeg job verified every decoded frame and sample in the small mixed fixture
and streamed 4,379,443,200 decoded bytes in the HD fixture. Linux and Windows
also used the prior native package to check floor refusal, restoration of the
original file and replay of accepted receipts. [CI333](https://github.com/KiaroSama/Numera-Wiz/actions/runs/44397749268)

The initial owner journey found that promotion applied the legacy decoder to
retained MediaV1 jobs. Promotion now validates the original plan bytes and each
job with its matching codec. The actual CLI and MCP journey on `8bf1358` passed
with a completed MediaV1 job already present. It also exercised restoration,
a second promotion, the reviewed mixed export and verification of the
published bytes. Broader effect, transition and export profiles remain open.
[CI335 owner transports](https://github.com/KiaroSama/Numera-Wiz/actions/runs/44401583987/job/135148539123)

CI341 built and packaged Linux x64, Windows x64, macOS ARM64 and macOS
Intel from `cd1dab5`. Independent archive verification matched the
packaged executables with the native build artifacts, checksums and the
embedded web source identity. The CLI and official MCP journey passed
marker creation, removal and history, exact RF64 cue projection, and a
new MediaV1 job after restoration and before the next mixed upgrade.
[CI341](https://github.com/KiaroSama/Numera-Wiz/actions/runs/44408608170) · [Owner transports](https://github.com/KiaroSama/Numera-Wiz/actions/runs/44408608170/job/135173158131)

CI325 passed all thirteen jobs for `ea9c53a`, including the four native
builds and regressions, Chrome, the native workspace exercise, FFmpeg media,
the owner transports and the HTTP artifact exercise. Gitleaks passed on the
same commit. The executable inside each development package matched its raw
build artifact, embedded web source identity and recorded SHA-256. The four
native preservation reports matched those executables. [CI325](https://github.com/KiaroSama/Numera-Wiz/actions/runs/44376947779) · [Gitleaks](https://github.com/KiaroSama/Numera-Wiz/actions/runs/44376947921)

The next review batch adds one decoded frame from the visible timeline
layer, plus original RIFF and RF64 cue data in the native/browser panel,
typed CLI and MCP. Both changes have real media regression cases under the
existing test entry points. They require verification on their own commit.

CI323 at `1da8aba` built and packaged all four native targets. Linux, Apple Silicon, Chrome, the
FFmpeg fixture, owner batch, official MCP transports, dependency resolution,
formatting and web passed. The Windows platform suite observed incomplete
diagnostics after cancellation. The Windows process owner now drains stderr
while terminating the child tree, and the existing regression triggers
cancellation after receiving actual stdout. The Intel runner reached the
30-minute job limit during ordinary regressions. Its job now has 45 minutes for
the same build, packaging and tests. [CI323](https://github.com/KiaroSama/Numera-Wiz/actions/runs/44370161467)

[CI317](https://github.com/KiaroSama/Numera-Wiz/actions/runs/44357396100) at
`65d2335` passed twelve of thirteen jobs. The four native builds and regressions,
actual Chrome, large artifact transfer, FFmpeg media tests and both official
MCP transports passed. The four native executable artifacts matched their
packaged executable bytes, checksums and embedded browser source identity.
[Gitleaks](https://github.com/KiaroSama/Numera-Wiz/actions/runs/44357396269) passed.

The native project journey timed out while placing a registered clip. Its
retained screenshots show that a browser-derived pointer position selected
the neighboring source. The native event coordinates now target the actual
source buttons and the physical stream button. The journey still checks the
registered source identity, exact clip times and accepted project mutation.

The next hosted cohort includes an individual registered-source frame preview,
Matroska container and stream tag editing, and FFmetadata chapter import. The
reviewed import can apply selected container tags and verifies chapter times,
Unicode values and all retained packet data before publishing. These routes
use the shared GUI and the same typed CLI and MCP contracts.

## Owned two-input session qualification

The current source adds a dedicated two-input process session in `nw-platform`
and an engine process-budget charge adapter. It keeps input workers, child-tree
ownership and output consumers in a retained registry that survives a dropped
caller or caller runtime. Capacity returns after actual resource settlement and
the coordinator thread has joined; an uncertain native operation retains its
owner and charge. This source is awaiting hosted qualification.

Unix uses private descriptor-relative FIFOs and a waitable primary process to
anchor the last process-group termination before reaping. Later group probes
are read-only. Windows uses private single-instance pipes, a suspended launch,
an explicit inherited-handle list and a private Job assigned before resume.
Actual Job accounting supplies the empty-tree observation. Windows output reads
remain in coordinator-owned overlapped storage rather than a detached blocking
reader. A bounded launch guard prevents other application launch sites from
inheriting a session's temporary output writers.

The first byte-transport profile remains limited to two 8 MiB inputs and 256 KiB
output, with two admitted sessions, three application threads per session and
a 25 MiB logical reservation per session. These are development admission bounds,
not measured whole-process RSS guarantees or general media/export support.
Fixtures cover independent payload/hash/tail/EOF observations, cancellation,
sink failure, dropped callers, a descendant retaining output handles and actual
empty/quoted/backslash/Unicode argument round trips. They remain within the
original test entry points; authored cases are not passing runtime evidence.
General media integration, continuous preview and the complete mandate remain
required.

The engine can now pass two already-prepared NUT inputs to the owned session
and collect a bounded NUT candidate. The FFmpeg invocation permits the NUT
demuxer and private file transport, selects the video and audio streams
explicitly, and reuses the engine's two-process budget. The existing Linux
media test prepares inputs from real video and audio, inspects the output
stream declarations and compares every decoded frame and sample with the
source. The actual Linux media test passed on `2013c3e`. [CI303](https://github.com/KiaroSama/Numera-Wiz/actions/runs/44316223601)

The next engine stage uses the registered physical stream index and confirmed
source object to decode a frame or sample window through a held seekable input.
The source content and FFmpeg identity are checked again after decoding. The
same media test compares decoded windows against an independent full decode
and checks rejection of a different physical file with identical bytes. These
cases passed in CI305. The candidate paths remain outside the persistent project
commands and publication path.

The current normalized pair stage uses `ffprobe` on held NUT inputs and the
bounded candidate. It requires the original RGBA and PCM stream formats,
matching packet lengths and SHA-256 values, and equal presentation timestamps
after exact rational time-base conversion. The original media regression still
decodes the actual output independently and compares the samples. Its new
negative case supplies a valid NUT with compressed video and expects rejection
before the relay runs. These changes require hosted verification on their own
source.

Stored jobs now select the decoder from their original JSON bytes. Repeated,
null and partial version markers fail before inspecting or counting the job.
Valid existing media records still use the same V1 schema and digest rules.

The [November 18 upstream check](../research/upstream-check-2026-11-18.md)
records the verified donor revisions and the remaining source coverage.

## Latest completed hosted boundary

[CI305 at `981fd42`](https://github.com/KiaroSama/Numera-Wiz/actions/runs/44324561560)
passed ten jobs, including Linux and Windows native checks, Chrome and native
GUI, media windows, owner transports, batch, HTTP delivery, dependency resolution
and web. Gitleaks passed. The formatting job provided the patch for the next
revision. macOS Intel passed the build, tests and lints and uploaded its evidence
before the job timed out during cache compression. macOS ARM64 was cancelled
before its first step and produced no runner log. The next workflow retains
macOS cache restoration and keeps cache archival out of the macOS checks jobs.

CI307 matched the ARM64 cancellation before runner assignment. The workflow
now schedules that lane on the standard macOS 26 Apple Silicon runner and
preserves its job name, target triple and previous-package artifact identity.
[GitHub-hosted runners](https://docs.github.com/en/actions/reference/runners/github-hosted-runners)

CI309 on `72eddac` passed the four native build and regression jobs, Chrome,
owner batch and transport tests, media, web, native UI, HTTP delivery and
dependency lock. Gitleaks passed on the same commit. Apple Silicon ran on the
standard macOS 26 runner. The formatting patch addressed the run's sole failure.
[CI309](https://github.com/KiaroSama/Numera-Wiz/actions/runs/44336531084)

CI311 on `e197652` exposed an overstrict NUT comparison. The exact FFmpeg
fixture from that run showed equal data, lengths and presentation times for
all four video and 47 audio packets. FFprobe returned nested encoder and
duration tags on the inputs even though the requested stream fields excluded
them. The mux explicitly removes those tags. The verifier now projects the
media fields explicitly. A component-level reproduction with the same binaries
passed for both complete synthetic inputs and shortened frame/sample windows.
[CI311](https://github.com/KiaroSama/Numera-Wiz/actions/runs/44344745229)

CI313 on `6383bff` passed the four native build and regression jobs, both
GUI journeys, media, batch, both official MCP transports, dependency lock and
the HTTP publication and revocation exercise. Its formatter supplied the
exact patch committed for the NUT field projection. Gitleaks passed on that
source. [CI313](https://github.com/KiaroSama/Numera-Wiz/actions/runs/44346607094)

The next source batch adds exact chapter inspection, FFmetadata export and
reviewed chapter removal. It also resolves explicit audio/subtitle disposition
edits through the existing cleanup planner. Real fixture cases exercise the
Unicode chapter round trip, preservation of unrelated tags, and a default
track change with `comment` and `original` retained. The macOS bundle defaults
to a writable application-support directory. The CLI reports unavailable
storage at startup and `doctor` reads the current component identities.

## Hosted results at `2013c3e`

[CI303 at `2013c3e`](https://github.com/KiaroSama/Numera-Wiz/actions/runs/44316223601)
passed 11 of 13 jobs, including all four native builds and regression suites,
the full Chrome journey, the real media fixture, owner transports, batch and
HTTP delivery. Gitleaks passed on that source. The formatting job supplied the
patch applied to the next revision. The native GUI completed track selection
and selected the registered video stream. Its captures show that focusing the
form shifted the field coordinates, so the recorded clip used source range
`[1, 4)` instead of `[0, 1)`. The native harness now focuses the first field
and uses keyboard traversal for the remaining fields and submission. The
original duration and source-range assertions remain in the test.

## Hosted results at `e76b113`

[CI301](https://github.com/KiaroSama/Numera-Wiz/actions/runs/44309828441)
passed the desktop build and platform regressions on all four native targets.
Linux passed its full native job. Windows passed the MCP reconnect regression,
then failed the prior-package compatibility journey when the previous binary
exited with code 6 after the promoted store had been restored. Apple Silicon
failed compatibility after a current owner exited unsuccessfully following
lease release. The compatibility harness now retains the bounded failure
frame, exit status and allowlisted diagnostic fields after reaping the child.

Chrome passed the cleanup-review input and reached track selection in project
revision 8. The existing harnesses now share the track targets derived from the
captured layout. Formatting changes from the hosted artifact were applied in
full. These corrections and the real two-input media fixture await a run on
their own source. [Gitleaks at e76b113](https://github.com/KiaroSama/Numera-Wiz/actions/runs/44309828398)

## Earlier native session boundary

[CI299](https://github.com/KiaroSama/Numera-Wiz/actions/runs/43743633886),
source `0e9a8009e3af6a0fa206ec1b80e0cf5e0cd5ad24`, passed seven jobs and failed
six. All four desktop builds passed. The platform suites failed on Windows
fixture executable path admission, on Linux and Intel Mac when cancellation
masked a changed input, and on ARM Mac when process-group signaling returned
`EPERM` after primary exit. The Windows reconnect log captured error 5 during
atomic publication of `owner.json`. Both GUI runs failed at the same Review
cleanup action. Clippy also reported three findings across the matrix.

The following source changes address these failures: use the canonical fixture
executable path, retain the first specific relay failure, and require a separate
group-absence observation after reaping on macOS. Windows can reattempt atomic
publication of the same synced private file for up to 250 ms after an access or
sharing denial. The GUI tests now use the same target for Review cleanup, and a
failed platform test step uploads its output while the remaining checks run.
All these changes require qualification on the commit that contains them.

## Earlier hosted boundary

[CI295](https://github.com/KiaroSama/Numera-Wiz/actions/runs/43489694891),
source `f335e28c6a3d626b2abff0cb15e9e59533a5518f`, is terminal with nine
passing jobs, three failures and one cancelled macOS Intel job. All four native
build steps passed. Linux and macOS ARM full checks, formatting, WASM, dependency
lock, media, batch, transports and HTTP passed. Both GUI journeys pass folder
intake and fail later at the shared Projects `streams.clean` input. Windows
ordinary tests report `OWNER_START_TIMEOUT` where the reconnect test expects
`PRINCIPAL_CHANGED`. Neither that timeout nor the Intel cancellation establishes
a precise underlying cause. Gitleaks 161 and 162 passed. This predecessor does
not qualify the later two-input implementation or the complete product.

## November 13 historical candidate and hosted boundary

[CI293](https://github.com/KiaroSama/Numera-Wiz/actions/runs/43481292992),
source `89e6e7e2ca1a7872b42c5d49753bd08b631e8f7b`, is terminal: ten passing
jobs and three failures, with no skips or cancellations. Gitleaks 159 passes.
All four desktop builds, ordinary/platform/service suites and lints pass. The
Linux job fails only at the separate metadata capture. Formatting, WASM,
dependency lock, actual media/SDK/batch and HTTP gates pass.

Both genuine GUI journeys now complete Selection report, cleanup-plan review,
Run, verified output, client saving and a two-source batch; native input also
completes its real OS Save picker. They then fail at the Folder intake launcher:
each runner's own original images show the old pointer on the status label above
the button. The reviewed narrow launcher corrections preserve actual input,
request correlation, retained source/receipt oracles, assertions and deadlines.
Their corrected complete journeys still require exact latest-source hosted
execution. These finite cleanup/batch successes do not qualify general MediaV2.

The new strict APT update is stopped by its existing capture supervision bound:
the report records SIGKILL, 110.246 seconds overall and owned-container removal
with absence observed. No stale, insecure, live-source or enlarged-timeout
fallback is accepted. The precise external cause remains unknown. The earlier
complete [CI291 metadata capture](evidence/egui037-native-builds-ci291.json)
remains a source-pinned prerequisite: 172 package metadata identities, complete
retained byte/chunk verification and independent structural/selected semantic
review, with both actual awk satisfiers preserved. No package payload or compiler
bootstrap is qualified by those metadata records.

Windows ordinary compatibility and lint pass again. The historical CI289
`post_log_activation` / `FILESYSTEM_ERROR` retains an unknown concrete filesystem
cause; no redb, sharing, DACL, path or restoration repair is inferred.

Full version 1 remains unfinished. Owned two-input transport, independent media
process supervision and a locked offline compiler bootstrap remain prerequisites
to genuine registered mixed A/V/still export and continuous decoded preview.
Their in-progress source and private plans are not release qualification.

Spec Kit and feature specifications remain local only. Upstream executable source
snapshots are external; schema-2 research metadata records the separation. Current
changes add bounded folder registration/inspection and shared controls, CLI job
waiting, client plugin packages, rmcp 3.10.0 listener cancellation, current CI action
pins, exact source-HEAD builds/provenance, Pure Rust/test-inventory enforcement,
four native development package targets and the exact owner-supplied logo. Hosted
[run 43026539369](https://github.com/KiaroSama/Numera-Wiz/actions/runs/43026539369)
passed all 13 jobs on exact source `9a171e9fea96eb756d346972d9a8b392f6977294`.
The [scoped evidence](evidence/rust-completion-43026539369.json) records inspected native/Chrome
folder input and all four package manifests. Later source changes require their own
current-head checks; the baseline does not qualify a new candidate or full v1.

Authoritative project editing/history, bounded catalogs, shared native/browser
project controls and finite CLI/MCP contracts now have scoped hosted evidence.
The [finite timeline review](../manuals/CLI.md#finite-timeline-review-in-development)
captures raw committed facts under a cumulative admission budget and checks the
actual identified FFmpeg profile. Its initial opaque solid-color/silence graph
returns a separate media plan without a receipt. The [CI249 report](evidence/finite-compiler-review-ci249.json)
records the actual public CLI review/schema checks and Store adversarial controls;
it does not qualify decoded output or the complete CI run.

The connected initial media job implementation now includes canonical acceptance,
immutable raw payloads, shared execution/publication and explicit generation
promotion/initialization/restoration paths. The scoped source rereview closed
seven Important and two Minor findings. [CI257](evidence/media-v1-first-output-ci257.json)
passed the actual Linux full-signal/common-job/publication/replay controls;
the whole run remains red with four native check failures and formatting.
[CI261](evidence/media-v1-native-ci261.json) subsequently passed Linux and both
macOS native checks, all media/transport/UI jobs and the real Windows storage
fault controls. Its terminal census is eleven passing jobs and two failures:
formatting and Windows interface deadlines. Windows core suites and lint pass;
three fresh-owner starts exceed20 seconds and restoration exceeds the existing
180-second aggregate. The next native identity/DACL transport correction remains
unqualified by that run; no timeout or acceptance rule is relaxed.
[CI263](evidence/media-v1-native-ci263.json) then passed all four native
build/test/lint jobs with native identity/DACL checks. Its actual current CLI
promotion/restoration helper took3.340 seconds on Windows; the original seven-epoch
prior/current package proof and identical65-tool/184390-byte discovery frames
passed on all four targets. This run does not qualify the later native collision
fixture or new MediaV1 old-floor/restoration package journey. Its complete
thirteen-job census is twelve passing and one formatting failure; the entire
hosted formatting patch is applied in a later commit. Initial execution
has the documented decoded-byte and container-clock admission limits in the CLI
guide. Those limits do not waive the required general editor/media routes.

[CI265](evidence/media-v1-package-ci265.json) subsequently passed the genuine
adopted-r1 MediaV1 prior/current package lifecycle on all four native targets.
The original seven epochs and added four epochs complete within the unchanged
600-second aggregate (319.481–445.641 seconds). The actual pinned old executable
refuses the promoted floor; direct physical/native equality is checked before
any recovery. Restoration retains the original source path, activation and
native object. One real old-package edit advances the adoption guard from1 to2,
then current accepted project and maintenance requests replay with newer raw
rows preserved. All twelve non-formatting jobs pass; formatting alone fails,
and its entire hosted patch is applied in a later commit. This source-pinned
evidence does not qualify later MCP changes or fresh/unadopted package cases.

Explicit local stdio MCP owner access now has source changes alongside the
default scoped adapter. Credential issuance uses the shared protected-file
delivery path and returns only non-secret metadata. Default/scoped/HTTP calls
cannot select this authority through tool parameters. Actual CI267 exposed
invalid-option filesystem effects and an over-strict comparison of independent
review hashes; corrections and cancellation admission still require their own
current-head hosted checks. [CI269](evidence/native-owner-mcp-ci269.json) now
passes all four native build/test/lint jobs, including protected credential-file
delivery, actual private/public authentication and revocation, known pre-issuance
cancellation, invalid-option no-root effects and complete logical review
correspondence. All four actual65-tool frames are184764 bytes with the same hash;
all65 input/authorization contracts and18 typed results correspond to generated
descriptors. Its whole thirteen-job census is twelve passes and one formatting
failure; that entire patch is applied later with all six Rust ASTs preserved.
It exercises SDK3.9. Later SDK3.10, genuine fresh/r0 package origins and source
guard corrections remain unqualified by this run. Named-client loading and full
agent parity remain unfinished.

[CI277 package evidence](evidence/media-origin-packages-ci277.json) now qualifies
actual adopted-r1, fresh/genesis and migrated-r0 prior/current lifecycles on all
four native targets at source `05d2a3184470d22828f6a180c4524e2cf2b0b872`.
Each target retains three independent roots and twenty actual owner epochs under
the unchanged shared600-second deadline: Linux299043ms, Windows293171ms,
macOS ARM401866ms and Intel403346ms. Direct physical equality precedes recovery;
original S path/native identity, newer rows and genuine caller receipts survive
restoration and one old-package edit. Fresh auto-bootstrap does not expose its
internal opaque Scope, so caller initialization replay is not claimed there.
All four actual65-tool MCP frames remain184764 bytes with SDK3.10.

[CI277 GUI evidence](evidence/gui-topology-ci277.json) also qualifies genuine
Chrome and Linux native input through two finite solid-color placements,
Link/Unlink, Undo/Redo and actual frontend reopen. Independent source/payload,
receipt/revision checks and original linked/reopened PNGs were inspected. It does
not qualify registered mixed A/V, cross-track input, decoded preview or full C_M1.
The complete run has twelve passing jobs and one formatting failure; Gitleaks
passes. Its entire formatter artifact is applied once later with its Rust AST
preserved. Later snapshot-pressure changes have separate source review and still
need their own hosted qualification. CI279 subsequently exposes an explicit
child test-module lookup failure in that pressure change; the one-line source
correction is prepared separately. These failures remain visible, and no later
source or full-v1 success is inferred from CI277.

Linux standard-toolchain preparation now has a hosted metadata-only capture and
plain synthetic self-check. It uses the fixed Ubuntu image and timestamped APT
snapshot, retains signed metadata and exact package/provider identities, and
fails on incomplete inherited-package hashes or other unresolved evidence.
Neither command has been executed for this source. Transport, base-version
compatibility, actual signature/solver output and the copied executable's base
ABI remain unproven. A reviewed capture must precede any separate bootstrap;
the standard offline FFmpeg profile and full version 1 remain unfinished.

The full first version remains unfinished: accepted general multi-source/stage/
output jobs, safe media-generation promotion/initialization/restoration, mixed A/V
and complete editor controls, preview/audio transport, checkpoints/interchange,
remaining utility/effect families and command domains, complete MuxCls companions/
replacement, retention and rollback qualification, standard offline FFmpeg
packages, full manuals/resource proof and the matching owner hardware report.
Existing cleanup plans/jobs cannot be relabeled as a general editor pipeline.
The current fixture profile cannot satisfy standard codec/filter delivery.
Preserve legacy hashes/receipts throughout the connected media implementation.

The following record is historical evidence, not the current repository policy.

---

# Continuation - Numera Wiz

Objective: implement the full revision 7 mandate in public
[KiaroSama/Numera-Wiz](https://github.com/KiaroSama/Numera-Wiz), on the single
branch `implementation/numera-wiz-v1`. Review is
[draft PR #1](https://github.com/KiaroSama/Numera-Wiz/pull/1).
Do not merge/close anything, enable auto-merge or publish a release. Main still
has only GitHub's initial README commit 80ec75ea5a97285276c4173534d1c73de02466ed.

## Implemented development state

Official Spec Kit 1.2.2 contracts and honest convergence records; the complete
808-member research archive with source hashes; checked exact time; strict command
envelopes and schemas; pure cleanup resolution; protected single-owner runtime;
scoped access profiles; durable replay, jobs and publication fences; real CLI and
official stdio/HTTP MCP; and a shared human Stream Cleanup/media/job workspace.
The live registry now contains 27 actual owner handlers, including the qualified
development artifact list/manifest/chunk path. This is partial initial
scope; it does not qualify the full MuxCls utility or the complete product.

## Actual evidence

[Run 39875992015](https://github.com/KiaroSama/Numera-Wiz/actions/runs/39875992015)
on commit 56b71696b0903e917990e6eb9d182d5cc6ad7dd0 passed all four jobs:
Windows/Linux/macOS locked workspace tests, Clippy and desktop builds; Linux WASM
closure check; preserved source hashes and contract generation; and actual CPU
FFmpeg copy/remux assertions. The resolved Cargo.lock and CI rustfmt changes are
retained. Later review fixes add the donor `uknown`/`*uknown` language aliases and
use the shared duplicate-key-rejecting decoder in the UI. Copy publication now
compares against the plan's reviewed identity, bounds growth to its reviewed
length and rejects a different execution component identity. The PR's current checks
identify the evidence for those later changes. Internal evidence in completion.json
is deliberately tied to the exact already-observed commit, rather than inferred.

Builds and ordinary tests run only in GitHub Actions. No local source build,
media transformation or owner GPU qualification has been run. Development CI
executables and the minimal Linux media fixture profile are not portable release
packages. The saved repository screenshot proves the review branch/public state,
not a running GUI or a completed application.

## Active continuation

The owner/store/media path is now connected. Native CLI and stdio adapters resolve
one protected runtime record, attach only to the same binary/registry identity,
and use its authenticated private HTTP endpoint. Named access profiles retain
stable principals; the default agent remains discovery-only. The owner accepts
assets/jobs with scoped durable receipts, independently checks object/path rights,
schedules one heavy job, and commits publication fences with hard-link proofs.
The selected HTTP listener remains explicit and shared. Scoped tokens bind origin
and epoch, with expiry, idle limits and revocation checks. Request work and response
bodies have finite admission/lifetime guards. All remain under qualification.

[Run 40020532431](https://github.com/KiaroSama/Numera-Wiz/actions/runs/40020532431)
passed the actual CLI + official SDK stdio + direct HTTP media journey, including
both initialize and 2026 discover lifecycle profiles. It asserted copy identity,
remux order/tags, receipt/job retry identity and independent object rights. Native
and browser UI parity is not inferred. The exact extended Cargo.lock came from
that CI run and is retained; the one-time dependency resolver was removed.

Run 40025092664 passed Windows ACL tests and full native tests/lint/desktop builds
on Windows, macOS ARM64 and macOS Intel; Linux native tests/lint/build and real
media transport journeys also passed. The WASM check exposed a DOM type mismatch,
which has been corrected. Native GUI interaction and real browser observations
remain required; compilation is not that evidence. Current changes
also retain request admission while cancellation finishes; accepted jobs have a
separate lifetime and token. Do not repeat an entire research survey.

Human media/cleanup/job controls are connected through the injected common client.
Current work builds hash-addressed same-source WASM assets using an official
digest-pinned wasm-bindgen CLI; verifies the embedded namespace; implements exact
Host/Origin and CSP, one-use origin-bound pairing, bounded browser session leases;
and adds principal-scoped streaming upload with durable staging intent, length/hash
verification and managed-object promotion. These additions need their own hosted
checks and real-browser evidence. Next finish embedding in all development
executables, file intake controls, preview and actual GUI observations. Finish the
owner public-listener lifecycle, staged-file/crash fault journeys, bounded history
and authorization details before checking off T010-T021. Then continue full MuxCls,
F01-F15, project/editing/effects/interchange and standard portable profile work in
the existing task ledger. Remaining work is required, not an accepted scope cut.

No local source build/media test or owner GPU run has been executed. All ordinary
validation continues in GitHub CI. Keep one implementation branch and draft PR #1;
never merge/close, publish a release or claim the full product is complete without
its actual interface/package/resource/owner evidence.


## Hosted evidence after owner/UI integration

Run [40031845966](https://github.com/KiaroSama/Numera-Wiz/actions/runs/40031845966)
on cc9d7fb9c8db830595c5ca7dfb698fddaf42d09a passed full native tests, Clippy,
desktop builds with matching embedded WASM, provenance and schema checks on
Windows, Ubuntu, macOS ARM64 and macOS Intel. Its actual CPU owner/official SDK
media job also passed, including streamed HTTP intake -> canonical registration
-> reviewed plan -> verified byte-identical output and cross-principal denial.
The formatter changes from that run are retained. Its expanded Chrome UI test
failed at the choose-file step; do not report that journey as qualified. The
prior real browser boot/teardown evidence remains separately scoped. Current work
uses Chrome's documented file-chooser interception and frame-separated actual
pointer events to exercise the input, without invoking a domain handler in place
of the UI. Continue through plan review, submission and independent output checks.

Current resource guards reject oversized mutation results before their effects
or receipts commit, avoid duplicate full JSON in MCP text content, and bound
retained asset/job/profile/plan/receipt counts. Count quotas are backpressure,
not completed retention, paging or garbage-collection behavior. UTF-8-invalid
probe metadata now fails instead of silently changing preserved text. Public
listener lifetime and credential audiences are separate from private jobs; one-use
proofs must also bind their original listener lifetime. Full staging-intent crash
recovery, source admission, packet/timing preservation and current access-model
obligations remain open in T010-T023.


Run [40036274278](https://github.com/KiaroSama/Numera-Wiz/actions/runs/40036274278)
on 2deef857b8942fe4384128bed589ce7996a5719b passed the real Chrome human
Choose media -> streamed intake -> Review -> Run -> Succeeded journey, with
independent source/output byte equality. Its retained screenshot/manifest under
`docs/development/evidence/` identifies the exact narrow boundary and exclusions.
Native Linux/ARM macOS/Intel macOS checks and CPU CLI/SDK media passed; Windows
stopped at the command-based junction fixture. That fixture now uses Rust's
standard directory-symlink API and still must pass before native UI CI can run.
The new native UI job uses the matching desktop executable, Xvfb/Openbox and actual
window input, initially proving native source registration and capturing the form.
Continue through native review/Run/output checks after observing its screenshots.

Current changes protect application/component folders from media destinations,
set the process working directory explicitly, and recheck current source/output
path authority at start/fence. The owned exports namespace remains writable.
These checks do not close cross-root destination leases, parent directory identity
or the complete staging/crash contract. Those remain explicit T010-T023 work.
Read models still need bounded summaries/snapshot pagination instead of full
256-record lists. Quotas are not completed retention/GC. Credential clock rollback
and concurrent clock observations need an injected clock/acceptance-time design;
do not use a stale request timestamp as proof that the system clock rolled back.
Remux still needs full streamed packet/timestamp/extradata/side-data verification;
current lowering normalizes the common start with copyts/start_at_zero, which the
chosen preservation oracle must state and check. Full manual coverage remains open.


Run [40040317384](https://github.com/KiaroSama/Numera-Wiz/actions/runs/40040317384)
on f89332c799f110fa7d53ceda8c236fff4b9dc968 passed formatter/lock gates, all
four native test/lint/embedded-desktop targets, actual CPU owner/SDK media and
Chrome Choose -> Review -> Run -> verified byte-copy. Its native X11 job passed real window input and media registration after adding
the missing libxkbcommon-x11 runtime. Its screenshots are observed; native output
creation is not inferred from this registration-only journey. The previous run's native app never opened because that library was
absent; compilation was not evidence of a working window.

Current source replaces ordinary path-based probes with a content-admitted
read-only regular file inherited as descriptor 0 and fd-only access. MOV external
track/absolute reference options remain disabled. A tail-indexed Unicode-path MP4
and disguised manifest case are added to the real CI media test. This does not
complete required manifest/sequence/network resolvers, file-access canary evidence
or all packaged target qualification. Those remain T014 work.

Remux verification now incrementally frames bounded packet JSON, maintains
per-stream SHA-256 ledgers, compares exact rational PTS/DTS/duration under an
explicit original-clock policy, codec/extradata and ffprobe-exposed side data.
It rejects a changed interior PCM byte even when container structure is valid.
The process supervisor cancels/reaps a producer whose streamed parser rejects
output, with bounded record/total/deadline limits. Prepared stages are retained
in job history. These changes await their own CI results; decoded/container
reframing fallback and unexposed raw side-data identity are still open.


Current credential changes serialize token activity reads/updates and sample the
wall clock inside a session-clock lock. Monotonic elapsed time advances expiry
even if wall time stalls; an observed backwards wall step blocks scoped credential
acceptance/issuance for the rest of that owner epoch. Injected-source and exact
elapsed-time unit cases cover rollback and subsecond accumulation. These changes
need hosted CI before crediting them. Replay/store clocks are a separate contract.
The shared Run button and Ctrl/Cmd+Enter shortcut use one reviewed-plan guard and
canonical submission method; browser/native journeys now exercise that shortcut.


New staging work records each accepted attempt's unpredictable private workspace
and payload path in the durable job before creating either. Copy and remux use
the same protected workspace; proof hard links now remain inside it rather than
in the public destination directory. A successful acknowledged publication removes
only its known proof and now-empty directory; unknown contents are preserved.
Interrupted/failed work retains its recorded paths for explicit recovery/retention
work. This closes the prior unjournaled staging-name seam but not all cleanup,
parent-file-identity, cross-root destination-claim or migration fault obligations.
Qualify the new path and intent ordering in hosted tests before crediting them.


Run [40041324965](https://github.com/KiaroSama/Numera-Wiz/actions/runs/40041324965)
for candidate head fbea8ef35285c9fd5027e283652dae569ef73c5b compiled CI merge
ba6f2fea3bffbc4133010dc949790439a63bf224. All four native targets, WASM/embedded
web, real media/CLI/official SDK and actual Chrome UI succeeded. The actual
Linux X11 executable also completed native path input -> Review -> Ctrl+Enter
Run -> Succeeded, asserting independent full source/output byte equality.
The observed screenshot/report are retained under docs/development/evidence.
Its formatter gate failed; the exact CI-produced patch is applied in this next
source revision. Later credential/staging changes require their own CI evidence.
A brief local environment disconnection recovered with all pending files intact.
No local build/media/GPU test was performed.


Current CLI changes preserve typed command failures through the main process
status, using the mandate's stable 0/2-10 categories. Internal HTTP failures
retain bounded structured error codes instead of discarding them through a
generic status error; owner identity/version conflicts remain typed. Actual
owner/CLI media fixtures now assert parseable validation JSON with exit 2 and
replay conflict JSON with exit 4. This batch awaits its hosted result. The full
protocol manual body is now personally read and recorded; other full-body manual
requirements remain open, with no borrowed research reading credit.


Run [40042367860](https://github.com/KiaroSama/Numera-Wiz/actions/runs/40042367860)
on afdfd7c558986c2bf1ade6140288f4d044b8884a passed Linux and both macOS
native checks, real media/owner/SDK and actual Chrome output. The Windows
Clippy gate found a parent-directory variable used only by Unix directory fsync;
it is now guarded by cfg(unix). All Windows unit tests passed before that lint.
The native UI job was skipped by that failed dependency and is not credited.
The exact formatter patch is applied.

Current MOV admission additionally walks bounded boxes before ffprobe, rejects
external URL/alias references and compressed/reference movie modes, and admits
only explicit self-contained dref entries in that route. Size/overflow/depth/
count and cancellation guards apply, including reference entries in the total
box budget. Primary pinned mov.c dref/external-open paths were inspected. Unit
cases use relative, absolute and network references plus valid/truncated layouts;
the actual Unicode tail-index MP4 fixture must continue passing. This is not
a completed resolver for the rejected modes or a claim of all-package canary
qualification. Admission I/O runs on the blocking worker, including packet scans.


Run [40042998672](https://github.com/KiaroSama/Numera-Wiz/actions/runs/40042998672)
on 07a27972dd46fd7c9ac0d6f398c985c7690d651c passed the actual engine
copy/remux/changed-packet/seekable-MP4 cases and native checks on Windows, Linux
and both macOS architectures.
The actual CLI validation exit 2, replay conflict exit 4 and stdio media path
passed. The owner transport journey then failed because its protected HTTP-token
file was absent after the fixture's 10-second wait. The controller's stderr was
discarded, so the cause is not established. The fixture now retains that log,
fails immediately on child exit, and uses a finite 45-second startup bound
consistent with the adapter's owner-attachment startup allowance. Do not infer
a passing HTTP/browser/native journey from that failed media dependency.

Current acceptance changes sample scope/replay/commit time after entering the
store read/write transaction, using the same monotonic owner clock as tokens,
plans and intake expiry. A waiting request loads its current profile only after
semantic admission, preventing a pre-lock profile snapshot from authorizing new
work after revocation. Writer-wait time and revocation races have focused hosted
unit cases. Expensive media preflight still holds the semantic lock; the planned
two-phase preflight and complete object-action model remain open obligations.


Run [40043639649](https://github.com/KiaroSama/Numera-Wiz/actions/runs/40043639649)
for f0bc093039fc80e170fcf73052a8509a1c21156e has passed all four native
checks, actual media/CLI/stdio/HTTP SDK and Chrome UI. Its finite HTTP-controller
startup fixture now passes with diagnostics retained; the previous missing-file
case does not establish a runtime cause. The actual native UI job also passed its full import/review/Run/byte-equality
journey on this source. The exact hosted formatter patch
is applied without a behavioral change in this next checkpoint.

Next close the remaining first-slice obligations before checking T010-T023: full
metadata/chapters/attachment and admitted reframing fixtures, complete source
resolver/canary boundaries, protected staging retention/recovery and global
destination identity, current object-action grants, bounded summary/snapshot
projections, persisted rotating diagnostics, two-phase preflight and five-surface
cancellation/reconnect journeys. Then continue full MuxCls, F01-F15, projects,
editor/preview/effects, standard portable payloads and matching owner harness.
These are required implementation work; passing the current slice is not a scope
reduction or a complete-release claim. max_alloc is only a per-allocation limit;
aggregate media process/RSS/scratch policy still needs actual implementation and
measurement. Arbitrary tag preservation currently needs stronger comparison than
the four named stream keys in verify_structure; do not infer it from packet
hashes. Exact attachment/unknown clocks and chapter/header normalization also
need independent output assertions before claiming their complete support.


All jobs in [40044587697](https://github.com/KiaroSama/Numera-Wiz/actions/runs/40044587697)
passed for 2bb54fa11dc478b0b83e869a45a4d69e6b10d22d, including the formatter,
lock closure, four native targets, real CPU/CLI/official SDK, Chrome and actual
native window output. This is a clean development checkpoint, not full initial
scope or packaged/GPU qualification.

The next batch makes ordinary media path admission reject staging/proof names
before path lookup and after canonicalization, including broad local-owner paths.
Opaque object lookup returns the same public typed error for absent and
unauthorized IDs. Full object-action grants and path-redacted typed projections
remain open; this does not claim their completion.

Remux tag verification is strengthened from four named stream keys to every
frozen authored stream/container tag, including creation time, and rejects
unexpected retained tags. The declared Matroska duration normalization is
checked through full packet timing; generated container writer metadata is
allowed only as described in the plan scope. Real fixture cases now preserve
and strip a custom stream tag and container artist/date, and alter only an
authored tag before verification to prove unchanged packets cannot hide metadata
loss. These source changes await their own hosted results. The pinned Matroska
writer and ffmpeg mux metadata-copy paths were inspected to ground this policy.


Run [40046149476](https://github.com/KiaroSama/Numera-Wiz/actions/runs/40046149476)
for 9af80f6e0509ee627072b52b8dd85c40c2f15734 passed the real engine cases
for every authored tag, custom-tag removal, creation date, isolated tag corruption
and isolated packet corruption. All four native unit suites passed, including
namespace and indistinguishable lookup assertions, then Clippy rejected redundant
object-error closures. Those are replaced with associated function references.
The stdio fixture still expected the old revealing PERMISSION_DENIED code for a
foreign job; it now expects OBJECT_NOT_FOUND and compares the complete typed
error against an absent ID through the actual official SDK. This preserves denial
and tests the required privacy boundary. Its formatter patch is applied. The
HTTP/browser/native journeys were skipped after the failed prerequisite and
are not credited on this source.

Run [40046736189](https://github.com/KiaroSama/Numera-Wiz/actions/runs/40046736189)
for 0a0a224546fdd69a86f2c9ed6fc181a24fe03515 passed all four native
test/lint/build targets, real engine/CLI/official SDK media, actual Chrome output
and actual native-window output. Only formatting failed; its exact hosted patch
is applied. This establishes the corrected typed lookup error on the real SDK
and the complete authored-tag checks at the stated narrow media boundary.

Current inventory changes replace full-record asset/job lists with typed summary
pages, default 128 and maximum 512 rows, with the 256 KiB response ceiling winning
first. One immutable store read is visited one record at a time; only authorized
summaries are retained. Counts are exact for that authorized snapshot. The summary
cache retains at most 32 leases, four per principal, 4 MiB per snapshot and 16 MiB
globally, for 30 seconds. Cursors bind principal, profile revision, projection,
page size and snapshot. Refresh can replace its own previous lease; no foreign
lease is removed. Inventory pages have no project/event cursor because they do
not implement project snapshots or retained events. A new assets.inspect handler
fetches an explicit detail under current object and native-path rights. The shared
native/browser UI keeps only one summary page and the selected asset detail,
supports next-page/refresh and discards expired inventory pages. The actual native
fixture now observes summaries, then retrieves explicit details for its independent
output oracle. Focused CI cases cover more than 256 hidden foreign rows, stable
pages across writes, identity/query/policy/lease changes and the byte ceiling.
These source changes await their own hosted result; they do not qualify the full
project read model, object-action schema, retention GC or cross-surface paging.

Oversized ephemeral cleanup-plan responses are now rejected before retaining the
plan. The focused synthetic planner case checks that a valid bounded request whose
resolved plan exceeds the response ceiling does not consume plan-history quota.
No local build, ordinary test or media process was run.

Run [40048149831](https://github.com/KiaroSama/Numera-Wiz/actions/runs/40048149831)
for a87b05acbe5c52437ca85ca3ff85aa0f7d3dc7f7 passed all four native
test/lint/build targets, the actual media/CLI/SDK path and actual Chrome output.
The new summary paging, cursor/lease/policy and oversized-plan tests passed at
the unit boundary. The actual native-window import/review/Run/byte-equality job
also passed. Only formatting failed; its exact hosted patch is applied.

The current access-profile encoding is version 2: explicit discovery/operate
mode, owned_object_access, finite allowed_command_ids and kind/action object
grants. Read is required alongside edit/submit/control. Engine-issued existing
objects are required for new grants. Assets remain creator-scoped, not an extra
wildcard object grant kind. Current command and object rights apply separately
to lists, direct inspection, plan submission and job cancellation. Accepted work
rechecks the plan-submit action and independent input/output roots at execution
and the durable publication fence. A transferred plan retains its reviewed hash
and creator; the accepted job and execution authority belong to the submitter.
Its captured managed input is an exact internal plan purpose, never a general
managed-filename read capability. Explicit rights can survive withdrawal of
inherited creator access; rights to other actions do not appear automatically.

The narrow profile migration uses one redb transaction, retains original policy
bytes and preserves principal, revision and explicit commands. Legacy plan/job
grants map to their prior read/submit or read/control meaning. Nonrepresentable
legacy asset/dangling grants fail without migrating any profile, rather than
silently expanding or discarding rights. This is not the completed application/
store upgrade, rollback, signing-key rotation or recovery contract.

Plan-review and job-inspection DTOs now carry bounded semantic details and
effective actions/policy revision. Native paths outside current roots are null;
scoped views omit executable/staging/invocation internals and path-bearing error
messages. The shared UI consumes the same plan-review DTO. Full detail section
paging and scoped stage-command projection remain open. Asset receipt replay
checks current creator/path rights without reopening or requiring the old target;
revocation yields RECEIPT_RESULT_RESTRICTED with immutable safe receipt status
and result digest, without execution. The real SDK fixture now exercises explicit
foreign plan submission under the recipient's own roots, read without control,
withdrawn inherited access and restricted receipt replay. These latest changes
await hosted results. Canonical human access create/update/token verbs, complete
required_rights payload/versioned plan hashing, artifact byte retrieval, project
rights, full cross-surface revocation/cancellation and audit export remain required.

Run [40049029350](https://github.com/KiaroSama/Numera-Wiz/actions/runs/40049029350)
for 7a73858bf4521139d4b8a2da04550d8275facb58 passed all four native unit
suites, the actual engine/CLI/stdio/HTTP SDK path and actual Chrome output. The
real SDK case exercised a foreign plan's explicit read/submit grant, actual
verified output under the submitter's current roots, job read without control,
withdrawn creator access and restricted asset receipt replay. Native Clippy then
rejected items after the profile-migration test module. That module now follows
the implementation. Native-window checks were skipped by the failed dependency.
The formatter patch is applied for unchanged files; access/runtime/migration
formatting awaits the next hosted formatter, alongside their new changes.

Current human access commands lower to canonical access.profiles.create/update/
inspect and access.tokens.issue/revoke, with default ordinary command allowlists
frozen at profile creation. Inspection can export a protected no-overwrite typed
grant document for exact-revision whole-policy replacement. Shared CLI selection
uses the named effective principal for request/commands/access/stdio; HTTP serve
and bridge retain owner-only setup for the explicitly selected hosted profile.
Owner-only internal controls remain unavailable to scoped adapters. Native GUI
leases now use the ordinary authenticated lease route under the selected context,
including current client_sessions rights; they no longer require a scoped adapter
to enter an internal owner route. The common bounded reconnect path retains
request/lease identity and also covers authorized private setup calls.

Token issuance writes its bearer only to a new protected file and prints bounded
metadata. Universal CLI credential responses are rejected before issuance so a
request file cannot print a bearer. Collision preserves the existing file without
issuance; publication failure attempts revocation and reports whether confirmed.
Individual revocation commits under the credential/semantic locks and is observed
before future authentication; it preserves principal identity and other tokens.
Checked revision/clock arithmetic rejects range exhaustion. The real media fixture
now exercises human create/collision/inspect/grant export/revision update, scoped
CLI denial, protected token delivery/collision and actual HTTP acceptance before
revocation and denial afterward. These latest source changes await CI. No local
build, ordinary test, media execution or owner GPU qualification was run.

Run [40049839038](https://github.com/KiaroSama/Numera-Wiz/actions/runs/40049839038)
for beedaed21b3aacbc7b4b31d05f1ab01d22591c81 passed the actual CPU media,
human access create/inspect/export/update, scoped CLI denial, protected token
delivery/collision, real HTTP acceptance/revocation and full CLI/SDK journeys.
Actual Chrome output also passed. Native tests passed on all four targets; Clippy
found client_lease unused in headless builds. It is now compiled only with the
desktop feature, where it is used. The exact hosted formatter patch is applied.
The native-window job is not credited on this source after its failed dependency.

Current changes add a shared two-slot media leaf pool across all Engine clones,
with finite cancellable admission and conservative in-memory capacity quarantine
when cleanup cannot be confirmed or a supervisor is abandoned. Each ticket is
released before another probe/verification phase can acquire it; observers run
outside the ticket. Current path policy is revalidated for each prepared job
stage, and an already-cancelled stage is rejected before process launch. See
process-budgets.md for exact behavior and the unresolved RSS/scratch/tree/restart
boundaries. New pool cases are synthetic admission tests, not child-liveness or
memory qualification. Plan-review views now retain input and component digests/
sizes without disclosing private component directories. Seven additional complete
manual bodies are recorded personally, for 39 manual entries; full study remains
pending. These latest changes await their own hosted result.

Run [40050419387](https://github.com/KiaroSama/Numera-Wiz/actions/runs/40050419387)
for 648a7269c3b821a6f3df2b8c4a2a5943ed7c2647 passed all four native
test/lint/build targets, the actual media/CLI/official SDK paths and actual Chrome
output, including the leaf-process pool cases and corrected headless feature
boundary. Only formatting failed; its exact hosted patch is applied. The native
window job failed to observe a visible window within its 30-second functional
deadline. Its retained stderr shows entry at 01:46:05.830Z and graphics setup
at 01:46:30.423Z; it had not exited. The cause of that delay is not established.
New timings identify executable hashing, owner attachment, lease/bootstrap and
shared-workspace construction. The hosted unoptimized/software-GL functional
deadline is now 60 seconds and retains actual visible-window timing separately;
it is not a packaged startup-performance qualification or a claim of a fix.

Current two-phase acceptance releases the semantic lock during assets.register
hash/probe and jobs.submit source/component hashing. Reacquisition repeats replay
before propagating preflight errors, current command/object/path rights, plan
payload/hash/expiry and target/queue conditions. Physical source/component handles
with length/mtime stamps supplement the mandatory content digests. A matching
receipt accepted concurrently takes precedence over a later preflight failure.
The new fault cases revoke policy while preflight is stopped, and separately
accept a duplicate then remove its source before the delayed request resumes.
They use explicitly synthetic data/components and do not claim actual media
qualification. See preflight.md for exact behavior and unresolved physical-path/
immutable-content boundaries. These source changes await their own hosted result.

Run [40051820196](https://github.com/KiaroSama/Numera-Wiz/actions/runs/40051820196)
for 56ffc9db65c9579185c91cd3e1bcdc48ba04c957 passed all four native
test/lint/build targets, actual CPU media/CLI/official SDK, Chrome and the actual
native-window import/review/Run/byte-equality journey. New two-phase revocation,
concurrent-receipt and physical-source tests passed on all four targets. Only
formatting failed; its exact hosted patch is applied. Native evidence recorded
26,647 ms to a visible window under the 60-second functional CI bound. The
448,222,720-byte unoptimized executable took 13,031 ms to hash; owner attachment
took 13,172 ms. These observations identify substantial identity/bootstrap cost
without establishing the earlier timeout's entire cause. Current desktop artifact
linking strips debug information with the selected Rust compiler and retains full
final-file identity hashing. The matching native harness will measure startup
again; packaged startup/RSS qualification remains open.

Current protected JSONL has finite records/queue/five-file rotation, ownership
validation, redaction, root/epoch context, command completion, interruption
handling and owner-only logs.status. Unknown reserved files are preserved. Queue/
disk omissions and failed flush are reported; authoritative facts stay in redb.
Existing credential/runtime/log files now verify their own Windows DACL alongside
the parent. See protected-logging.md for exact behavior, fault cases and remaining
export/repair/retention obligations. The actual owner media fixture checks JSONL
and absence of its issued bearers. These latest changes await hosted results.
No local build/test/media or owner GPU run was executed.

Run [40055050551](https://github.com/KiaroSama/Numera-Wiz/actions/runs/40055050551)
for cb1769ba42c0cdb1ba4dcdf2bde6b8f2dbc7cf4f passed the actual engine,
human CLI/official SDK, protected JSONL and absence-of-issued-bearers assertions,
plus actual Chrome output. All four native unit suites passed, including rotation,
interrupted logs, redaction and the independent Windows credential-file DACL
rejection. Clippy rejected a one-byte array literal; it now uses the suggested
byte-string form. The exact hosted formatter patch is applied. Desktop stripping/
native-window startup was skipped by that failed dependency, so the optimized
artifact's startup is not credited yet. The complete bitstream-filter manual is
now personally recorded, for 40 manual entries; full study remains pending.

Run [40055843262](https://github.com/KiaroSama/Numera-Wiz/actions/runs/40055843262)
for 19c4f022be09bc3d5ef4db70c8cc840903bc6a4f passed every job: formatting,
lock, four native unit/lint/desktop targets, actual media/CLI/official SDK, Chrome
and native import/review/keyboard Run with independent byte equality. The stripped
Linux development artifact is 126,946,544 bytes, SHA-256
d5a3c36ab70af77f8183e713d7f5df305eea4d111fb7e8342c57b9268780fd9b.
Native evidence 12545103082 records synthetic merge source
079690f003c114d82b7944933df336ec1b757b18 and 9,929 ms to a visible window;
identity hashing took 3,797 ms and owner attachment 4,154 ms. The ZIP digest is
d814f39c6638aa89a57c3d8abc9088af12a094740a5d518291929bdda066211e.
The completed-window screenshot was visually inspected. These are hosted Linux
functional observations, not packaged startup/performance or other-platform UI
qualification.

Current source adds authorized artifact lists/manifests/chunks, retained physical
publication proofs, full-digest plus bounded block verification, MCP resources,
shared Output details and authenticated HTTP streaming/ranges/ETags. See
artifact-transfer.md for the selected limits, exact authority model, old-proof
migration behavior and remaining retention/Save As/observation work. Source and
new isolated-memory/actual-media/SDK cases await their own CI result. No local
compile/test/media or owner hardware execution was performed.

Run 40057379599 for 97661c9e251169755f13635a6b07bc4022d3aae7 stopped
before compilation because the new service Base64 edge needed the existing
0.22.1 package qualifier in Cargo.lock. The exact hosted resolver artifact and
full formatter patch are applied; no new transfer assertion is credited yet.

Run 40057496601 for 1b57d594a9f93cf80dd658f1fc351c136f2523ea passed the
format/lock gates, shared WASM build and actual engine media regressions. Its
isolated artifact transfer passed for 268,435,473 bytes with VmHWM 3,616 KiB
under the selected 128 MiB isolated-reader budget, and independently accumulated
SHA-256 44acd490ab37cec35db90412ae33b955dbcb84f3c50a07c7d1a22c2f6642ff26.
The service compiler found two artifact handler methods private to their child
module; they are now visible to the containing runtime. CLI/SDK and native
integration are not credited on that run. Complete developer/input-device manual
bodies are now personally recorded, for 42 entries; full study remains pending.

Run [40057791449](https://github.com/KiaroSama/Numera-Wiz/actions/runs/40057791449)
for c5afd1bf83ff3055ed7f67d6d9b19a0afa142b46 passed all four native test/lint/
desktop targets, the shared WASM build, actual engine and owner/CLI/official SDK
media journeys, Chrome and native import/Review/keyboard Run with byte equality.
Artifact manifest resources and chunks passed through stdio initialize/discover
and HTTP initialize/discover. Actual produced-output full HTTP/ranges, ETag,
copied-route denial and identical-content physical replacement rejection passed.
The isolated 268,435,473-byte reader repeated at VmHWM 3,476 KiB. These do not yet
qualify a larger-than-RAM artifact through the complete HTTP/package boundary.
Only formatting failed; its exact hosted patch is applied. Native artifact
12545899839 (ZIP SHA-256 df9669d8c17b0625c6c49d06a1ef540b939dd6de05af67cbd2986396f6ff81e2)
identifies merge source 2a5e8c89d3b217aa2036c5111ce4141134f1e451, a
127,775,192-byte executable SHA-256
11f5cb570174c6179e9c9c6745007c90c6a7a7c3e6f548b15a01699357c4f539,
and 9,542 ms visible-window timing. Its completed screenshot was inspected;
Output details is visibly present but its human activation is not credited yet.

Current source also removes an unintended second 256 KiB request decoder limit
so strict requests use the documented 1 MiB cap; ordinary results remain 256 KiB.
A boundary/overflow regression awaits CI. CLI/MCP/GUI transfer documentation is
updated. Complete general-capability and ffmpeg option bodies are now personally
recorded, for 44 manual entries. Muxer reading is partial through line 2100;
encoder/filter/drawvg full reading remains open. All full-scope tasks remain
controlling; no local build/test/media or owner hardware run was performed.

Current source adds the larger-than-memory actual owner/HTTP journey described in
artifact-transfer.md and shares the existing CLI fixture without changing its
behavior. Both successful and failed service responses now pass the same 256 KiB
result check; a large unknown parameter name under the 1 MiB request cap cannot
expand an MCP error beyond its result budget. Its new regression awaits hosted CI.
The complete muxer manual is personally recorded, for 45 full manual bodies;
only encoder/filter/drawvg full-body study remains pending in that manual corpus.

Run [40058675113](https://github.com/KiaroSama/Numera-Wiz/actions/runs/40058675113)
for 1f775421704ea84a296603a520443f8a6ef776c9 passed formatting/lock, all four
native test/lint/desktop targets, actual CPU/owner/CLI/SDK/artifact HTTP and Chrome.
The 1 MiB request boundary passed. The native input journey failed to observe a
terminal job after Review/Run. Its retained screenshot shows a ready reviewed
plan and no accepted job; startup was 5,788 ms, so this is a different observed
failure than the earlier window startup timeout. The archive 12547026076 has
SHA-256 fdd33672dd937b939654465b48ad3aaac75dd216a0519fb34fd56156ca94fce8.
No single cause is established. Current shared UI consumes the Run shortcut in
the input-bearing UI pass, instead of reading key state in logic callbacks that
can also run hidden with previous-frame input. The native harness explicitly
restores focus, retains a post-key screenshot and preserves protected owner JSONL
on failure as well as success. These changes and the large HTTP journey still
need their own hosted result. The ordinary CLI fixture keeps its prior 40-second
bound; the large-fixture client allowance is finite 150 seconds around the
application's own bounded requests. This is not a performance qualification.


## Current qualified artifact boundary

Hosted run [40059650873](https://github.com/KiaroSama/Numera-Wiz/actions/runs/40059650873)
for branch head 3d4787bfb47d129aa45001b553575dedfb9bacac compiled merge source
03bc79d95464d18516b4db5dcc0ace13aebc75be. All four native targets, WASM,
real engine/CLI/official MCP media, actual Chrome and native-window copy journeys
passed. Only formatting failed; its exact artifact patch is applied here.
The native shortcut now runs in the actual UI input pass; the harness explicitly
focuses the native window and retains post-key and protected owner diagnostics.
This passing journey does not establish a single cause for the previous missed
keyboard submission.

The real Linux headless owner transferred a valid 268633400-byte produced Matroska
artifact with exact SHA-256 and a measured owner VmHWM of 34388 KiB, under its
selected 131072 KiB ceiling. Removing job Read and separately revoking one bearer
interrupted active streams and denied subsequent requests. Client disconnect
removed the temporary index. Evidence, component identities and scope are in
`evidence/artifact-http-ci51.json`. Native window metadata and the independent
byte-equality oracle are in `evidence/native-copy-ci51.json`. Original ZIP digests
are retained with those reports. These are development/Linux boundaries, not full
aggregate R20, packaged delivery, other-platform GUI or owner GPU qualification.
Native/browser Save As, observations, crash-orphan index reconciliation and full
artifact retention remain required.

Full personal manual coverage is now 46 of 48 preserved bodies; filters and drawvg
remain. Next implement versioned semantic plan rights/audit separation without
silently changing historical plan hashes. Continue all open task-ledger obligations;
no complete-release claim or task closure is inferred from this checkpoint.


## Pending version 2 plan qualification

New cleanup plans now carry normalized exact source/output/data-root requirements,
creator-bound managed-input purposes and separate creation policy audit. Semantic
hashes exclude review/registration/creator metadata; current relevant rights are
still checked before preflight, after preflight, at stage admission and before
publication. Raw stored semantic JSON is checked before a typed round trip can
drop unknown fields. Plan object rights are checked before compatibility errors.
Legacy hashes/serialization are retained; new legacy submissions require a new
review. Historical terminal facts are not rewritten. Details and migration scope
are in `plan-rights.md`. Focused tests plus real MCP equivalent-plan assertions
are added but await their own hosted result. No local build or execution was run.


Run 40061156754 passed the new domain raw/digest assertions, WASM build and
actual engine preservation tests. The ordinary Linux/macOS suites exposed a
managed-purpose fixture error: the second profile's stored key was `second`
while its context selected `second-profile`. The fixture now uses the same stable
profile identity as its key, retaining the explicit Plan Read/Submit precondition
and the independent expected managed-purpose denial. This is a test setup fix;
production object/purpose checks are unchanged. The exact hosted formatter patch
is applied. Full transport/UI and cross-target outcomes remain pending until
observed; this note is not their pass record.


The same run's real CLI/official MCP journey passed, including equivalent plan
hashes from two different principals and registrations under identical native
source/output rights. The valid larger-than-memory produced-output HTTP journey
also passed with version 2 plans, including live job Read/bearer revocation and
cleanup. All four ordinary native suites reported the same single managed-purpose
fixture-identity failure described above; no additional test failure was found.
Browser interaction is still in progress and native interaction was skipped after
its prerequisite failed. Do not credit those interfaces for this source yet.
Personal reading is 47 complete manual bodies; filters are personally read through
line 15800 with the remaining lines explicitly pending in the reading ledger.


## Pending held-file remux qualification

Remux lowering now freezes the same seekable descriptor-0 ordinary input route
used by probe/packet verification. Stage admission binds an already opened file
to a held physical/change stamp, retaining it through processing and final source
verification. Current route validation also rejects obsolete pathname argv before
new acceptance, without changing historical hashes. A changed-input rejection
before spawn settles and returns its process ticket. New actual-media cases cover
a tail-indexed MOV remux and identical-content source replacement after prepared
argv, while existing packet/tag/clock oracles remain mandatory. Cross-platform
units cover a preopened original at a replaced name. These source changes are
pending CI; see `source-inputs.md` for exact scope and remaining identity/lease,
reference-route, global output and package obligations. No local execution ran.


## Version 2 hosted checkpoint

Run 40061709915 on head 7a327cdc2d0cc63f9a8701da9dcc76208129ad0b completed
all jobs successfully: lock/format, WASM, four native unit/lint/desktop targets,
actual engine and CLI/official MCP journeys, real Linux native window input and
Chrome interaction. Cross-principal equivalent plans retained one semantic hash.
The large valid output transferred 268633400 bytes through the actual owner HTTP
route with a 34980 KiB process high-water mark; active job Read and bearer
withdrawal interrupted streams and denied new requests. Exact scoped reports are
in evidence/artifact-http-ci54.json and evidence/native-copy-ci54.json. The native
completed-workspace screenshot was personally inspected: Succeeded and Output
details are visible; opening that dialog is not credited yet. These development
results do not qualify packages, aggregate R20, full product surfaces or GPU.
Held-file remux source changes below this checkpoint still await their own CI.

Personal reading is 47 complete bodies and the filters body through line 28300;
all later filter lines remain pending. No local compilation or media execution ran.


## Full preserved manual reading and pending follow-up

All 48 preserved FFmpeg manual bodies have now been personally read; the final
34370-line filter body is complete with interpretations in reading-ledger.json.
T005 records this research output only, not implementation/effect/package support.
Run 40062872192 passed lock/WASM but its actual MOV remux found the undefined
language metadata representation described in source-inputs.md. Its exact hosted
formatter patch was applied (ZIP SHA-256
f619eac4808c7dd7111af39b45f57b6d06da8c37b8fffbf6a8e04b5ec4b576ce).
New changes declare the narrowly normalized language contract and enforce current
verification scope at admission; they never skip packet, tag or timing checks.
The guarded file opener and actual native Output details click are added and
await qualification. Direct OS edges require the next hosted lock resolver output.
No local compilation, tests, application or media execution was run.


Run 40063286961 resolved only the two new direct OS dependency edges; the exact
hosted Cargo.lock is retained (artifact 12547973743, ZIP SHA-256
7273c28f92e1901561aa8f93a703f6f8e76b99bab65f220c9819997c0f7af1fe).
The ordinary locked builds stopped before compilation because those edges were
not yet in the committed lock. Its formatter output was also applied exactly
(artifact 12547849196, ZIP SHA-256
c4d6c58c2252080484b8fef119a740f698e3e42a3d61a64e65ae98a0805abfab).
No source/package/media pass is inferred from that resolver-only run.


## Pending native reattachment identity checks

A native adapter now retains root and scoped-principal bindings separately from
its evictable connection/credential caches. Bootstrap checks the active build and
registry and compares expected_principal before issuance. Bounded canonical MCP
errors preserve identity conflicts and request correlation. The new official SDK
regression retains one stdio process through real idle owner shutdown/restart,
then tests a replacement profile against the old and a fresh bridge. See
native-reattachment.md. This source awaits CI; no actual reattachment pass yet.

Run 40063449245 passed ordinary Windows/Linux tests, lint and desktop composition,
the WASM/lock/format jobs, the real held-file MOV/remux/corruption/replacement
engine journey and the isolated larger-than-memory reader. Both macOS suites
stopped at their FIFO fixture: Rustix does not expose mkfifoat there. The test
now uses the standard hosted POSIX mkfifo fixture through the same finite process
supervisor; the production guarded opener is unchanged. The actual owner/SDK
and full HTTP steps are still in progress at this source checkpoint; they are
not credited here. No local execution was used.


Run 40063449245's complete media job subsequently finished successfully, including
actual CLI/official SDK transports and the full larger-than-memory owner HTTP
journey. The exact large-output report is evidence/artifact-http-ci57.json. Its
268633400-byte output used a measured owner high-water mark of 28816 KiB; live
job Read/bearer withdrawal and disconnect index cleanup passed. This qualifies
the held-file remux/corruption/source-replacement cases at the Linux development
media boundary. It does not qualify the pending identity reattachment additions
or native Output details input. macOS requires the fixture correction above,
so the run is not an all-platform pass.


## Pending original source objects and Windows attachment diagnosis

Run 40064318602 passed ordinary Linux, ARM macOS and Intel macOS tests/lint/desktop,
the real media/CLI/official SDK/large HTTP job, WASM/lock and Chrome. This includes
actual idle/restart/principal-guard SDK assertions on the passing native targets.
Windows passed the platform suite but all three actual frontend/stdio interface
tests failed at first attachment around the 20-second startup deadline. The
assertions did not retain their canonical error details, so the cause is not yet
established. No startup deadline or authorization check is weakened. The next
source retains bounded protected interface owner logs, prints only failure error
fields/CLI diagnostics, and records failed owner-child status. Native Output
details was skipped because of the Windows prerequisite; do not credit activation.

The exact hosted formatter patch from run 40064318602 is applied: artifact
12548269752, ZIP SHA-256
96001f21976f47c851e80ba2ca217cdc8e15041cc6e8c5c168bc7b17f9872562.
New unqualified source also persists the original native file object through
registration, plan requirements and stage-bound copy/remux, including full Windows
128-bit held-handle identity. Its one audited OS FFI expectation and migration
behavior are documented in source-inputs.md. Full SHA-256 remains mandatory.
Source replacement/hard-link/hash/legacy regressions and an actual re-registration
fixture are added. No local compilation or execution was run.


Run 40065495154 passed the new native object/platform assertions, including full
Windows held-handle IDs. Its Linux/ARM macOS ordinary suites found one stale
plan-budget fixture with source_object=None: new admission correctly returned
INVALID_PLAN before the intended RESOURCE_LIMIT assertion. The fixture now
captures its synthetic file's real original object; the production checks and
budget assertion remain intact. Its exact formatter output was applied (artifact
12549301940, ZIP SHA-256
f4013e0b14fe728048e1016642c62c28bcaae26d4764d08c885d038e282836b9).

The Windows interface diagnostics from that run identify OWNER_START_TIMEOUT and
many redundant child exits (status 4). Bounded protected logs in artifact
12548608414 (ZIP SHA-256
e602f17041b76b11a442ec5228a75cd7851386e4684c1524625073e7acfe5916)
show the original CLI owner activated at 05:18:34.157Z and became ready only at
05:19:04.084Z, after the adapter's unchanged 20-second deadline. Startup previously
launched another child every second before the first owned the store. The source
now serializes bootstrap per protected runtime root and launches only one child
per attachment attempt. A real concurrent-frontends regression checks one owner.
This correction still awaits hosted evidence; it is not a Windows pass record.


The complete media job in run 40065495154 finished successfully: the actual
registered-source replacement/re-registration and restarted-engine cases, full
existing packet/tag negatives, real CLI/official SDK transports and the actual
large owner HTTP transfer/revocation/cleanup journey all passed. Exact scoped
large-output evidence is retained in evidence/artifact-http-ci59.json. Domain
object/hash/legacy checks and platform physical-ID assertions passed on all four
targets; full ordinary native/Clippy/desktop gates remain blocked by the stale
fixture and the Windows attachment failure described above. No native dialog
activation or complete-release qualification is inferred.


## Hosted reattachment and human manifest checkpoint

Run [40066276733](https://github.com/KiaroSama/Numera-Wiz/actions/runs/40066276733)
on head a9f4f0c68ba93c51b65d52f4e14ef6ba5444f0c0 passed the locked WASM build,
all four native test/Clippy/desktop targets, actual engine/CLI/official SDK media,
the larger-than-memory HTTP/revocation journey, real Chrome interaction and real
Linux native window input. Windows explicitly passed all four interface tests,
including concurrent startup and idle restart/principal binding. The bootstrap
gate correction passed without increasing the 20-second attachment deadline.
The native test activated Output details and observed its successful canonical
manifest completion before issuing the harness's independent SHA/length oracle.
The retained dialog screenshot has not been personally inspected for this run.
Only formatting failed; its seven exact hosted diagnostic hunks are applied.
The original formatter artifact is 12549710436 with GitHub-reported ZIP SHA-256
0ba9196c63510e0679ae32a8c0cf3f7aed240791f6bd25b4f6b124f12d403da9.
These are development boundaries, not complete product/package/GPU qualification.

New source adds a separate, bounded real transport fault inside the existing
hosted owner-media journey. A loopback fixture forwards every request to the real
private owner, then withholds both actual accepted submission responses from the
same official-SDK stdio bridge. After the job succeeds and the owner exits idle,
the same bridge replays the exact original durable command against the restarted
owner. Assertions require unchanged automatic retry bytes, one receipt/job,
unchanged root/principal, a new epoch and exact output bytes. It retains only a
nonsecret summary and bounded protected JSONLs. This new source awaits CI; it is
not an observed lost-response pass. Retired command replay, crash/fence/migration
recovery and all other open tasks remain mandatory. No local source compilation,
tests, application/media execution or owner GPU run was performed.


## Lost-response qualification and pending output directories

Run [40067320046](https://github.com/KiaroSama/Numera-Wiz/actions/runs/40067320046)
on 949feccda6a2450e46d3bbb944452be2b439479b completed its entire real media
job successfully, including the new actual lost-response/restarted-owner SDK
journey. The test withheld both real accepted submission responses, kept the
same stdio process and durable request, then asserted one original receipt/job
across owner restart, unchanged root/principal and exact output bytes. The safe
report and JSONLs are in owner-media-evidence-linux artifact 12549757211,
GitHub-reported ZIP SHA-256
a564bf6101216568f6665a31d6a2225a6ac133d20498d885ea2c1a37393702c6.
This is observed test evidence; the ZIP/report has not been locally downloaded.
Its six exact hosted formatter diagnostic hunks are applied (format artifact
12550145850; GitHub-reported ZIP SHA-256
12690db7a3f789d68ae6f6f201a11cb7ebab60645ac2b9ae68127af017d64edf).
No crash, retired-version replay, migration or release gate is inferred.

New unqualified source adds frozen output-directory object identity and a held
directory stamp through preflight, staging, execution, publication and recovery.
The semantic optional field preserves historical missing-field hashes; fresh
execution requires a new review with the original parent identity. Fixtures
cover replacement and child changes, Unix preflight replacement, Windows live
namespace exclusion and actual media fresh review. See output-publication.md.
Global destination claims, handle-relative publication and crash/retention work
remain mandatory. No local compilation, tests, application/media or GPU execution
was performed.

Run 40067320046 subsequently finished all four native targets, WASM/lock, Chrome
and native-window interaction successfully; only formatting failed. Its exact
six diagnostic changes are applied. These results do not qualify the new
output-directory identity source added after that run.


## Original output directory checkpoint and pending global claims

Run [40068124936](https://github.com/KiaroSama/Numera-Wiz/actions/runs/40068124936)
on 791af2591dbcea9ad81783f065f78d46b1fdde1e finished all four native
test/Clippy/desktop targets, WASM/lock, the full actual media/CLI/official SDK/large
HTTP job, Chrome and native-window input successfully. This includes frozen
parent semantic/legacy checks, physical replacement/child-change assertions,
live Windows directory exclusion, Unix preflight replacement and actual media
fresh review after parent replacement. Only formatting failed; its 14 exact
hosted diagnostic hunks are applied. Evidence is in output-directory-ci62.json.
Its retained screenshots have not been personally inspected for this run.

New pending source adds data-root-independent user publication claims only after
render/verification, with deterministic multi-output stripe order, conservative
parent-wide alias exclusion, cancellable bounded waiting and a guard retained
through durable publication. Positive recovery obtains the same claims. The
namespace has a fixed bounded lock-file set and never deletes locked files.
Preparation has eight retained slots for stalled operations. Windows uses a
second audited known-folder/COM FFI helper and an ordinary output-name policy;
missing parents report TARGET_CHANGED. Real separate executable-copy and actual
engine fence/cancellation fixtures are added. See destination-claims.md for exact
scope and remaining interrupted-initialization, handle-relative, project-writer,
crash/multi-output/package/resource requirements. These source changes await CI.
No full task or release gate is closed. No local compilation/test/application/
media execution or owner GPU run was performed.


## Cross-root publication claim hosted checkpoint

Run [40069492408](https://github.com/KiaroSama/Numera-Wiz/actions/runs/40069492408)
on 14145ba3642042d2120304d860aef78be7235096 completed all four native
unit/integration/Clippy/desktop targets, lock/WASM, actual engine/CLI/official SDK
and large HTTP media, Chrome and Linux native input successfully. The real
separate-executable-copy claim test passed on all four native targets, including
cancellation and actual process-death unlock. The actual engine test proved the
claim is held at its fence, cancelled another verified attempt before its fence,
and independently verified the winner. Only formatting failed; its 43 exact
hosted diagnostic hunks are applied. See evidence/destination-claims-ci63.json.
No full T017/package/resource/GPU qualification is implied.

The native harness now additionally prints at most 256 KiB of its retained
Output details PNG as base64 for visual review when a local execution environment
is unavailable. This is bounded hosted-test evidence transport, not application
or MCP stdout. The screenshot remains in its ordinary CI artifact. The new image
transport awaits CI; no unseen image is credited as personally inspected.


## All-green claim and inspected native manifest checkpoint

Run [40071636236](https://github.com/KiaroSama/Numera-Wiz/actions/runs/40071636236)
on 9f33c8eccc546851b4929b33cf6eedea5b55c6cb completed every job successfully,
including formatting, all four native targets, WASM, actual media/transports,
large HTTP, Chrome and native input. Its bounded actual PNG was retrieved through
the native harness log and personally inspected. The Output details window shows
197983 verified bytes, the full wrapped SHA-256, job ID and manifest URI control;
the job row is Succeeded. Exact scope/artifact references are in
native-manifest-ci64.json. This is actual CI GUI evidence, not generated imagery
or a complete-product/package/GPU claim.

## Pending filesystem timestamp and numeric-input follow-up

New source adds typed new / preserve_best_effort / require_reviewed filesystem
timestamp policies to the same cleanup command and shared controls. Required
values are frozen in the semantic plan; native access/modification values use
exact signed epoch nanoseconds. A metadata stage runs after mandatory content
verification, records bounded immutable facts in the job transaction, and reports
best-effort warnings or required assertion failure before publication. Source
leases now remain live through metadata/publication and are checked after claim
waiting. Current job rights gate facts; scoped diagnostics omit private messages.
The new numeric UI parser rejects malformed CSV rather than executing a subset.
See file-times.md for semantics, tests and unqualified control variants.

The store reader envelope advances to version 2 so older readers cannot discard
these policies/facts on a rewrite. Version-1 roots are refused and preserved;
explicit stopped-root generation migration/rollback remains mandatory in T036.
Historical missing fields retain serialization/hash and prior meaning within
admitted history. App version, domain schema and store generation stay separate.
New native/actual copy-remux/CLI-SDK/privacy/legacy fixtures await CI. Full F08,
project/editor/effects, remaining utilities, profile/package/resource/manual/owner
and all other task-ledger obligations remain required. No local source build,
test/application/media execution or owner GPU run was performed.


## Filesystem timestamp hosted checkpoint

Run 40075785336 on 9e72769d35bef778f76b89c001be5978dd9ef239 passed
ordinary regressions on all four native targets, including exact timestamp
copy/publication, injected denial policy, numeric inputs and legacy-store
preservation. The complete actual Linux engine/CLI/official SDK/large HTTP and
Chrome jobs passed. Formatting and a single engine Clippy collapsible_if failed;
this revision applies all 53 exact hosted formatter hunks and the let-chain
correction. Native GUI was skipped by that prerequisite and is not credited.
See evidence/file-times-ci65.json. No migration, complete product/package/resource
or owner GPU gate is inferred. No local compilation or execution was performed.


## Pending held-directory publication

The shared copy/remux publisher now creates no-replace links relative to held
Unix staging/output directories, retaining journal-owned payload and proof links.
Windows retains its delete-excluding parent leases and atomic hard-link path.
Proof names must be single ordinary components; all existing output entries are
preserved. A deterministic Unix race fixture moves the parent after its final
check and proves an installed symlink cannot redirect publication. The actual
media fixture independently checks retained payload/proof objects and bytes.
See held-publication.md for exact durability and remaining recovery/retention
scope. These additions await hosted CI and do not close T017 or any release gate.


Run 40076950138 on 06166dea5a1310c870065d3f105c5ac56f491623 finished every
job successfully after the timestamp formatter/lint corrections. The actual
native PNG was personally inspected, including the timestamp selector, Succeeded
job and opened Output details dialog with 197983 verified bytes and full digest.
Scoped evidence is file-times-ci66.json. New required/new control variants, store
generation migration and complete product/package/resource/GPU gates stay open.
The held-directory publication source above is introduced after this green run
and requires its own CI; no local execution was used.


## Held publication checkpoint and selection report follow-up

Run 40078001423 on 6a1171838d203fcee14f0a3726b8b59047557bea passed all
four native test/Clippy/desktop targets, lock/WASM, actual engine retained-link,
timestamp, packet/tag and CLI/official SDK/lost-response journeys. The isolated
268435473-byte reader transfer used a measured 3456 KiB high-water mark. The
large owner HTTP test stopped before transfer at its obsolete one-retained-file
assertion; the new policy deliberately retains the recorded payload plus proof.
This revision requires the two exact owned name classes and their physical
identity with the published object, including after stream index cleanup. It
preserves the existing full SHA, current-rights/revocation, disconnect and memory
oracles. Its 14 exact formatter hunks are applied. Native/Chrome jobs were
skipped by media; see evidence/held-publication-ci67.json.

New canonical streams.clean.report loads/authorizes one explicit asset at a
time, uses the original shared resolver, and reports all resolved/skipped/rejected
candidates with original-index and case-insensitive unique summaries. Bounded
text/row/result admission fails rather than silently truncating. Native/browser
controls present paged tables and per-file details; edits invalidate the report.
New fixtures cover mixed foreign/absent disclosure, current path/command rights,
CLI and official SDK transports, actual native pointer/canonical completion and
actual Chrome pointer/network response. Both actual report images are retained
with bounded log transport for visual review. These source changes await CI.
Folder/batch plans, full F08, project/editor/effects, generation migration,
packages/resources/manuals and owner harness/evidence all remain mandatory.


## Selection report and complete media hosted checkpoint

Run 40078904727 on f4d6ff05336c9f3f5ecdd77571bb55c58d92851d passed
all four ordinary native suites, new report/rights regressions, locked WASM,
the full actual engine/CLI/official SDK/lost-response job and the corrected
large owner HTTP/revocation/disconnect-index cleanup test. Its Chrome report
button completed the actual canonical HTTP response before continuing through
Review/Run and byte verification. The actual report PNG was personally inspected:
one ready candidate and all three unique source/retained rows are visible.
See evidence/selection-reports-ci68.json. Formatting and the UI source-order
Clippy check failed; this revision applies all 38 exact hosted hunks and moves
the report implementation before its test module. The native report job was
skipped and is not credited. Original-index activation and large-page variants
still require their own journeys.

All 17 preserved standalone MuxCls module bodies have now been personally read,
with exact Git blob/source pins and individual interpretations in reading-ledger.
This does not claim complete embedded-variant body reading, rewrite support or
donor/package qualification. The immutable research archive is unchanged.

The hosted large HTTP fixture additionally emits at most 16 KiB of its existing
nonsecret report to its test log, making exact measured metadata review possible
without a local execution environment. It never emits credentials or application/
MCP stdout. This evidence transport addition awaits its own CI. All remaining
task-ledger work and release/owner gates remain mandatory.


## Native selection report and measured HTTP checkpoint

Run 40079710323 on d9ff1906c55e079138dbb22c54a06b972170ba04 passed every
functional job: four native test/Clippy/desktop targets, locked WASM, complete
engine/CLI/official SDK/lost-response/large HTTP, Chrome and actual native input.
Only formatting failed at one new harness println; its exact hosted hunk is
applied here. The real native Selection report and subsequent Output details
PNGs were personally inspected. They show the correct three unique source/
retained rows, one ready candidate, then a Succeeded job and 197983 verified
bytes with full digest. Escape, review and keyboard Run passed in between.
See evidence/selection-reports-ci69.json.

The bounded actual owner HTTP report is now personally observed from the
completed media log: 268633400 bytes, exact SHA-256
fe9acf90145760f86e3d5b1f0d16e39fb9976bb3136590850d6d1edea4f04a86,
35916 KiB owner high-water mark under the selected 131072 KiB ceiling. Live
job Read and bearer revocation interrupted at 3801088 and 3145728 delivered
bytes, respectively, with disconnect index cleanup. Report source
2145e8c4b99060e5d8a26f3dda7240d364721b84 is the compiled CI merge commit;
it is not relabeled as the branch head. Exact nonsecret report fields are in
evidence/artifact-http-ci69.json. This remains a Linux development boundary,
not aggregate R20 or full package qualification.

New pending source adds original-family MOV/MP4 MPEG-4 Part 2 ordinary-video
preservation profiles. Full exact packet/clock/extradata/side-data and authored
metadata checks remain mandatory. Source brands/vendor/defaults and tag limits
are admitted explicitly; unqualified stream/category/codec/stripping/chapter or
cross-family routes fail before media execution. Matroska-only language/duration
exceptions are scoped to Matroska. The human patch form exposes the canonical
stream-kind choices, including video. No-op extension casing remains a full
byte copy. Actual two-video MOV/MP4 fixtures remove the second track and set the
first title/language; they await CI. See original-container-profiles.md. All
broader container, full F08 and other task-ledger work remains mandatory.


## MOV/MP4 title diagnosis and pending correction

Run 40080655520 on 5bfce86e87e63dc37f6adc45623748aad1e8bdd6 passed
all four native test/Clippy/desktop targets, lock and WASM. Its real media fixture
reached MOV remux after the unchanged/case-extension copy assertions, then failed
the mandatory title equality before publication. No MOV/MP4 packet preservation,
remaining owner/HTTP or GUI result is credited. Its 24 exact formatter hunks are
applied. See evidence/original-container-ci70.json.

Pinned movenc writes track title into a name atom; pinned mov demux exposes it
as name. This revision maps only unambiguous MOV/MP4 stream name to canonical
title and retains exact raw tags in stream_details. Ambiguous name/title records
remain visible and incompatible in this output route. Prepared argv clears the
raw alias and explicitly writes unchanged canonical title when needed, including
MOV-source -> Matroska preservation. The independent fixture reads physical name
metadata and then re-registers/remuxes it while keeping title and changing language.
New units cover raw retention, Matroska isolation and dual-value non-merging.
These corrections await CI. No media, metadata, clock or publication oracle is
relaxed. No local source compilation or execution was performed.

README and human/CLI/MCP manuals now cover actual source reports, strict numeric
indices, timestamp policies/facts, report limits, fixed grants, store compatibility,
replay identity and the observed native/Chrome boundaries. Full manuals and all
remaining task-ledger obligations remain mandatory.


## MOV full preservation and MP4 vendor correction

Run 40081501150 on 3f45408576d72357908b35152439474a9e645641 completed
the actual MOV first cleanup and second re-registration/language-only remux,
including full packet/clock/codec/side-data/metadata checks and independent raw
name/title assertions. The execution trace reached the subsequent MP4 iteration,
which failed its initial vendor gate. The combined test is still failed; no full
media, MP4, owner/HTTP or GUI pass is inferred. Pinned mov_parse_stsd_video skips
ISO reserved fields and exposes vendor_id only for QuickTime. This revision
requires exact FFMP for QuickTime and exact absence for ISO MP4; the synthetic
profile fixture and an invented-vendor negative follow that actual contract.

Eight exact hosted formatter hunks are applied. New lowering also distinguishes
a current canonical title projection from a historical raw-name snapshot, so
legacy Matroska prepared arguments retain their prior semantics. The new unit
asserts both paths; all raw probe details remain intact. See
evidence/original-container-ci71.json. These corrections await their own CI.
Full F08, every other open task and product/package/resource/owner gates remain
mandatory. No local source compilation, tests, GUI or media execution was run.


## MOV/MP4 full media checkpoint and browser observation follow-up

Run 40082246721 on 0a4073d26b485e3fb87cf3ef321e73e7dc59f44b passed
the complete real media job: both original MOV and MP4 video-removal/title/language
cases, both second registration/remux title-preserving round trips, independent
raw-name/brand assertions, unchanged case-extension full byte copies, all packet/
clock/codec/extradata/side-data oracles and existing CLI/official SDK/lost-response/
large HTTP boundaries. All four full native targets, lock/WASM and the real
native report/Escape/Review/Run/manifest journey also passed. The actual native
report PNG was personally inspected. The Linux HTTP owner transferred 268633400
bytes with a 35852 KiB high-water mark; exact report/compiled merge identity is
evidence/artifact-http-ci72.json. Five exact formatter hunks are applied.

Chrome timed out observing the actual Selection report HTTP response; its cause
was not established by that run. The following harness retains at most 64 finished
network IDs across batches independently of event order, retries only the real
nonmutating report pointer input while no request has been observed and final
async form readiness may remain pending, and keeps the 15-second deadline.
Failure retains a bounded actual PNG and nonsecret request/attempt counters.
No domain handler substitutes for the input, no raw network headers/bodies are
written, and no Chrome pass is inferred. See original-container-ci72.json.

MOV/MP4-specific adapter/control variants and all broader container/codec/category
routes remain required, as do every other open task and product/package/resource/
owner gate. No local source build/test/application/media execution was used.


## Functional MOV/MP4 and browser observation checkpoint

Run 40083701422 on 9b53a9f33d69f8ad2357517ee5d45a59d01c7397 passed
every functional job: all four complete native targets, lock/WASM, complete
MOV/MP4 and existing actual media/CLI/official SDK/lost-response/large HTTP work,
real native controls and real Chrome report pointer/network response through
subsequent reviewed byte-copy output. The exact cause of the preceding Chrome
timeout is not retroactively claimed. Bounded completion-ID retention and
pointer retry preserve real input and the original deadline. Only formatting
failed; all four exact hosted diagnostic hunks are applied here. See
evidence/original-container-ci73.json.

This revision contains only those exact source-format changes and scoped
evidence/documentation. Profile-specific five-surface variants, broader
containers/codecs/categories, folder/batch work and every other open task remain
mandatory. Native/browser output Save As is still not implemented; current
controls inspect/copy the manifest URI and authenticated bytes already stream
through CLI/MCP/application routes. No local compilation, tests, GUI/media
execution or owner GPU run was performed.


## All-green original profiles and streamed client save implementation

Run 40085147422 on ca32eea45fd1a5894310e1f4084c9456647e5088 passed
all ten jobs, including formatting, four complete native targets, complete real
media and owner/SDK/large HTTP work, actual native and actual Chrome input.
Both report PNGs were personally inspected. The public repo, open draft PR and
unchanged main 80ec75ea5a97285276c4173534d1c73de02466ed were rechecked.
See evidence/original-container-ci74.json.

The following source introduces a bounded verified client artifact copy through
native UI/CLI and browser File System Access, with exact manifest/If-Match checks,
128 KiB writes, SHA-256/length verification, independent flushed native staging
reread, held-directory no-replace native publication and a separate observed
cancellation/publication fence. CLI actual media tests add full copy, collision,
digest mismatch and foreign-principal denial. Domain/platform tests cover
truncation, changed disk, cancellation, unknown-file preservation and late
collision. This new source awaits hosted compilation and actual save controls;
previous GUI manifest inspection is not relabelled Save As evidence.

No research files or task completion checkboxes changed. Complete F01-F15,
MuxCls/folder/batch, editor/project/DAG/preview/mixer/captions/effects/interchange,
remaining command/donor closure, retention/generation migration, packages,
resources, full manuals and matching owner harness/evidence remain mandatory.
No local build/test/GUI/media execution or owner GPU run occurred.


## Verified client-save functional checkpoint and actual UI qualification work

Run 40088110391 on 635ee48a3a943f4f04a6281074a48c94e2ec9002 passed
every functional job: four complete native regression/Clippy/desktop targets,
WASM and lock, complete media/owner/official SDK/lost-response/large HTTP,
and actual native/Chrome existing input journeys. New CLI actual saves passed
full byte equality, existing-target preservation, wrong digest and foreign-
principal denial. New domain/platform corruption, truncation, cancellation and
unknown-entry cases passed. The actual native Output details PNG was personally
inspected; its Save button is not relabelled an executed Save. All 46 exact
hosted formatter hunks are applied, preserving the public bearer-format source
literal where the diagnostic masked it. See evidence/client-save-ci75.json.
The actual 268633400-byte HTTP owner high-water mark was 35808 KiB, with live
revocation/disconnect cleanup; its compiled merge identity is retained in
evidence/artifact-http-ci75.json.

The next source adds native pointer/keyboard Save controls with independent
saved/source byte equality, real headed Chrome under Xvfb with a genuine OS
Save picker (no mocked handle), and actual 256 MiB-plus scoped CLI copy memory
measurement and partial-transfer SIGINT cancellation. These await their own
CI. Native copies also join the existing cross-root destination claim namespace
before their client publication fence; contention is a nonblocking typed error.
The browser Save button receives focus for keyboard access.

The native OS Save As picker, additional browser/platform and interrupted-client
cleanup variants remain unqualified. All previously open complete-product,
five-surface, package/resource/manual and owner-harness obligations remain
mandatory; no task checkbox or preserved research member changed. No local
source execution, GUI/media run or owner GPU run occurred.


## Client copy preparation failure and bounded follow-up

Run 40089645393 on 0d75fb8374c823a49b06a855ad47eb1dbe2309ae passed
all four complete native targets, WASM/lock, complete original MOV/MP4 media and
owner/official SDK/lost-response work. The new job-read-only large client copy
also passed full independent byte identity, positive HWM below 128 MiB and
owned staging cleanup assertions. Its exact HWM was not emitted before the
subsequent failure. The cancellation setup did not observe partial staging
within 40 seconds while the child remained active. Its exact phase is not
established. The rest of that media job and both GUI save jobs did not run.
See evidence/client-save-ci76.json; no full media/Save UI pass is inferred.

The source removes a redundant native manifest scan because the actual GET
already reauthorizes, performs the full server identity preflight and enforces
strong If-Match. Exact client length/SHA and independently reread native staging
remain required. CLI cancellation now spans initial manifest preparation too.
Preparation receives a separate 100-second bounded observation window and safe
phase diagnostics; the 20-second confirmed cancellation drain and 128 MiB
memory ceilings are unchanged. A successful large-copy checkpoint is emitted
before later assertions so a later failure cannot hide its measured evidence.
All 23 exact hosted formatter hunks are applied.

Manifests also add backward-compatible optional suggested_name (authorized
basename only), shared portable filename validation and native/browser picker
defaults. Unsafe/missing names fall back to a bounded artifact-based name;
parent paths and grants are never conveyed. New legacy/unsafe-name, CLI and
official SDK assertions await CI along with the control/cancellation follow-up.

All open complete-product/five-surface/package/resource/manual and matching
owner-harness obligations remain mandatory. No task checkbox or preserved
research member changed. No local compilation/test/GUI/media or owner GPU run
occurred. Work remains only on the public repo's review branch and draft PR.


## Large-copy and native Save checkpoint; Chrome observation correction

Run 40091314188 on 4b40f816f6846dc9e74ea3a7eee1e2c3b44a1d0d passed
four complete native targets, lock/WASM and the entire actual media job. The
new scoped CLI copied 268633400 bytes with independent identity, observed
26016 KiB HWM and 34610 ms elapsed. Partial SIGINT cancellation reached its
staging boundary after 20316 ms, confirmed drain and removed owned staging.
All following HTTP job-read/bearer revocation and disconnect cleanup assertions
passed; owner HWM was 36136 KiB. Full reports retain compiled merge
aab8a7d7a704dd8285cd5d8d702e5cc24a5f6ff6 and exact binary/components.
Actual native destination pointer/keyboard and Save pointer input produced
independently identical bytes with one producer job. Its saved PNG was
personally inspected. See evidence/client-save-ci77.json and linked reports.

Headed Chrome reached and visibly displayed the correct actual selection report,
but its observation deadline had request_seen=true, one pointer attempt and
16 retained loadingFinished IDs without a match. Its actual timeout PNG was
personally inspected. The exact missing event cause is not established; no
Chrome Save claim is made. The following runtime clears its timeout after EOF
and does not abort a fully consumed response. The harness reads only the actual
Chrome response for the observed UI request, requires correlation and the same
report assertions, and keeps its 15-second bound. No direct domain call or mock
file handle replaces actual input.

The next native journey also exercises the real rfd OS Save As picker under
hosted DBus/Xvfb. Pinned rfd 0.17.2 targeted SaveFile/default backend source was
inspected before selecting portal setup. Client cleanup additionally avoids
retry after ownership failure and removes the known Unix workspace through the
held destination-parent descriptor. A deterministic parent-rename/symlink
regression preserves the unrelated empty replacement and original payload.
All nine exact hosted formatter hunks are applied. These new changes await CI.

The completion ledger adds only an implemented_unqualified internal client-copy
record with scoped evidence. No release/work-package requirement is marked
complete. All full F01-F15/MuxCls/folder/batch, project/editor/effects/DAG/preview/
mixer/captions/interchange, command/donor closure, retention/migration, packages/
resources/manuals and matching owner-harness gates remain required. No local
build/test/GUI/media or owner GPU run occurred. Main/public/draft boundaries hold.


## Native OS picker observation, Chrome response tap and embedded-source closure

Run 40093194869 on a49054ee162246cacc14ff902c722e0dcfa08e5d passed
all four native targets, WASM/lock and the entire actual media suite, including
the new Unix redirect cleanup regression. The scoped client copied 268633400
bytes with observed 26016 KiB HWM; preparation before the cancellation boundary
took 45979 ms, independently showing why a 40-second setup bound was insufficient
on this hosted run. Confirmed drain, cleanup and all HTTP revocation assertions
passed. The exact compiled merge/binary/component report is artifact-http-ci78.json.

Both GUI jobs failed their new observations. Native typed-path Save passed;
the real OS picker opened and its screenshot was personally inspected. The
failure desktop image reports 197983 verified bytes saved, but the path ends
.mkv.mkv because the picker selected a stem rather than the entire name. The
independent expected-path oracle therefore failed and no full OS picker pass
is inferred. Both OS picker inputs now Ctrl+A after Ctrl+L before typing.

Chrome still displayed the correct report while recording a cancelled network
event; 141 debugger-body attempts could not recover it. That exact event cause
remains unresolved; Save was not reached. The next test-only bounded observer
records the actual canonical report HTTP response, forwards original status/
headers/body bytes unchanged and correlates it to the Chrome-observed real
pointer request. No handler invocation or mocked response substitutes for the
UI. The same 15-second bound, report assertions, actual PNG and independent
real-picker/save file oracle remain. Artifact/upload streams are untouched.
All 15 exact hosted formatting hunks are applied. See client-save-ci78.json.

Embedded MuxCls reading now covers all 17 module executable bodies and the
integration adapter: 12 bodies were fetched on both sides, Git IDs checked,
and proven character-identical to their personally read standalone counterparts
after removing one attribution comment. The other five embedded bodies and
the full ext00b adapter were personally read. The ledger distinguishes this
verified shared-body method from a fresh complete-body reading. The complete
standalone-vs-embedded patch was read too. It confirms embedded 127 launch/
capture failure, UTF-8 version decoding, returned aggregate/back semantics and
palette/log-path differences. No preserved research member changed and no
runtime Python/PowerShell/robocopy dependency was introduced.

Typed disabled/finite cleanup policies, full progress/discovery/batch/companion
work and all other full-product/five-surface/package/resource/manual/owner gates
remain required. No timeout/progress feature source has been added yet. No task
checkbox changed; no local build/test/GUI/media or owner GPU run occurred.


## Native OS Save As confirmed; headed browser desktop follow-up

Run 40096506818 on 1a7c3f8197ae21574af6a6cd9de3f26eb564782e passed
all four complete native targets, WASM/lock and the complete actual media suite.
Large scoped client HWM was 26304 KiB for 268633400 bytes, with confirmed partial
cancellation and all HTTP revocation/cleanup assertions. Exact compiled merge
bf0db43829886719f34f701e32a8a352a00942f1 and payload facts remain in
artifact-http-ci79.json.

The actual native typed destination AND genuine OS Save As picker passed
independent 197983-byte saved/source equality, retained one producer job and
closed normally. Its actual OS-saved PNG was personally inspected. Whole-name
selection fixed the duplicate-extension oracle failure without changing product
copy semantics. The internal completion record adds this scoped evidence only.

Chrome passed real report input/correlated canonical HTTP response, actual
report rendering, Review/Run/verified output and opened Output details. Its
actual manifest and pending-Save PNGs were personally inspected. Save pointer
input initiated a pending zero-byte client copy, but no visible chooser matching
^Save was found within 12 seconds. No whole-desktop image was captured in that
revision and the exact cause remains unknown; no browser Save pass is inferred.
The next hosted Chrome runs in a fresh DBus session inside Xvfb with desktop
portal/GTK packages like the successful native job, accepts Save/File/Choose
chooser titles and retains bounded root-desktop/window-title diagnostics on
failure. Real OS input, the independent file oracle and existing bounds remain.
One exact hosted formatter hunk is applied. This follow-up awaits CI.

Complete F01-F15/MuxCls/batches/companions, project/editor/effects/DAG/preview/
mixer/captions/interchange, command closure, retention/migration, portable
packages/resources/manuals and matching owner-harness evidence are still
mandatory. Typed timeout/progress and ordinary composable CLI expansion remain
design work, with no source yet. No local build/test/GUI/media or owner GPU run
occurred. Public/single-review-branch/draft/main boundaries remain intact.


## Ordinary typed CLI and observed Chrome chooser title

Run 40098707444 on 47830b118f2c6167c01608b4526b932eb35c4e71 passed all
four complete native targets, WASM/lock, complete actual media/CLI/official SDK
and large-copy/cancellation/revocation assertions. Native typed and genuine OS
Save As passed again. Personally inspected native Save PNG and Chrome root
desktop PNG show Chrome really opened its OS Save picker, with the title
"Warning: this site can see edits you make". The test title matcher excluded
that title; its saved-file oracle was not reached. This revision includes the
observed title and the exact four hosted formatter hunks. No browser Save pass
is inferred before the next actual file oracle succeeds.

New ordinary media/assets/streams/plans/jobs/artifacts/logs/discovery CLI commands
lower to the existing 28-command canonical port. Durable mutation commands
require an explicit retained scope/key and derive stable retry request IDs.
JSON documents are bounded and decoded strictly; paths receive the same current
canonical grants. The actual owner/media integration now exercises typed CLI
probe/register/report/plan/submit/manifest/chunk and separate-process retry
identities before its existing SDK, authorization and media assertions.
This source awaits hosted CI. No new domain command or permission is implied.
The manual and a complete keep-all intent example accompany it.

All full product, MuxCls/batch/companion/editor, timeout/progress, migration/
retention, package/resource/manual and matching owner-harness work remains
required. No full task checkbox changed; no local build/test/GUI/media or owner
GPU run occurred. Public/single-review-branch/draft/main boundaries remain intact.


## Explicit cleanup limits and actual copy stage progress

New source adds shared finite/disabled policies with strict integer-second
validation, a 1..604800-second finite range and owner-only disabled admission.
Cleanup planning freezes the probe/operation choices into optional semantic
fields; missing historical fields retain shape/hash and earlier interpretation.
Service checks current admission at review/submit/execute/publication. Remux,
staged-output probing and both streaming packet scans use the frozen policy.
New copies share one operation budget across writes and independent staging/
source verification, with checks between bounded synchronous calls and drained
I/O before return. Existing process ownership/reap behavior is retained.

Copy progress records actual per-pass bytes and elapsed time, with 200 ms
coalescing plus stage boundaries and a suppressed-sample counter. The service
persists only the latest bounded fact, publishes its normal invalidation event,
and exposes it through job views/lists to every adapter. UI rows show measured
stage bytes only while active. The shared UI and typed CLI --limits-file feed
the same canonical contract; a complete example/manual section accompanies it.
New hosted regressions cover invalid/nonfinite policies, immutable plan hashes,
owner-only disabled admission at submission, real full-byte copy progress and
drained copy timeout/cancellation. The actual CLI/SDK media journey additionally
asserts selected policy and final measured byte counts. This source awaits CI.

Constitution 1.0.1 explicitly reconciles the mandate's typed-disabled exception
with finite defaults. No archived research file or full-task checkbox changes.
Remux timestamp/ETA progress, deeper scan policies, aggregate batch accounting
and every remaining full-product/package/resource/manual/owner gate remain
required. No local build/test/GUI/media or owner GPU run occurred.


## Actual Chrome OS Save As and ordinary typed CLI confirmed

Run 40100432221 on d66fc711f72eb837e30b12a3e407e4f10748387d passed all four
complete native targets, WASM/lock, complete actual typed CLI/official SDK/media
and large-copy/cancel/revocation assertions. Both native Save variants and actual
headed Chrome genuine OS Save As passed full independent saved/source equality
for 197983 bytes, with one producer job and normal native teardown. The successful
browser/native PNGs were personally inspected. This closes the observed chooser
title harness issue at this Linux Chrome boundary only. All 22 exact hosted
formatter hunks are applied in this revision. New timeout/progress source above
awaits the next hosted compile/runtime evidence; no broader gate is inferred.


## Correct malformed test assembly before continuing remux progress

Run 40101879547 on af6fdc0baa75953c71425b9de7e1a9ee18182814 passed WASM/
lock and its initial actual engine/isolated reader phases, but native ordinary
checks rejected the supervision test at line 1: source assembly had concatenated
an absent cache value, producing literal undefined and omitting the four original
tests. This was an implementation-preparation error. The correction restores the
complete exact prior source from d66fc711f72eb837e30b12a3e407e4f10748387d
and retains the new fifth real finite/disabled cancellation test. All 41 exact
hosted formatter hunks are applied. No new policy/progress complete runtime or
GUI pass is inferred. This corrective source requires a fresh hosted run.
Additional remux-progress source is prepared separately and is not in this fix.
No archived member or full-task checkbox changes; no local execution occurred.


## Strict tagged policy correction and bounded FFmpeg remux reports

Run 40102429114 restored/compiled the complete supervision source, passed WASM/
lock and 32 domain regressions, but the deadline regression found that an
internally tagged unit disabled variant accepted an extraneous seconds field.
This revision deserializes it through strict struct variants without changing
the serialized public wire form. The same silent-field hole is corrected for
all/none selectors and keep/clear tag actions, with rejection/round-trip tests.
The failing regression remains intact. One exact hosted formatter hunk is applied.

New remux source reads actual -progress pipe:1 / -stats_period 0.2 output through
the common incremental process consumer. The parser bounds lines, block bytes
and key count, preserves N/A as unknown and retains only the latest block.
A 200 ms observer loop records exact reported clock/output counters and
coalescing; observer/authority failure requests cancellation and awaits the
owned process drain. A terminal progress block is not verification/publication.
The job/store/views/native/browser/CLI/MCP projections share the bounded facts.
The complete prepared argv participates in plan validation; old remux argv
requires explicit fresh review rather than an implicit stored-plan update.

Primary sources personally inspected were pinned FFmpeg doc/ffmpeg.texi
-progress/stats_period and fftools/ffmpeg.c print_report at
946fcce07b6dcd0331c8cc609192aeff5e1924f8. The source confirms underscore keys,
N/A counters, out_time_us (the legacy out_time_ms is also microseconds), copyts
progress-clock adjustment and the first-video output counter. No absolute
timeline/decoded-frame/ETA claim is inferred. A new hosted actual remux fixture
requires an uncreated destination during reports, final reported bytes equal to
the published file and independent expected two-stream/language assertions
after the existing complete engine preservation verification. This source
awaits hosted compilation and runtime evidence.

The complete donor copying test body was personally read and recorded; its
mocked robocopy/size/time assertions are not Numera OS or package evidence.
Full batch/companion totals, project/editor/effects/DAG/preview/mixer/captions,
command closure, retention/migration, package/resource/manual and owner-harness
work remain mandatory. No full-task checkbox/archive member changed and no
local source/media/GUI or owner GPU execution occurred.


## Four-target regressions pass; source-probe policy completion

Run 40103257764 on 472efde4ca2c43e7a24c7be5fadd87f31fcbd453 passed all
ordinary regressions on Windows, Linux, macOS ARM and Intel. Strict tagged
policy/selector/tag rejection, copy deadline/progress, actual finite/disabled
child cancellation, frozen hashes and existing regressions passed. WASM/lock,
actual engine preservation including the new remux-progress fixture, the
isolated large artifact reader and actual typed CLI/official SDK/lost-ack suite
also passed. Native lint stopped because the UI deadline helper followed its
test module. This source moves helpers and the corresponding domain progress
types before test modules and applies all 30 exact hosted formatter hunks.
Desktop/GUI/package qualification is not inferred after that failed lint gate.

The optional source probe_timeout now reaches standalone media.probe and
assets.register, including managed upload registration. It shares strict
finite/disabled typing, native-owner-only disabled admission and current
acceptance recheck. Effective source-probe policy is captured in the returned
probe/asset and later semantic plans. Historical absence stays absent. The
ordinary CLI exposes --probe-timeout-seconds / --disable-probe-timeout and the
actual media journey checks the chosen 30-second policy, separate-process
durable retry and scoped disabled denial. Identity I/O, request transports and
cancellation keep their independent bounds; no whole-command timeout is claimed.
This source awaits the next hosted run.

Full folder/batch/companion/replacement behavior, F01-F15, projects/editor/
effects/DAG/preview/mixer/captions/interchange, remaining command/donor closure,
retention/generation migration, packages/resources/manuals and the matching
owner harness remain mandatory. No archive or full-task checkbox changed.
No local source/media/GUI or owner GPU execution occurred.


The same ci84 actual large HTTP suite subsequently completed successfully:
268633400 bytes, observed client HWM 26268 KiB and owner HWM 31396 KiB,
confirmed partial-copy cancellation before publication and complete jobRead/
bearer revocation plus disconnect/index cleanup. Exact compiled merge
78cd2bbc07aca74f1917f25cf655ba487fbdacc1 and executable/component hashes
are retained in artifact-http-ci84.json. The actual remux-progress media
regression passed. These measurements remain scoped Linux fixtures, not full
aggregate R20 or package evidence. Native GUI was skipped after failed lint;
the browser job outcome remains to be inspected before recording its scope.


The ci84 actual Chrome journey also passed report/review/run/output inspection
and genuine OS Save As with independent 197983-byte saved/source equality and
one producer job. Its successful Save PNG was personally inspected, including
the new Execution limits control. Native UI was skipped after lint failure;
it is not counted as a pass. This revision now requires a fresh full hosted
run for the lint fix and source-probe policy additions.


## Separate completed probe audit from future execution semantics

Run 40104749530 on b2116a15995b9e095ac26d9e71ba9de857a38a69 passed all
four complete native regression/Clippy/desktop targets, WASM/lock, actual engine/
remux-progress and isolated large-reader tests. The actual owner/SDK parity
test then found distinct hashes for otherwise equivalent native-file plans:
the CLI's completed source probe used 30 seconds while the SDK used 120.
This exposed an incorrect inclusion of completed-observation audit in future
execution identity. The actual cross-principal parity assertion stays intact.

The correction retains the effective source-probe timeout in probe/asset/plan
review audit and excludes only that named field from the version-2 semantic
source projection. Observed stream/media content, identities, required rights,
selected paths and future execution_limits remain semantic. Invalid captured
policies still fail validation; historical absent fields/shapes remain intact.
The domain regression now explicitly requires equal hashes for this completed
audit difference. All 13 exact hosted formatter hunks are applied. The remaining
owner/HTTP/GUI steps were not qualified after the failure; this fix awaits CI.

Explicit bounded batch domain work has begun separately but has no handlers,
adapters or qualification yet and is not included in this corrective commit.
Full native folder/companion/replacement, F01-F15, project/editor/effects/DAG/
preview/mixer/captions/interchange, command closure, retention/migration,
packages/resources/manuals and matching owner harness remain required.
No archive/full-task checkbox changed and no local execution occurred.


## Ten-job policy/progress/source-probe run passes

Run 40105897346 on 5d9b1106f3725051b42c4aaf7e1492baf4271875 passed all
10 jobs, including formatting/lock/WASM, four complete native targets, actual
engine/typed CLI/SDK/lost-ack/large-copy/cancel/revocation and both actual GUI
journeys. Original cross-principal plan equality passes with different completed
source-probe audit budgets. Genuine native/browser OS Save As passed independent
197983-byte saved/source equality with one producer; both successful PNGs were
personally inspected. Exact merge/executable/component/report/artifact facts
are retained in ci86 evidence. Scoped observed client/owner HWM was 26300/31228
KiB for 268633400 bytes; no aggregate R20/package inference is made.

The repository was personally rechecked public; main remains
80ec75ea5a97285276c4173534d1c73de02466ed and PR #1 is open/draft with the
single implementation branch. Full product obligations remain mandatory.
Batch domain/store/service source is now being built on this green baseline;
no command is advertised or batch support inferred from unfinished source.

## Explicit batch composition ready for its first hosted check

Prepared six real canonical batch handlers using the existing cleanup planner,
individual job engine and bounded replay transaction kernel. Typed CLI adapters,
client-only wait, generated type schemas and explicit candidate documentation
are included. Atomic store regressions cover 64-member acceptance, writer-clock
audit, restart/replay/conflict, late rollback/retry and cancellation request state.
The new hosted owner_batch test uses two different actual media sources, mixed
Remux/Copy, typed CLI and both official SDK transports, retained packet/full-byte
oracles, partial failure exit 9, all-skip accounting, held-publication cancellation,
authorization denial and pagination. These are test sources, not observed passes.

This revision has not been compiled or executed. Shared GUI batch controls and
genuine batch input journeys follow immediately after backend/CLI corrections.
Directory/companion/replacement, full F01-F15/editor/effects, command closure,
retention/generation migration, packages/resources/manuals and owner harness
remain mandatory. The existing single-file GUI/save regressions remain intact.
Main and archived research remain unchanged; no release/full-task gate is closed.

## Shared batch UI and actual human input regressions prepared

First run 40115483799 builds WASM successfully. All four ordinary checks
found the same two test-only lint problems (unused ClientServiceExt and an
unused shared completion helper). The import is removed; the actual batch test
now separately inspects a completed child and compares its artifact size with
the group row. No lint suppression or weakened assertion was added. All 123
exact hosted formatter hunks are applied.

Shared Rust UI source now includes bounded media checkboxes, canonical output
suggestions, explicit rejected/unresolved policies, frozen Review and Run,
current per-child states/verified-success byte totals, cancellation requests,
history and authorized child/artifact inspection. Transport retry retains the
same mutation identity. Native and Chrome harnesses append genuine two-source
checkbox/Review/Run input after retaining the original single-producer Save
oracles. Each independently compares both outputs with their corresponding
sources. Coordinates and compiler/runtime results still await hosted execution;
none of these new source paths is counted as a pass.

Two more complete donor test bodies were personally read (app_flow and
processing_rules). They reinforce retaining probe failures and summing only
successful per-file changes; their patched tools are not media qualification.
The required directory intake manifest must retain failures before registration,
which explicit registered-asset batches cannot yet represent. All full product
requirements and the release block remain open.

The ci87 media job 120935770003 subsequently passed all actual engine,
isolated larger-than-memory artifact reader, new two-source batch, existing
typed CLI/official SDK/lost-response restart and larger HTTP copy/revocation
suites. The batch case ran 135.56 seconds and retained equal future hashes
across completed probe audit/principals, per-stream raw packet equality for
the remux, full byte equality for copy, stable receipt/member retry, explicit
partial exit 9, two no-output skips and two confirmed cancellations under a
held publication claim. Its exact compiled merge is
1a528d8a5082144f45293ef317e04aa50e5c63ad. Scoped client/owner HWM for the
268633400-byte copy was 26632/31888 KiB. Full facts are recorded in ci87 evidence.
All four ordinary targets still fail the same two test-only lint issues;
shared GUI batch and batch-specific lost accepted response/restart are next
revision sources, not passes. No full gate or research row is advanced.

## Batch source survives real SDK response loss and Chrome human input

CI88 on 7a51b68219436ac92efe149ce8193db3e62e5594 (compiled merge
934e32b32f65060950fbea15acad390260fa61ad) passes actual batch media and
the new official SDK lost accepted response/restart case: both automatic
responses are lost, then the original SDK replays the same receipt, group
and two child IDs after the owner epoch changes. Exactly two jobs/one group
and full per-source bytes remain. The existing single-job SDK restart case
also passes. Three complete ordinary targets (Linux, macOS ARM/Intel) pass,
including atomic64-member/rollback/cancellation regressions and Clippy.

Actual headed Chrome passes genuine OS Save with the preserved original
one-producer oracle, then genuine second-file intake, two checkboxes,
batch Review and Run pointer input. Both child outputs independently equal
their sources; final total producers are three. Saved and completed-batch
PNGs were personally inspected. The original199-coordinate clicks succeeded;
no speculative coordinate correction is applied. Exact scope and GitHub-
reported artifact ZIP digests are recorded in cleanup-batches-ci88.json.

CI88 still fails formatting (37 unique exact hosted hunks now applied),
Windows discovery owner startup at the unchanged20s bound, and independent
HTTP diagnostics setup. HTTP previously inherited its evidence directory
from the preceding owner_media suite; it now creates that directory before
its first use. Windows logs show one19.566s attach and a concurrent timeout
while four separate unoptimized interface cases launch multiple owners.
Independent interface cases are isolated next revision; the explicit
three-concurrent-frontends/same-root regression remains concurrent and all
assertions/product20s limits remain intact. This is a scoped test-isolation
mitigation, not proof of full startup performance or aggregate R20.

Native UI was skipped by that matrix failure. The next workflow still
requires the complete matrix but permits the Linux UI job to collect its
matching Linux executable evidence when a foreign platform fails; missing
Linux artifacts still fail its download. Every original actual test remains,
with independent owner/media/HTTP suites now parallel after the same source
component artifact. The actual hash verifier reports807 manifest members;
the earlier unsupported808 count in new ci87 evidence is corrected. No
archived file, support CSV, full-task checkbox or release gate is changed.

## Thirteen complete hosted jobs pass, including real native batches

CI89 (40118215359) on303524aff82fe6c40c0f6945a58d416d75b33213 passed
all13 jobs. Its compiled merge is5e70d0feec2995e8b424667239872182e72985f4.
Formatting/lock/WASM, all four complete native targets with Clippy and hash
verification, actual engine/memory, both owner transport suites, independent
large HTTP and both real GUI journeys are green. Windows discovery and the
explicit three-concurrent-frontends/same-root case pass with the unchanged
20s bootstrap bound. Independent HTTP copy/revocation passes after owning
its own diagnostics setup. These are scoped CI observations, not packaged
startup or full aggregate resource qualification.

Native and Chrome each pass actual second-file intake, two media checkboxes,
batch Review and Run pointer input, both verified child outputs and exact
independent full source/output bytes. Original typed/genuine OS Save As checks
retain their one-producer oracle before the batch. Both successful Save and
completed-batch PNGs were personally inspected on both surfaces. The actual
SDK batch loses both automatic accepted responses and recovers the same
receipt/group/two-member IDs after the owner epoch changes; exactly two jobs
and one group remain. The single-job lost-response case also passes.
Full facts and GitHub-reported ZIP digests are retained in ci89 evidence.

The shared batch view now replaces internal Debug formatting with human
action/state/timestamp/seconds labels; this presentation-only revision awaits
its own hosted check. No extra test mirrors that reversible text change.

The next required foundation is stopped-generation migration and older-reader
compatibility before adding intake/companion/project job kinds. The exact
migration and one-job-state-machine clauses were re-read. Current durable
records are plain JSON; schema2 is the raw meta/schema store marker, not a
per-record envelope. Pinned redb4.4.0 source confirms ReadOnlyDatabase cannot
repair an unclean database; migration design must protect the original and
perform repair only under the declared ownership/compatible generation path.
No migration is implemented or inferred from this design.

All folder/probe-failure/companion/replacement, F01-F15, project/editor/effects/
DAG/preview/mixer/captions/interchange, closure, retention, migration, standard
offline packages/resources/full manuals and matching owner harness obligations
remain mandatory. No full-task checkbox, support CSV or release gate is closed.

## Thirteen human-label jobs pass; generation foundations await hosted checks

CI90 (40120155167) on e0ed712d22ea7e993a7bd08fa10f2111fbb73c54 passes
all13 jobs; compiled merge72e29647b288e78251546e8d6e0f502fd9747121.
Both native and Chrome genuine OS Save and two-file completed-batch PNGs were
personally inspected. Actual SDK lost-response and independent HTTP reports
are retained with GitHub-reported artifact ZIP digests in ci90 evidence.

This revision introduces closed read-only inspection, transaction-leased
DatabaseSlot and root-lease/immutable-activation primitives. New safety tests
cover unchanged source bytes, exact values/receipts, live transaction refusal,
untouched empty/future stores, immutable history, stable replay identity and
reattaching the same Store to a closed copy. These are test sources, not passes.

The application remains on schema2/generation1 with34active commands.
No schema3 migration, old-reader floor, owned streamed backup, activation
recovery/adoption/rollback, retired-version replay or migration CLI/service
handler is advertised. Future domain drafts remain separate. Actual migration
continues next using ordinary durable owner scope/receipt semantics. Full
folder/probe-failure/companion/replacement, F01-F15/editor/preview/effects/DAG/
interchange, closure, retention/migration, standard offline packages/resources/
full manuals and matching owner harness remain mandatory. No full gate closes.

## Correct generation fixture protection and canonical closed-store inspection

CI91 builds WASM and passes actual core media, SDK batch/lost-response restart,
legacy owner transports, large HTTP and Chrome. Its new transaction-leased Slot
and the original store regressions pass. Ordinary store results are17/20 on
Linux,18/20 on Windows and15/20 on macOS. The three generation fixtures reused
an existing Unix temporary root with shared permission bits; the protection
check correctly refused it. They now create a fresh private data-root child.

The inspector also received noncanonical temporary-root aliases on macOS and
Windows. It now canonicalizes the explicit generation root once before taking
its existing physical DirectoryStamp, preserving the file-level alias guards.
Read-only/no-write, OWNER_BUSY, exact-receipt and raw-numeric assertions remain
intact. All54 exact hosted formatter hunks are applied. No security check is
weakened or suppressed. Linux executable packaging did not run after the store
test failure, so the native evidence job had no matching artifact; it is not a
native pass or an observed GUI failure. These corrections require fresh CI.

The full migration domain draft remains separate and inactive. All actual
canonical durable migration, source reader-floor, owned-copy, activation/
recovery/adoption/rollback, retired-version replay and old/new binary journeys
remain mandatory, as do the rest of the full product requirements.

## All20 store regressions pass across the four platforms

CI92 (40125719804) passes all20 store regressions on Linux, Windows and both
macOS architectures, including all new read-only inspection, live-transaction,
activation/replay-key and copy-attachment cases. Existing actual engine/media,
SDK batch/lost-response, legacy SDK/CLI, large HTTP and browser journeys pass.
Formatting/lock/WASM pass. Clippy alone found three unnecessary ReadableTable
imports: two local helpers and one test; ReadOnlyTable exposes those used methods
inherently in pinned redb4.4.0. This revision removes the imports without lint
suppression or assertion changes. Fresh full checks remain required. The native
job had no matching Linux executable because Clippy stopped that build, so no
native input pass is inferred for ci92.

No migration handler, schema upgrade or rollback is exposed. The retained domain
draft is separate from this correction. All full product obligations remain.


## Manifest-bound closed generation copies and retained legacy leases

The stopped-store copy primitive now reserves a bounded UUID workspace and writes
private source/role ownership facts before publication. It uses the existing
full-byte verified no-replace copy path, checks complete source and destination
record hashes/counts/namespaces, and writes a flushed completion proof. Resuming
requires the exact manifest and full file hash; an unrelated destination is
preserved. All copies are bounded by64GiB/50000records and16 retained workspaces;
space checks include64MiB margin. There is no automatic history eviction.

A Slot now retains prior generation locks across attachment switches until the
Store drops. This closes the live-owner stale-generation opening gap for old
binaries that only know generation1. Durable reader floors after owner exit,
actual migration acceptance/recovery/activation/rollback and application wiring
are still required; a copy primitive is not a completed schema migration.
New tests cover exact numeric/unknown fields, original signed receipt replay,
complete-copy restart, live-source refusal, unproven-file preservation and both
source/target locks after attachment. Hosted formatting and full CI are pending.


## Explicit owner schema2-to3 migration integration (hosted checks pending)

CI94 passes Linux/Windows/macOS Intel, core media, actual CLI/SDK transports and
lost-response batch, large HTTP, Chrome and native GUI. macOS ARM alone reports
OWNER_BUSY on the second completed-copy attempt; formatting also fails. This
revision applies the15 exact hosted formatting hunks, adds source/destination
lock diagnostics and explicitly unlocks RootLock on lease drop. The inherited
descriptor explanation remains a hypothesis until the repeated hosted test
passes; no flaky retry or weakened assertion was added. CI93's last SDK/native
jobs were cancelled by the next revision and are not recorded as green.

The application now holds a state-wide RootLease and resolves immutable
activation selection in both Service and native startup. Existing stores undergo
compatibility inspection before writable open. Dirty unknown files are repaired
only in a separately manifested owned probe; unsupported original bytes are
preserved. Codec2 and explicitly declared codec3 are admitted, distinct from
application and command versions.

Three owner-only canonical commands and their typed CLI paths are added:
maintenance.plan/migrate/inspect. Migration uses the ordinary scope/key/receipt
transaction kernel, not bootstrap. A verified immutable rollback image precedes
the atomic source reader-floor/intent/receipt commit. A separate complete target
is activated, preserving the same root/key and original receipts. Admission
excludes ordinary commands/credentials/intake during cutover and refuses active
accepted work; a pending accepted recovery keeps the owner in maintenance mode.
Recovery handles accepted/copy/activation interruptions using the original intent.
A reused complete copy must match its original physical hash and today's full
raw record snapshot, even if a redb reopen changed physical transaction pages.

All new store fault/replay/stale review and actual Service restart tests require
fresh hosted CI. No current pass is claimed. Generated schemas come from actual
Rust contracts. The full D6-J03 journey, adoption-aware rollback, legacy command
retirement, retention, all remaining F01-F15/editor/DAG/preview/mixer/captions/
interchange/closure, offline packages/manuals/resources and matching owner harness
remain mandatory. No task or complete-release gate closes from this slice.


## Correct allocator-only file size in migration review freshness

CI95 compiles the migration integration and passes core media, actual batch SDK/
lost response, large HTTP and browser. The actual Service migration regression
on Linux/macOS ARM rejects the unchanged source after review: redb's physical
file length can change across clean reopen/close without a raw key/value change.
Review freshness now binds the original complete raw record hash/count and codec;
the physical byte estimate stays visible in the reviewed plan, while acceptance
rechecks actual complete-copy space and the64GiB bound. Every input/receipt/
profile/job raw value remains hash-bound. A changed-record stale-review fixture
still requires rejection. No semantic freshness check was removed.

All49 exact hosted formatting hunks are applied. The production unused versions
import moves into the test module. Native/store qualification had not run after
the Service failure; no all-green result is claimed. Fresh full CI is required.
Adoption-aware rollback remains the next implementation, not an exposed command.


## All13 jobs pass the explicit migration integration in CI96

CI96 (40129735497) on d72937bb8b96936eb2665644dd53dd27288cc0e6 passes
all13 jobs, including all four native targets, formatting/Clippy/lock/WASM,
original archive verification, core media/memory, actual CLI/official SDK,
large HTTP/cancellation/revocation and actual native/Chrome Save and batches.
All four successful Save/batch PNGs were personally inspected again. All four
native targets pass24 store and30 Service regressions. The Service restart,
ordinary migration receipt, preserved pre-migration receipt and all three
injected migration boundaries pass. The repeated completed-copy macOS case passes
without assertion weakening. Complete facts and GitHub-reported ZIP digests
are in evidence/generation-migration-ci96.json; no ZIP digest is presented as
independently downloaded/hashed. This is development integration only.

The next change adds a transaction-bound adoption counter for new business
facts, including internal job/plan/intake writes and ordinary acceptance.
A matching receipt or rejected writer aborts that tentative counter update.
Replay-scope and ephemeral credential/control changes do not invent adoption.
The profile opener avoids an empty writer commit when all current policies are
already valid. A missing legacy guard means unknown rollback history, never
assumed zero; a declared but missing/invalid guard blocks writable access.

The owner also retains the legacy generation1 lock on selected-workspace
restart. A new actual typed CLI journey exercises scope, reviewed migration,
inspection, original receipt replay, real idle owner shutdown/restart, exact
migration retry and duplicate-object refusal across all native targets. It uses
a Unicode data filename while command/schema/help text remains English.
These changes require fresh hosted CI. No rollback command is exposed yet;
full old/new packaged application rollback/retirement/retention and all other
mandated product scope remain mandatory and no full-task gate is closed.


## Adoption and actual migration CLI qualification follow-up

CI97 passes the full Linux and macOS ARM checks, including the new actual CLI
migration/real owner restart and all transactional adoption/future-codec cases.
Existing core media, actual SDK transports/batches, large HTTP and Chrome pass.
Windows passes its four original interface cases but the new combined migration
journey hits its aggregate180second test deadline before the later store/Service
tests run. The long sequence included9 fresh CLI processes and2 natural idle
owner drains. This is an unqualified new functional journey, not a product
startup deadline pass or aggregate R20 evidence.

All28 exact hosted formatting hunks are applied. The actual new scope, plan,
migrate, inspect and exact migration retry remain5 real typed CLI invocations.
Unrelated original profile acceptance/replays and profile inventory use the real
protected owner HTTP endpoint with the same exact canonical request and current
protected runtime record, avoiding4 unnecessary executable-hash/bootstrap
cycles. Every original receipt/root/epoch/object-count/adoption assertion remains.
Safe command-ID-only per-step timing diagnostics are added. The functional
journey's total deadline is240seconds for these sequential steps and2 natural
drains; each process/request is still bounded at60seconds and the actual product
bootstrap remains20seconds. No scoped performance gate is widened or claimed.

Fresh full checks remain required. Adoption-aware rollback restoration and its
actual prior-binary qualification remain in progress, with no rollback command
exposed and all complete-product obligations open.


## Windows detached-owner stdio inheritance correction

CI98 passes Linux and both macOS full checks, native GUI, browser, media and all
existing SDK/HTTP suites. Windows's new timing diagnostics show its first scope
CLI returning only after20782ms, followed immediately by connection refusal on
the saved owner endpoint. Increasing the aggregate harness budget did not solve
this; the prior slow-sequence explanation was incomplete.

The pinned Rust1.99.1 Windows implementation defaults inherit_handles=true and
passes that directly to CreateProcessW. Its ordinary command path does not apply
a handle whitelist. Configuring null child streams does not suppress inheritance
of other already-inheritable frontend pipe handles. Source:
rust-lang/rust@1.99.1 library/std/src/sys/process/windows.rs,
blob0cff0fb7945c45076f4c95014d5b96c1b95162db. The owner's idle grace is15seconds.

Before starting a detached owner on Windows, the native adapter now clears only
HANDLE_FLAG_INHERIT on its current standard handles. The handles stay open and
usable by CLI/MCP; Command still creates the explicit null child streams.
An audited narrow Win32 helper checks every valid borrowed handle and fails
closed if inheritance cannot be cleared. This uses stable Rust plus the already
pinned windows-sys0.61.2, without nightly APIs, shell launchers or custom quoting.
The existing Windows console module feature is added; no package version changes.

The real migration CLI/HTTP journey remains the regression: immediately after
a captured CLI returns, its owner must still answer the protected request, then
real idle restart must preserve original receipts and state. Its aggregate
deadline is restored to180seconds; the per-step60second and actual product
20second startup limits are unchanged. Only the1 exact hosted formatting hunk
is applied. Fresh hosted Windows verification is required before calling this
symptom fixed. CI96 remains the latest completely green13-job baseline.

The full rollback controller/restoration/owned replacement work remains a
separate unexposed draft until its fault/adoption/receipt/legacy-binary tests and
all interface wiring are complete. No complete-product gate closes.


## Project state backend: reviewed four-target CI checkpoint

Source `b464e8183995e064f6610c615036e3d242a7a301` passed all 13 required jobs in
[run 43056099112](https://github.com/KiaroSama/Numera-Wiz/actions/runs/43056099112),
attempt 1. The commit check-run API confirms all 13 belong to that exact source
HEAD. The original 179 test identities/categories remain 131 unit and 48 async;
platform cfg selects the original applicable subset. See the scoped
[evidence record](evidence/project-core-43056099112.json) and
[project command guide](../manuals/PROJECTS.md).

Ten real shared project/sequence/clip/history handlers now provide revision-checked
state edits, atomic receipts/indexes/history, separate object/source authority,
UUID writer leases and bounded MVCC reads. Independent source re-review accepted
all five corrections: exact create history shape; affected unsupported/missing
reference semantics; retained-source branch headroom; byte-preserving zero-delta
no-change; recursive opaque duplicate-key rejection and atomic overlays. The
original lifecycle/receipt algorithms were preserved.

Four-target ordinary suites and Clippy passed the 512-source history branch,
schema3 failed-project adoption/clock/receipt rollback, linked video move/split/
group/lift/undo and actual read-ticket growth/30-second TTL/release assertions.
Real typed CLI and official SDK registered-media cases passed. Native/Chrome
cleanup/folder screenshots were downloaded/hash-verified and their readable
retained failure/companion views personally inspected; they are existing GUI
regression evidence, not project-workbench evidence.

The next gate runs actual prior `9a171e9`/current packaged executables through controlled
owner restarts, exact old/new raw records, migration/replay, adoption and retained
rollback proof. It has not passed yet. Shared project controls/catalog, portable
checkpoints, mixed audio/video linked variants, general compiler/decoded preview/
export, remaining utility/effect domains, standard offline FFmpeg packaging and
owner hardware qualification remain mandatory. No on-open repair of defective
pre-fix development project records or complete-version 1 claim is made.


## redb 4.5.0 source adoption (HOST qualification pending)

The workspace now pins released `redb` 4.5.0. The store's new-file path keeps its
exclusive `create_new`-opened native file and 8 MiB cache, passing that held file
through the stable `FileBackend` builder API. The lockfile records the registry
checksum supplied by the retained crates.io index evidence. No local Cargo
resolution, compiler, format, lint, test, package, or runtime command was run for
this source change. The published crate payload was not independently downloaded
or compared with the Git tag. Hosted resolver, four-target Clippy/format and the
existing store, platform, service, interface, package, raw-byte, GUI and all-13-job
gates remain pending; the current redb adoption is not qualified or release-ready.

## Standalone archive verification on `c6b21bf`

Linux x64, Windows x64, macOS Apple Silicon and macOS Intel each launched
through their bundled CPU component and exported the supplied one-second
sample as H.264. The archived application, FFmpeg, ffprobe, package sources,
sample and six agent configuration manifests matched the recorded identities.
Windows published its compressed package at 411,688,452 bytes.
[Linux](https://github.com/KiaroSama/Numera-Wiz/actions/runs/44520643602/artifacts/14529185757) · [Windows](https://github.com/KiaroSama/Numera-Wiz/actions/runs/44520643602/artifacts/14530160080) · [Apple Silicon](https://github.com/KiaroSama/Numera-Wiz/actions/runs/44520643602/artifacts/14528253378) · [Intel](https://github.com/KiaroSama/Numera-Wiz/actions/runs/44520643602/artifacts/14532701022)

Actual Chrome and Linux desktop input passed clip placement, Link and Unlink,
restoration of the same group with Undo and project reopen. The source media,
CLI, MCP and artifact HTTP jobs passed. The first Windows attempt reported a
filesystem error when the retained prior executable reopened the preserved
project after the new executable closed. The other three package lifecycle
journeys in that job passed. [Chrome](https://github.com/KiaroSama/Numera-Wiz/actions/runs/44520643602/job/135555727831) · [Desktop](https://github.com/KiaroSama/Numera-Wiz/actions/runs/44520643602/job/135572009458) · [CI attempts](https://github.com/KiaroSama/Numera-Wiz/actions/runs/44520643602)

## Package and media verification on `bf775d6`

Each of the four portable archives passed the embedded CPU FFV1 exercise and
produced the documented first H.264 export. Independent downloads matched the
archive digest, target executable architecture, FFmpeg and ffprobe digests,
matching sources, sample and six agent configuration manifests. The Windows
regression restored the existing project through the prior and current owner
processes on the first attempt. [CI and packages](https://github.com/KiaroSama/Numera-Wiz/actions/runs/44539126206) · [Windows evidence](https://github.com/KiaroSama/Numera-Wiz/actions/runs/44539126206/artifacts/14538798362)

The HEVC tests preserved all six original presentation times in MP4 and
Matroska. The registered sample edit matched all 6,588 original 5.1 PCM sample
frames in WAVE and decoded FLAC. The actual Chrome and desktop workspaces and
both official MCP transports passed. [Media report](https://github.com/KiaroSama/Numera-Wiz/actions/runs/44539126206/artifacts/14537983513) · [Chrome](https://github.com/KiaroSama/Numera-Wiz/actions/runs/44539126206/job/135621836372) · [Desktop](https://github.com/KiaroSama/Numera-Wiz/actions/runs/44539126206/job/135647881278) · [MCP transports](https://github.com/KiaroSama/Numera-Wiz/actions/runs/44539126206/job/135621836272)

## OpenTimelineIO track exchange

The OTIO workflow shares the existing revisioned edit, held source validation
and verified client document save. It covers one video or audio track on the
current project grid with cuts, gaps and explicit registered media bindings.
The existing owner media journey now exercises both track kinds, including a
one-sample audio cut, and checks digest rejection, Undo and Redo for the video
import. The scope follows the published OTIO v0.18.1 serialized schema. CD20
still includes the remaining interchange formats and project tools.
[OTIO schema](https://opentimelineio.readthedocs.io/en/v0.18.1/tutorials/otio-serialized-schema.html)

The reviewed FFmpeg Skill 3.15.1 update adds CI checks for regressions in
earlier fixes. Numera retains the original hosted test entry points and
keeps the prior CMX cut-list journey beside the new OTIO checks.
[FFmpeg Skill 3.15.1 changes](https://github.com/kajisho5/ffmpeg-skill/compare/5055a42...364f2d5210870987dacddfea887787038a6f54ac)

The exact `02e3c9f` Linux owner journey exported and reimported video and PCM
tracks through the real CLI. The OpenTimelineIO 0.18.1 adapter independently
decoded and serialized both documents. The audio cut retained one 48 kHz sample.
[Authenticated owner test documents](https://github.com/KiaroSama/Numera-Wiz/actions/runs/44592314954/artifacts/14566700352)

Final Cut Pro 7 XML uses the same atomic track placement and media identity
checks. Avid Log Exchange exports allowlisted metadata from selected registered
assets. Their hosted checks extend the existing owner journey. Which parts of
CD20 remain open is recorded in the completion ledger.
[Apple xmeml reference](https://developer.apple.com/library/archive/documentation/AppleApplications/Reference/FinalCutPro_XML/) · [Avid log specification](https://resources.avid.com/SupportFiles/attach/XpressSupplement_v5_0.pdf)

## Project track exchange and Slide

Final Cut Pro XML adds a primary-story codec with exact rational seconds and
explicit registered asset bindings. The external fixture and the two metadata
export templates validate against Apple's published FCPXML 1.10 DTD.
[Apple FCPXML DTD](https://developer.apple.com/documentation/professional-video-applications/document-type-definition)

Linked AAF and OMF use the interchange libraries pinned by FilmCraft. The owner
validates registered media before linking it, and FFmpeg retains all media
processing. The edit reducer implements Slide as a single linked-triplet
change and retains the middle clip's source window and duration.
[FilmCraft dependency update](https://github.com/storytold/filmcraft/commit/2c2570f41d69b25332302539b9f294530838ee68) · [craft-libs revision](https://github.com/storytold/craft-libs/tree/dc6adc3fbd9cf39e4a8210f94106a5b0c3e26e17)

The latest FFmWiz and MuxCls revisions update their Gitleaks handling. Numera's
main branch already contains the corresponding Gitlink handling via PR 4.
Their documentation supplies the owner's public donations link.
[FFmWiz revision](https://github.com/KiaroSama/FFmWiz/commit/b4968cafb3dcce15b1c4313763d74c9fd07748a6) · [MuxCls revision](https://github.com/KiaroSama/MuxCls/commit/1269bd71712466469d539fbf279432659ccaa6a2) · [Numera PR 4](https://github.com/KiaroSama/Numera-Wiz/pull/4)

The linked OMF 2 fixture follows the published Bento container and Avid
property definitions. It carries two cuts, three gaps and nonidentity
object reference keys. Its SHA-256 is
`cdcde89a6577d55830754b0d1b26b30c758786f99600ae49cf4106fe388da55c`.
[OMF interchange specification](https://www.cubase.it/wp/wp-content/uploads/2014/12/omfspec21.pdf)

On `4508d4a`, the hosted CLI wrote and reimported all three track formats. A
separate Apple DTD check validated the Final Cut Pro XML picture range, pyaaf2
read one 48 kHz AAF source sample between the expected fillers, and a separate
Bento 2.0 inspection resolved the OMF reference tables and the same sample
placement. The OMF fixture imported the two expected source intervals from
the independently authored document. The owner journey then failed setting
up the Slide source clips at a nonzero absolute stream origin. The fixture
now places within the declared window and uses Slip to select the relative
first frame before checking the Slide source handle.
[Hosted exchange documents and source fixture run](https://github.com/KiaroSama/Numera-Wiz/actions/runs/44633642890/artifacts/14583333347)

The project editor also adds an atomic clip lock for linked clips and
creation of nested bins with journaled Undo. Project inspection can search
bin names through the current authenticated snapshot and its existing page
budgets. The desktop, browser, CLI and MCP share the relevant project writes
and read projections.

The Apple Silicon packaging job reached its corresponding-source stage after
passing compilation and regression tests. GitHub's web patch endpoint rejected
the locked transfer bound for the second libsamplerate patch. The commit API
delivers the same patch with abbreviated Git blob IDs. The packager now
restores the pinned full IDs for both patches, verifies the original byte counts
and SHA-256 values, and retains the two web locations as alternatives. Both API
representations reproduced their original locked bytes independently.
[Apple Silicon diagnosis](https://github.com/KiaroSama/Numera-Wiz/actions/runs/44642160288/job/135977484537)

## Linux and Windows development verification on `fec3f05`

All 13 Rust CI jobs passed on the exact review head. The push secret scan
and all nine donor gates passed on the same source. The Windows and Linux
jobs each covered x64 and ARM64. These packages are development artifacts.
[Exact Rust CI](https://github.com/KiaroSama/Numera-Wiz/actions/runs/46954747904) · [Push secret scan](https://github.com/KiaroSama/Numera-Wiz/actions/runs/46954729345/job/143725675388)

The Chrome fixture placed two clips, linked and unlinked them, and exercised
Undo and Redo. Reopening the page retained the same browser principal and
project root. The Program segment rejected a stale revision and the Source
segment rejected a changed original before expiry. The packaged Linux X11
fixture exercised real timeline placement, cross-lane drag and Undo. The
scoped CLI and both MCP transports reached the same move and Undo geometry
on distinct test projects.
[Chrome](https://github.com/KiaroSama/Numera-Wiz/actions/runs/46954747904/artifacts/15646183835) · [Packaged X11](https://github.com/KiaroSama/Numera-Wiz/actions/runs/46954747904/artifacts/15650153102) · [Machine receipts](https://github.com/KiaroSama/Numera-Wiz/actions/runs/46954747904/artifacts/15648232992)

The owner batch passed MP4 cover removal and replacement on the admitted
video-only and video/audio fixtures. It matched the timed media packets,
stream metadata and exact replacement art. It also compared decoded pixels
for Channel Arithmetic XOR through typed CLI and Block Below through stdio
MCP. The HTTP artifact test passed exact verification of a 268,633,400-byte
transfer, cancellation and live revocation within separate 128 MiB owner
and client memory ceilings.
[Owner batch](https://github.com/KiaroSama/Numera-Wiz/actions/runs/46954747904/artifacts/15647307031) · [HTTP transfer](https://github.com/KiaroSama/Numera-Wiz/actions/runs/46954747904/artifacts/15654099348)

The acceptance ledger still has open scenarios, including physical Windows
GPU work and the protected qualification and release workflows.

## Gap navigation, generated alpha and launcher checks on `458c50c`

The scoped typed CLI and official stdio and HTTP MCP fixtures returned the
same exact timeline gap. Service and shared GUI controller tests passed on
all four targets. Strict lint flagged an unused placement result in the test
fixture. The fixture now also checks the accepted placement revision and ID.
The straight-alpha engine tests verified both layer orders, FFV1, PNG and
monitor pixels. A separate scoped fixture matched the CLI and stdio PNG and
monitor. These runs leave painted gap and alpha controls and HTTP alpha open.
[Owner transports](https://github.com/KiaroSama/Numera-Wiz/actions/runs/46973446161/job/143806366174) · [Engine media](https://github.com/KiaroSama/Numera-Wiz/actions/runs/46973446161/job/143796872924)

In a separate Ubuntu guest, two packaged Linux x64 launchers kept the same
owner and scoped receipt after the first closed. A port conflict disclosed
only the active loopback endpoint, issued no credential and allowed the
owner to close about 15 seconds after the last launcher. The preceding
package left that owner running for about 105 seconds in the same check.
A deliberate group-readable token directory was denied. The ordinary hosted
fixture now uses a protected token directory.
[Packaged executable](https://github.com/KiaroSama/Numera-Wiz/actions/runs/46973446161/artifacts/15657863517)

The Linux ARM64 producer requested the exact corresponding source for
Ubuntu expat `2.6.1-2ubuntu0.7` after it left the live source index. The
historical ARM64 lock pins the three files from the signed Noble Updates
snapshot. The existing x64 source lock remains unchanged.
[ARM64 package job](https://github.com/KiaroSama/Numera-Wiz/actions/runs/46973446161/job/143796872940)

## Picture-effect paste and packaged agent setup on `bf96435`

All 13 Rust CI jobs and the push Gitleaks scan passed on this review head.
The picture-effect fixture added a selected effect through native-owner stdio MCP,
obtained a fresh target effect ID, then replayed the same accepted request
from the typed CLI. The new PNG's decoded RGBA matched the independent oracle.
The painted paste interaction and HTTP MCP paste remain open.
[Exact Rust CI](https://github.com/KiaroSama/Numera-Wiz/actions/runs/46989214254) · [Picture-effect fixture](https://github.com/KiaroSama/Numera-Wiz/actions/runs/46989214254/job/143858896416)

The Linux x64 application from the verified archive generated a Generic
client configuration. The official stdio SDK used that configuration, refused a valid input outside
the read grant, and obtained a verified CPU export. The typed CLI and both
artifact read routes matched the 3,052 output bytes. The test retains the
exact package upload, producing and observing attempts, and application digest.
[Packaged agent and native reports](https://github.com/KiaroSama/Numera-Wiz/actions/runs/46989214254/artifacts/15668695698)

The Linux x64 development executable also passed the two-launcher lifetime
fixture. Closing one launcher preserved the scoped durable receipt. The
conflict gave the active loopback endpoint, issued no other credential and
the owner drained within 35 seconds. Painted browser reattachment still has
its own acceptance scope.
[Two-launcher evidence](https://github.com/KiaroSama/Numera-Wiz/actions/runs/46989214254/artifacts/15664474275)

## Development packages for Linux and Windows on `bf96435`

All four archives passed native CPU FFV1 first launch and exported the
shipped sample with H.264. Linux x64 and ARM64 wrote 3,052 and 3,053 bytes.
Windows x64 and ARM64 wrote 3,053 and 3,059 bytes and were unsigned.
Independent inspection verified the GitHub archive digests, each platform
architecture, the embedded logo, FFmpeg and ffprobe, and corresponding
source archives. The Linux ARM64 bundle used the signed historical
expat source archive. These results cover development packages and CPU
quickstart checks. Release publication and the owner's GPU run remain open.
[Linux x64](https://github.com/KiaroSama/Numera-Wiz/actions/runs/46989214254/artifacts/15665366692) · [Linux ARM64](https://github.com/KiaroSama/Numera-Wiz/actions/runs/46989214254/artifacts/15664793251) · [Windows x64](https://github.com/KiaroSama/Numera-Wiz/actions/runs/46989214254/artifacts/15666347374) · [Windows ARM64](https://github.com/KiaroSama/Numera-Wiz/actions/runs/46989214254/artifacts/15668154939)

## Painted gap controls and paired HTTP alpha on `ac72b45`

Chrome, native source and the packaged Linux desktop each clicked
**Next sequence gap** and displayed the resulting 1-second playhead. On the
second lookup, sparse text recognition missed the focused button. The
retained screenshots show the button and its outline. A second scan using
the same runner's Tesseract in block mode located both exact button labels.
[Chrome failure](https://github.com/KiaroSama/Numera-Wiz/actions/runs/47003080893/job/143910272075) · [Native source and packaged failure](https://github.com/KiaroSama/Numera-Wiz/actions/runs/47003080893/job/143926149494)

A separate Ubuntu guest ran the verified Linux x64 development package with
an empty executable path and loopback networking. The actual browser
pairing granted a one-use exchange. At sequence revision 3 and 1/4 second,
the canonical HTTP monitor returned 160 × 90 RGBA and the PNG export
contained 64 × 48 pixels in 198 bytes. Independent decoding matched every
pixel to RGBA `[128, 0, 127, 255]`. Both operations refused a stale revision
and an unauthenticated request. The painted Chrome alpha workflow has its
own acceptance checks.
[Verified Linux x64 package used in the guest](https://github.com/KiaroSama/Numera-Wiz/actions/runs/47003080893/artifacts/15670809967)

## Channel arithmetic component verification

FFmpeg 9.0.2 evaluated the expressions from `b1f9ff4` for all 13
channel arithmetic operations. An independent integer oracle matched
all 65,536 input and operand pairs per RGB channel and operation. Every
alpha byte matched its original value. The standalone run covers the
filter arithmetic. The owner media fixture also defines 26 production
monitor cases for hosted verification.
[Arithmetic expressions](https://github.com/KiaroSama/Numera-Wiz/blob/b1f9ff4b460eac8976d57175106061a716855181/crates/nw-engine/src/media/picture_effects/arithmetic.rs)

## Hosted timeline and paired browser checks on `b1f9ff4`

The Chrome, native source and packaged Linux journeys each clicked the two
forward gap controls and the previous control. Their screenshots showed
playheads at 1, 3 and then 1 seconds. Each action completed its owner query
without changing project history or starting a job. The Chrome receipts
include the full canonical gap selection and bounds.
[Chrome](https://github.com/KiaroSama/Numera-Wiz/actions/runs/47015419338/artifacts/15678368393) · [Native](https://github.com/KiaroSama/Numera-Wiz/actions/runs/47015419338/artifacts/15679366586) · [Packaged native](https://github.com/KiaroSama/Numera-Wiz/actions/runs/47015419338/artifacts/15679312010)

The paired browser HTTP check completed the generated straight-alpha
monitor and 198-byte PNG export. Its receipt records the exact pixels and
the stale and unauthenticated request refusals. Painted alpha preview
continues to have its own acceptance work. The same commit passed the
push Gitleaks scan. The four architecture jobs reported a shared
through-edit gain assertion and a deprecated test input. The CLI/MCP
fixture reached the snapshot lease limit.
[Rust CI](https://github.com/KiaroSama/Numera-Wiz/actions/runs/47015419338) · [Push Gitleaks](https://github.com/KiaroSama/Numera-Wiz/actions/runs/47015412286/job/143943545984)
