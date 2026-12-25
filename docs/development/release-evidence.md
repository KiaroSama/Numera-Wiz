# Release evidence transport

Run `initial-release.yml` on `main` with `publish=false` and the successful
Rust CI push run ID. The `numera-release-candidate` artifact retains the four
portable packages, verification manifests, corresponding source archives,
checksums and `candidate-manifest.json`. The SHA-256 of the manifest bytes
identifies the candidate. The Windows x64 owner target identifies the exact
application executable and the compact, sorted JSON component manifest
(`jq -eSc '.component'` of its portable verification manifest, including its
trailing newline).

The same run retains `numera-candidate-package-smoke` with the four native
package observations for the CPU quickstart portion of `D6-J01`. Each entry
identifies the exact CI attempt and artifact, candidate archive, verification
receipt, embedded tools, and reviewed CLI export and output checksums.
Each observation also records the three packaged Numera and FFmpeg notice
checksums after comparing their bytes with the pinned source. It verifies the
matching FFmpeg source TAR against the candidate size and checksum.
On both Linux architectures the smoke command starts the application with
spaces and Unicode in the executable and data paths. It uses an empty helper
search path and verifies the installed media executables against the same-run
component and first-launch receipt. The Linux x64 verifier also checks that
startup restores one damaged embedded executable from the packaged bytes.
It checks the existing project, accepted job, and exported artifact after
restart. The candidate records this result against the same executable,
FFprobe, export plan, and retrieved output. The Linux x64 row reports
`not_recorded` when the verification receipt predates the repair check.
The full `D6-J01` journey remains unresolved.

The protected candidate job retains `numera-protected-package-intake`. It
authenticates the manifest and package-smoke archives from the same successful
initial-release producer job. The report links each of the four observations
to its original CI attempt, named package and upload steps, and artifact
digest. It records the observed scope and keeps `D6-J01` unresolved.

The same protected job retains `numera-protected-capability-cases` for
`A:F14-C` and `A:F14-D`. The hosted Linux x64 CLI clears the exact component
namespace and preserves the two unrelated files. The same journey records
two software FFV1 stages and zero GPU preparations during a forced component
refresh and CPU-only MPEG4 review. The report checks the
raw archive from the exact successful main CI attempt and records separate
inputs and receipt digests for each case. The job prepares the two required
case keys and input digests from the candidate manifest, the pinned Annex A
and the fixture sources before it reads the observations. Both observed rows
must match the corresponding required case. The job keeps the requirements
in `numera-protected-required-capability-cases`. `D6-J01`, Windows and owner
GPU qualification still require their own evidence.

The candidate run retains `numera-client-track-lanes` after the exact Chrome
and packaged Linux X11 jobs pass. It checks five acknowledged edit and undo
observations, the captured timeline geometry before and after both undos,
and hashes of the rendered screenshots. The native record is bound to the
candidate executable. The Chrome record identifies the WASM asset the
hosted test actually loaded. The source command rows retain unresolved
surfaces and the artifact carries partial evidence only.

The owner can dispatch `candidate.yml` on that same main commit with the
unpublished candidate run ID. It retrieves the small manifest from the
verified run and builds `numera-qualify.exe` on the hosted x64 Windows runner.
The `numera-owner-hardware-preflight` artifact contains the executable,
candidate manifest, CPU fixture corpus, and an identity manifest. The run
summary provides that manifest's SHA-256.
Configure the `owner-qualification` deployment environment before dispatch.

The protected candidate job retains `numera-browser-forward-match-frame-observation`
after the same-source Chrome and WebAssembly jobs pass on `main`. It links
the candidate manifest, exact CI attempt, browser receipt, and WebAssembly
checksum. It retains the Chrome screenshots taken before the toolbar click
and after the source monitor paints. The three read-only requests preserve
the project revision, edit history and existing jobs. This covers the original
video stream at zero presentation time in Chrome on Linux x64. Nonzero and
variable-rate source mapping, native interaction and release qualification
still require separate proof. Use a successful main push with both producer
jobs completed in the same attempt.

The bundle also retains `owner-qualification-inputs.json`. Its protected
manifest pins the expected input digest for the packaged Windows CPU
reference. That digest covers the exact application, profile, harness and
prepared H.264 fixture, including the independent decoded reference. It also
covers the source-owned software encode settings, presentation ticks and
pixel fidelity bounds. The owner harness and protected importer both verify
the prepared inputs before relying on the resulting receipt. The runtime
command plan has a separate digest.

The current bundle records 14 prepared inputs under `product_plan_preparation`.
They cover desktop startup with a CPU baseline, a standalone CPU reference,
required-GPU refusal, five first-frame NVDEC routes, and fixed H.264, HEVC Main8,
HEVC Main10, and AV1 Main at 8 and 10 bits for NVENC. The NVDEC inputs bind
the source fixture,
reviewed graph and strict decode settings for H.264 8-bit, HEVC Main 8-bit,
HEVC Main 10 and AV1 Main at 8 and 10 bits. The V2 summary stores the shared
scope and `owner_run_pending` status once while retaining each case ID and
input digest. The 16 KiB archive limit covers both formats. The manifest lists
the seven remaining inputs under `unresolved_product_input_ids`.

The lifecycle preparation binds the exact long contender manifest and the
fixed short H.264 source to the existing owner contention, cancellation and
re-admission recipe. It issues one pending input. Actual GPU execution and
its protected report remain separate.

Both AV1 Main recipes use a test qindex of 128. The packaged CPU fixtures
verify each depth's independently decoded horizontal mirror on all six
presentation ticks. Packaged AV1 NVENC execution and codec-specific lossy
acceptance still require verification.

The protected Windows x64 candidate job also runs this CPU-only reference on
the verified package and prepared H.264 fixture. It retains
`numera-candidate-hosted-cpu-reference` with the candidate and bundle digests,
the reviewed plan, actual output and clock, independent pixel comparison,
elapsed time and private owner Job closure. The hosted result covers one
Windows x64 CLI case on GitHub's runner. Owner device qualification and the
release gate require their own evidence.

The same hosted receipt records strict H.264 NVENC profile refusal against the
verified HEVC fixture, with typed source, settings and unavailable-device
controls. It checks empty job and artifact inventories, unchanged media and
native owner closure.

The desktop baseline recipe binds the native window and CPU reference to
the exact packaged candidate. It pins both input and recipe digests and requires
distinct private owner roots and the version 2 preflight. A separate renderer
readback recipe records dimensions and a buffer digest after the owned launch
closes. The complete desktop startup and CPU result still requires the protected
owner run and report import.

On the Windows x64 owner PC, use the single verified download-and-run command.
[Owner GPU preflight in PowerShell](owner-hardware-invocation.md)

This preflight observes the application's CPU FFV1 and H.264/HEVC NVENC
round trips. For H.264 8-bit, HEVC 8/10-bit and AV1 8/10-bit, the application
registers and renders a preview from the pinned input. The exact embedded
FFmpeg independently decodes each fixture using software and explicit CUDA
frame download. The preflight verifies codec, cadence and color metadata,
compares all decoded bytes against the candidate CI reference, and requires
the CUDA-only filter to reject software frames. A bounded H.264 component
case decodes and mirrors the picture on CPU, explicitly uploads NV12 frames
to CUDA, and encodes with NVENC constant QP 18. It checks color/cadence and
compares all six decoded frames against the independently mirrored source
using a per-frame squared error limit and a per-sample error limit. The
strict device control must reject absent CUDA ordinal 1 without an output.

Two paced runs read the pinned H.264 fixture through independent, read-only
seekable inputs. Both must report encoded frames before the native Windows
supervisor cancels one. The harness requires a closure receipt for each Job
before discarding the canceled process's private output. It checks 120 packets
from the completed control and compares its first six decoded frames against
the mirror oracle. This tests overlap between component processes. Application
GPU admission and queue behavior remain pending.

The accompanying monitor queries the selected NVIDIA device before, during,
and after the overlap and samples the lengths of the two staged files. Each
memory reading must match the device UUID and reported capacity from preflight.
The UUID stays local. The report keeps device-wide usage and the separate
Windows FFmpeg peak pagefile counter. Per-process VRAM and whole-process-tree
RSS remain unmeasured by this case. Missing or mismatched device readings
leave the resource case unexercised.

The optional `owner-wddm-local-memory-observation.json` records Windows
local-segment usage for the still-active, owned FFmpeg control after the
other process has closed. A successful record binds the observation to the
verified candidate, preflight receipts, executable, fixture and NVIDIA
device. Version 2 also records the process-local budget, its current
reservation, the amount available for reservation, and the observed slack or
overage against that budget. Version 1 records usage only. Both describe a
single observation. Driver allocations, device-wide capacity and peak usage
require separate measurements. The diagnostic records when the sample is
unavailable. If the observer's Windows Job cannot close, the supervisor
withholds closure for the whole control run.

A separate native owner
exercise runs the reviewed CPU export route, attempts cancellation while a
second accepted job is active, checks completed-output preservation, and
rejects the unsupported compute request through the canonical command.
When the second job completes before cancellation, the active-cancel case
reports that it was not exercised. The product's GPU render, strict policy,
fallback and device-budgeted job cases remain pending.

The harness also attempts one review of the packaged application's fixed
H.264 NVENC profile using the same six-frame input. It checks the reviewed
device, media components and command before any submission. If submission
is admitted, it verifies the published artifact and compares decoded frames
against the pinned mirror reference. The separate
`owner-application-nvenc-observation.json` records that profile's status.
The protected bundle prepares the input for `application_nvenc_h264_8bit`
from the exact candidate fixture, CPU-decoded reference and fixed encode
recipe. After the packaged job and the reference match, the observation
includes the prepared product input digest. The report retains supplemental
scope and `qualifies_release: false`.

The protected candidate uses its H.264 and HEVC Main10 fixtures to verify
the software HEVC Main8 and Main10 mirrors and all six presentation ticks.
The Main10 check compares decoded little-endian samples with an independent
mirror and checks for precision an 8-bit conversion would discard. Each
versioned input pins its source fixture, typed NVENC encode settings and CPU
mirror digest. Historical bundles retain their supplemental inputs. Both
NVENC recipes still require a packaged run on the verified owner device and
a codec-specific lossy quality comparison.

The reviewed profile caps the software decoder at 2,073,600 pixels and the
filtergraph at eight buffered frames. It sets four for the requested NVENC
surface count, zero for the B-frame and lookahead options, and three for the
output delay. FFmpeg and the driver can adjust effective encoder buffering.
Before publication, the decoded-frame check requires the reviewed raster and
sample aspect ratio, progressive 8-bit YUV420, and limited-range BT.709 on
each source and output frame. Dropped frames or shifted decoded presentation
timestamps fail verification.

The Windows x64 FFmpeg build ships the exact observation patch, upstream
archive and signed NVIDIA header source in the matching corresponding-source
TAR. Open `owner-nvenc-reviewed-component-observation.json` beside the private
owner preflight reports. A verified six-frame encode records the bitstream
buffers FFmpeg created and its output queue depth when it has one complete
diagnostic. Missing or incomplete diagnostics report `not_measured`. The
device-wide free and total memory sample precedes the native launch request.
If the device query fails, the report shows `unavailable`. An unverified
encode reports which stage failed using a fixed description.

The owner run is still required. Driver-internal allocations, peak memory and
capacity reserved for an application job need separate evidence before opening
application admission.

### Import a completed hardware preflight

The same PowerShell command writes `owner-preflight-receipt.json` and
`owner-preflight.json`. Review both before sharing them. Keep their exact bytes
so the printed receipt SHA-256 continues to identify them. The harness keeps
runtime paths and detailed failure diagnostics out of these files. New runs
store the same invocation ID in both version 2 files. Older version 1 files
remain valid when reviewed as a pair.

On a separate evidence branch, place the two files under
`.github/owner-preflight-evidence/<candidate_sha256>/`. The repository owner
dispatches `owner-evidence.yml` on the same main commit as the candidate and
the protected preflight bundle. Supply those two run IDs, the reviewed evidence
commit and the printed receipt SHA-256. The workflow compares the actual
candidate and bundle artifacts with the checked-out case policy, fixture bytes,
device report and receipt. The base import retains the bounded
`numera-owner-preflight-observation` artifact, including real failed or unrun
cases. The import does not qualify application GPU execution or release.

To import the separate packaged lifecycle observation, review
`owner-application-nvenc-lifecycle-observation.json` and put its exact bytes
beside the preflight receipt and report in the same evidence commit. Supply
`PackagedLifecycleObservationSha256` from the PowerShell output as the optional
`lifecycle_sha256` workflow input. The protected import authenticates the two
fixture sources, the packaged program and helpers, the measured device and
both preflight digests. A passed observation additionally requires the typed
busy, cancellation, native closure and output verification records. It retains
`numera-owner-packaged-lifecycle-receipt` as a completion-neutral receipt.

To import the separate packaged CPU-only reference, review
`owner-application-cpu-reference-observation.json` and put its exact bytes
beside the preflight receipt and report in the same evidence commit. Supply
`CpuReferenceObservationSha256` from the PowerShell output as
`cpu_reference_sha256`. The protected import retains
`numera-owner-packaged-cpu-reference-receipt` only after verifying the exact
Windows candidate, fixture, software encode, output clock and pixel comparison,
and private owner Job closure. The receipt binds that observation to the
candidate-issued CPU input digest and covers this single Windows x64 CLI case.
Release qualification is checked separately.

When both desktop and CPU observations pass, the harness also saves
`owner-application-desktop-cpu-baseline-observation.json` in the local
receipt directory. Review that manifest and the original native window and
CPU reference reports it names. Place the three exact files beside the
preflight report and receipt in the same evidence commit, and pass the
manifest's SHA-256 as `desktop_cpu_observation_sha256`. The protected import
checks both leaf digests and both preflight digests. Version 2 pairs also
require the manifest to match their invocation ID and the CPU report to be
recorded within 720 seconds of preflight. The supplemental receipt records
that authenticated ID. Release qualification remains pending.

To import the packaged GPU-required refusal, put the exact bytes of
`owner-application-gpu-required-rejection-observation.json` and
`owner-application-cpu-reference-observation.json` beside the preflight
receipt and report in the same evidence commit. Supply `gpu_required_rejection`
as `<rejection-sha256>:<cpu-reference-sha256>`. To request the separate CPU
receipt too, use the same digest for `cpu_reference_sha256`. The separate
receipt requires a passing CPU reference. A CPU-only import accepts up to
60 seconds after preflight. When both receipts use the same verified pair,
they use the paired 720-second window. Leave `cpu_reference_sha256` empty
to import just the pair, including a failed CPU reference that verifies a
`not_run` refusal.

The protected import checks both reports against the candidate and the
prepared input. A pass requires the matching CPU-only reference, the typed
refusal for the absent device, an empty job list, an absent output file,
unchanged source bytes, and native Job closure. The retained
`numera-owner-packaged-gpu-required-rejection-receipt` carries the observed
status and `release_qualified: false`. Peak RSS and VRAM still require separate
measurements for product qualification.

To import one packaged NVDEC first-frame observation, review the printed
status and matching JSON. Place its exact bytes beside the preflight receipt
and report in the same evidence commit. For `nvdec_observation`, join the
fixture and its printed lowercase SHA-256 with a colon.

| Fixture | PowerShell SHA-256 field | Report file |
| --- | --- | --- |
| `h264_8bit` | `PackagedNvdecObservationSha256` | `owner-application-nvdec-observation.json` |
| `hevc_8bit` | `PackagedHevcNvdecObservationSha256` | `owner-application-nvdec-hevc-observation.json` |
| `hevc_10bit` | `PackagedHevcMain10NvdecObservationSha256` | `owner-application-nvdec-hevc-main10-observation.json` |
| `av1_8bit` | `PackagedAv1NvdecObservationSha256` | `owner-application-nvdec-av1-observation.json` |
| `av1_10bit` | `PackagedAv1Main10NvdecObservationSha256` | `owner-application-nvdec-av1-main10-observation.json` |

The protected import checks the exact report against the candidate, prepared
fixture, component decode and independently verified public device digest.
The harness uses the private GPU UUID to verify the device snapshot on the
owner's PC. The importer checks the format of the reported snapshot digest.
GitHub retains the observed status in
`numera-owner-packaged-nvdec-receipt` with `release_qualified: false`.
When a retained observation matches a product input from the protected
bundle, it and its reviewed receipt include `product_case`. Its ID, scope,
input digest and protected input file digest identify the fixed recipe and
fixture. The import checks these values against the independently authenticated
bundle. Earlier reports may omit this object and remain supplemental observations.

### Promotion evidence

Promotion requires a successful exact-main dispatch of `candidate.yml` that
retained the `numera-release-evidence` artifact. This must contain exactly
four JSON documents at the archive root.

- `required-evidence.json` describes the required acceptance cases.
- `observed-evidence.json` supplies actual, retained case results. The owner
  GPU suite uses `key.suite = "owner-gpu-qualification"` and `key.fixture`
  identifies the reviewed case. Each row must match the planned platform,
  surface, backend and input digest, and the reviewed case's
  `command_plan_sha256` and `assertions`. Its `artifact_sha256` is the reviewed report's
  SHA-256, its `ci_run_url` identifies the candidate qualification run that
  validated the report, and its `evidence_location` points to the exact
  report commit and file on GitHub.
- `qualification-ledger.json` joins actual observed run IDs and evidence
  digests to the tracked product acceptance records. Each entry keeps a
  required case's exact variant in `asserted_domain` and its observed
  outcome in `observed_outcome`. The ledger keeps each distinct tuple once.
  `unavailable` means the subject's cases observed only permitted refusals.
- `owner-qualification-plan.json` describes the case IDs and inputs fixed
  by candidate qualification. Its `identities` object contains
  `application_sha256`, `profile_sha256`, `harness_sha256`,
  `fixture_manifest_sha256`, `settings_sha256` and `device_policy_sha256`.
  Its `cases` array contains `id`, `required`, `suite`, `platform`, `surface`,
  `backend`, `scope` and `input_sha256` for every product case pinned by
  `ci/qualification/owner-gpu-cases.json`. Promotion checks this policy
  against the mandate's SHA-256 and requires a retained passing row for
  each case. The plan uses `scope: "owner_gpu_product_qualification"`.

Each document uses `schema_version: 1` and the exact `candidate_sha256`.
Hosted evidence is limited to an 8 MiB archive and 8 MiB per document. The
release workflow reads fixed members as data and verifies their identities.

In the protected `main` candidate workflow, stage the independently
authenticated `candidate-manifest.json`, `required-evidence.json` and
`observed-evidence.json` in the runner-owned evidence directory. Run
`cargo run --locked -p xtask -- release-qualification-ledger "$work"`
with `$work` set to that directory. The command verifies the case join
and writes the deterministic `qualification-ledger.json` once. The
workflow remains responsible for authenticating each staged observation
against its original artifact and run. Partial fixture receipts still
belong in their separate candidate reports.

The owner runs the candidate-built qualification bundle on Windows 11
Enterprise with the RTX 4070 Ti 12 GB. For a public repository, review and
redact the report and attachments before committing them on a separate
evidence branch under `.github/owner-evidence/<candidate_sha256>/`. Put the
report in `owner-qualification.json` and its listed files under `attachments/`.
The report is limited to 256 KiB and eight attachments of up to 512 KiB each.

The report contains `schema_version`, `candidate_sha256`, the matching
`identities`, `scope: "owner_gpu_product_qualification"`, and `device` with
`os`, `os_sku`, `os_build`, `cpu`, `ram_bytes`, `gpu`, `vram_mib`,
`reported_vram_mib` and `driver`. Windows 11 Enterprise uses numeric
`os_sku` 4 and an integer `os_build` of at least 22000. The `os` field
records a trimmed localized caption up to 128 UTF-8 bytes and rejects
control characters. The exact GPU name is `NVIDIA GeForce RTX 4070 Ti`.
For that card, `vram_mib` is the
nominal 12288 MiB and `reported_vram_mib` is the driver's integer reading
from 11500 through 12288 MiB inclusive.

The promotion report lists a `supported_and_passed` result for every
planned case, with its `id`, `input_sha256` and
`scope: "packaged_application"`. Each result includes `assertions`,
`command_plan_sha256` and `samples` (`elapsed_ms`, `peak_rss_bytes`,
`peak_vram_bytes`). Each `attachments` entry contains its safe file `name`
and `sha256`.

Configure the repository's `initial-release` environment with the intended
deployment protections. The [PowerShell owner setup](github-owner-setup.md)
can check those settings and the `owner-qualification` environment. The
repository owner is the only actor authorized to
dispatch promotion. Set `publish=true` and supply the original Rust CI run ID,
the candidate and evidence run IDs, the reviewed report commit and the
SHA-256 of the exact report bytes. The workflow reads that commit through
the Contents API, checks the report and every listed attachment, runs the
release gate, and uploads the downloaded candidate bytes.

### Recover an abandoned initial release draft

Retry publication for the same qualified main commit to resume its draft.
The workflow reserves a missing release tag after all assets pass the
final digest check.

If main advanced, the repository owner can retire a proven abandoned
draft from a local checkout with authenticated `gh` and `git`. Use the
old qualified run to confirm the draft ID and source SHA before running
this PowerShell block. Pause any concurrent manual release edits during
recovery. The command checks that publication is idle, verifies the draft
and removes an old tag only through an exact Git ref lease.

```powershell
& {
    $Repo = 'KiaroSama/Numera-Wiz'
    $Tag = 'v0.1.0'
    $TagRef = "refs/tags/$Tag"
    $DraftId = Read-Host 'Abandoned draft ID'
    $Previous = Read-Host 'Qualified source SHA of the abandoned run'
    if ($DraftId -cnotmatch '^[1-9][0-9]{0,19}$' -or
        $Previous -cnotmatch '^[0-9a-f]{40}$') { throw 'Invalid draft or source identity.' }

    function Read-NumeraApi([string[]]$ApiArgs) {
        $Response = & gh api @ApiArgs
        if ($LASTEXITCODE -ne 0) { throw 'GitHub readback failed.' }
        $Response
    }

    if ((Read-NumeraApi @('user', '--jq', '.login')) -cne 'KiaroSama') {
        throw 'Authenticate as the repository owner.'
    }

    function Confirm-AbandonedDraft {
        $Runs = "repos/$Repo/actions/workflows/initial-release.yml/runs?per_page=100"
        $PagesJson = (Read-NumeraApi @($Runs, '--paginate', '--slurp')) -join [Environment]::NewLine
        $Pages = ConvertFrom-Json -InputObject $PagesJson -AsHashtable -NoEnumerate -ErrorAction Stop
        if ($Pages -isnot [array] -or $Pages.Count -eq 0) {
            throw 'Publication runs could not be verified.'
        }
        foreach ($Page in $Pages) {
            if ($Page.workflow_runs -isnot [array]) { throw 'Invalid publication run listing.' }
            if (@($Page.workflow_runs | Where-Object { $_.status -cne 'completed' }).Count -ne 0) {
                throw 'Wait for all publication runs to finish.'
            }
        }
        $Current = Read-NumeraApi @("repos/$Repo/git/ref/heads/main", '--jq', '.object.sha')
        if ($Current -cnotmatch '^[0-9a-f]{40}$' -or $Current -ceq $Previous) {
            throw 'The identified source is still on main or main could not be verified.'
        }
        $Draft = Read-NumeraApi @("repos/$Repo/releases/$DraftId") | ConvertFrom-Json
        if ("$($Draft.id)" -cne $DraftId -or $Draft.draft -ne $true -or
            $Draft.prerelease -ne $false -or $Draft.tag_name -cne $Tag -or
            $Draft.target_commitish -cne $Previous -or
            $Draft.author.login -cne 'github-actions[bot]' -or
            $Draft.name -cne 'Numera Wiz 0.1.0' -or
            $Draft.body -cnotmatch "(?m)^Source commit $Previous$" -or
            $Draft.body -cnotmatch '<!-- numera-qualified-candidate:[0-9a-f]{64} owner-report:[0-9a-f]{64} -->') {
            throw 'The identified release is not the abandoned protected draft.'
        }
    }

    function Read-NumeraTag {
        Read-NumeraApi @("repos/$Repo/git/matching-refs/tags/$Tag", '--jq',
            '[.[] | select(.ref == "refs/tags/v0.1.0")]') | ConvertFrom-Json
    }

    Confirm-AbandonedDraft
    $Refs = @(Read-NumeraTag)
    if ($Refs.Count -gt 1 -or ($Refs.Count -eq 1 -and
        ($Refs[0].object.type -cne 'commit' -or $Refs[0].object.sha -cne $Previous))) {
        throw 'The release tag differs from the abandoned source.'
    }
    if ($Refs.Count -eq 1) {
        & git push "--force-with-lease=${TagRef}:$Previous" "https://github.com/$Repo.git" ":$TagRef"
        if ($LASTEXITCODE -ne 0) { throw 'The exact old tag could not be removed.' }
    }
    Confirm-AbandonedDraft
    if (@(Read-NumeraTag).Count -ne 0) { throw 'The release tag is present after recovery.' }
    & gh api --method DELETE "repos/$Repo/releases/$DraftId"
    if ($LASTEXITCODE -ne 0) { throw 'Draft deletion failed. Recheck its original ID before retrying.' }
}
```

Then promote the new fully qualified main candidate through the existing
protected publication workflow.

Full GPU qualification still needs a protected workflow that retains the
immutable product harness and fixture bundle for the candidate. A matching
bundle manifest must identify the exact candidate, application, FFmpeg and
ffprobe profile, harness, fixture manifest, test settings, device policy,
and each required case's fixture and reviewed recipe. The current workflows
produce the owner preflight bundle and its completion-neutral observation.
The full qualification workflow still needs a producer for the `numera-release-evidence` archive. Matching
plan and report hashes establish agreement. The protected bundle supplies
independent expected inputs and canonical source-case bindings. The owner's
matching Windows run supplies the actual device/driver, effective recipe,
output checks and measured resource evidence. Device-wide and application
measurements need their recorded scopes. Unavailable measurements stay
explicit and do not close a required resource case.

The candidate workflow also retains a separate
`numera-hosted-fixture-receipts` artifact. It reads the exact successful main
push run and attempt named by the candidate, then verifies the two retained
fixture artifacts and their observations. The media engine cases cover
original scene timestamps and decoded BT.709 signal scopes. The direct owner
cases cover scene cuts, markers, subclips and project asset logging with
Undo and unchanged source bytes. Each result records the input digest, the
actual test executable and FFmpeg and ffprobe digests, the runner version,
and links to the successful job and retained artifact.

These cases execute against fixture components in the engine or through
direct owner requests. Their recorded surfaces are `engine-fixture` and
`owner-fixture`. The output is partial and is separate from the
`numera-release-evidence` qualification artifact.

Rust CI also runs the native window journey against the Linux x64 portable
executable from the same run. It verifies the source, archive and executable
digests, then launches with the embedded media helpers. The
`native-portable-ui-evidence-linux-x64` artifact retains window captures, owner
observations and independent output checks for the exercised cases.

The candidate workflow also retains `numera-candidate-source-coverage`. Its
report identifies the candidate manifest by SHA-256, binds its exact Rust CI
run and attempt, and lists every unresolved source obligation derived from the
pinned research files. The source manifest SHA-256 identifies the matching
`numera-release-source-obligations` document.

When verified fixture receipts are available, the report links the exact
observed case and artifact to its pinned source obligation. The engine and
direct-owner fixtures are evidence for their stated assertions. The listed
required adapter surfaces remain unresolved. If fixture retrieval or
validation fails, the workflow retains the all-unresolved baseline with no
fixture links. This artifact cannot be used for promotion.

Version 7 still requires the full hosted case producer, the extended owner
qualification cases, curated fixtures and an actual owner hardware run.
A candidate with missing qualification artifacts cannot be promoted.

## Latest Signed Release Verification (v1.1.1)

Tag `v1.1.1` (`c82c4340b96ad2b460ec8d9bad9d9a3c772da509`) passed CI run
`51688974282` (`85.45%` Rust line coverage), CodeQL run `51688908920`,
Gitleaks runs `51688910081` (`main`) and `51688915843` (`v1.1.1`), and Release
run `51688979637` (31 signed assets, Windows and Linux x64/ARM64 plus Web WASM,
zero macOS targets, zero `NOTICE` or `THIRD-PARTY-NOTICES.md` files).

Owner Windows x64 verification receipts:

- [r17-owner-rtx4070ti-v1.1.1.json](evidence/r17-owner-rtx4070ti-v1.1.1.json):
  PE subsystem `2` (GUI, zero new console windows on launch) for
  `Numera-Wiz.exe`, PE subsystem `3` (CUI) for `Numera-Wiz-cli.exe`,
  timestamped Authenticode, FFmpeg/ffprobe `9.1`, `559`/`559` CLI and MCP tool
  parity, automatic `op` replay scope, RTX 4070 Ti CUDA/zero-copy probe and
  NVENC (`h264`, `hevc`, `av1`) encode checks, and headless `agent-desktop`
  tab and Command Palette verification.
- [browser-e2e-v1.1.1.json](evidence/browser-e2e-v1.1.1.json): paired Chrome
  Web Studio E2E against installed `v1.1.1` (`ok: true`, `1264x649`, `16`
  distinct RGB samples, `0` JS/WASM exceptions, FilmCraft 4-quadrant UI and
  unclipped `60 fps · 16.7 ms` status bar confirmed visually).
