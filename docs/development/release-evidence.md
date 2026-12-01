# Release evidence transport

Run `initial-release.yml` on `main` with `publish=false` and the successful
Rust CI push run ID. The `numera-release-candidate` artifact retains the four
portable packages, verification manifests, corresponding source archives,
checksums and `candidate-manifest.json`. The SHA-256 of the manifest bytes
identifies the candidate. The Windows x64 owner target identifies the exact
application executable and the compact, sorted JSON component manifest
(`jq -eSc '.component'` of its portable verification manifest, including its
trailing newline).

The owner can dispatch `candidate.yml` on that same main commit with the
unpublished candidate run ID. It retrieves the small manifest from the
verified run and builds `numera-qualify.exe` on the hosted x64 Windows runner.
The `numera-owner-hardware-preflight` artifact contains the executable,
candidate manifest, CPU fixture corpus, and an identity manifest. The run
summary provides that manifest's SHA-256.
Configure the `owner-qualification` deployment environment before dispatch.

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
A separate native owner
exercise runs the reviewed CPU export route, attempts cancellation while a
second accepted job is active, checks completed-output preservation, and
rejects the unsupported compute request through the canonical command.
When the second job completes before cancellation, the active-cancel case
reports that it was not exercised. The product's GPU render, strict policy,
fallback and device-budgeted job cases remain pending.

Promotion requires a successful exact-main dispatch of `candidate.yml` that
retained the `numera-release-evidence` artifact. This must contain exactly
four JSON documents at the archive root.

- `required-evidence.json` describes the required acceptance cases.
- `observed-evidence.json` supplies actual, retained case results. The owner
  GPU suite uses `key.suite = "owner-gpu-qualification"` and the SHA-256 of the
  reviewed report as its `artifact_sha256`. Its `ci_run_url` identifies the
  candidate qualification run that validated the report, and its
  `evidence_location` points to the exact report commit and file on GitHub.
- `qualification-ledger.json` joins actual observed run IDs and evidence
  digests to the tracked product acceptance records.
- `owner-qualification-plan.json` describes the case IDs and inputs fixed
  by candidate qualification. Its `identities` object contains
  `application_sha256`, `profile_sha256`, `harness_sha256`,
  `fixture_manifest_sha256`, `settings_sha256` and `device_policy_sha256`.
  Its `cases` array contains `id` and the boolean `required`.

Each document uses `schema_version: 1` and the exact `candidate_sha256`.
Hosted evidence is limited to an 8 MiB archive and 8 MiB per document. The
release workflow reads fixed members as data and verifies their identities.

The owner runs the candidate-built qualification bundle on Windows 11
Enterprise with the RTX 4070 Ti 12 GB. For a public repository, review and
redact the report and attachments before committing them on a separate
evidence branch under `.github/owner-evidence/<candidate_sha256>/`. Put the
report in `owner-qualification.json` and its listed files under `attachments/`.
The report is limited to 256 KiB and eight attachments of up to 512 KiB each.

The report contains `schema_version`, `candidate_sha256`, the matching
`identities`, and `device` with `os`, `os_build`, `cpu`, `ram_bytes`, `gpu`,
`vram_mib` and `driver`. It lists every planned case by `id`. A
`supported_and_passed` result includes `assertions`, `command_plan_sha256`
and `samples` (`elapsed_ms`, `peak_rss_bytes`, `peak_vram_bytes`). Optional
`unavailable_on_this_device` and `not_run` cases require a `reason`. A failed
case or a required skip blocks promotion. Each `attachments` entry contains
its safe file `name` and `sha256`.

Configure the repository's `initial-release` environment with the intended
deployment protections. The repository owner is the only actor authorized to
dispatch promotion. Set `publish=true` and supply the original Rust CI run ID,
the candidate and evidence run IDs, the reviewed report commit and the
SHA-256 of the exact report bytes. The workflow reads that commit through
the Contents API, checks the report and every listed attachment, runs the
release gate, and uploads the downloaded candidate bytes.

Version 7 still requires the full hosted case producer, the extended owner
qualification cases, curated fixtures and an actual owner hardware run.
A candidate with missing qualification artifacts cannot be promoted.
