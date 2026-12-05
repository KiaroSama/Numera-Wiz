<div align="center">

<img src="assets/branding/numera-wiz.png" width="160" height="160" alt="Numera Wiz logo">

# Numera Wiz

Edit projects, inspect streams, remux and encode media with a local FFmpeg engine.

[![CI status](https://img.shields.io/github/actions/workflow/status/KiaroSama/Numera-Wiz/ci.yml?branch=main&style=flat-square&color=16a34a)](.github/workflows/ci.yml)
[![Gitleaks push](https://img.shields.io/github/actions/workflow/status/KiaroSama/Numera-Wiz/gitleaks.yml?branch=main&event=push&style=flat-square&color=8a3a41)](.github/workflows/gitleaks.yml)
[![License](https://img.shields.io/github/license/KiaroSama/Numera-Wiz?style=flat-square&color=2563eb)](LICENSE)
[![Latest tag](https://img.shields.io/github/v/tag/KiaroSama/Numera-Wiz?filter=v%2A&include_prereleases&sort=semver&style=flat-square&color=ea580c&label=tag)](https://github.com/KiaroSama/Numera-Wiz/tags)
[![Latest release](https://img.shields.io/github/v/release/KiaroSama/Numera-Wiz?include_prereleases&style=flat-square&color=dc2626&label=release)](https://github.com/KiaroSama/Numera-Wiz/releases)
[![Cargo workspace tests](https://img.shields.io/badge/tests-Cargo%20workspace-0d9488?style=flat-square)](#testing-and-verification)
[![Pinned Rust toolchain](https://img.shields.io/badge/dynamic/toml?url=https%3A%2F%2Fraw.githubusercontent.com%2FKiaroSama%2FNumera-Wiz%2Fmain%2Frust-toolchain.toml&query=%24.toolchain.channel&label=Rust&style=flat-square&color=8b5cf6)](rust-toolchain.toml)
[![Linux and Windows, x64 and ARM64](https://img.shields.io/badge/platform-Linux%20%7C%20Windows%20%28x64%20%7C%20ARM64%29-0891b2?style=flat-square)](#install)
[![Five plugin formats and portable CLI](https://img.shields.io/badge/install-5%20plugin%20formats%20%7C%20portable%20CLI-4f46e5?style=flat-square)](#install)
[![English documentation](https://img.shields.io/badge/docs-English-0284c7?style=flat-square)](#usage)
[![Repository size](https://img.shields.io/github/repo-size/KiaroSama/Numera-Wiz?style=flat-square&color=ca8a04)](#workspace-layout)
[![Rust and FFmpeg runtime](https://img.shields.io/badge/runtime-Rust%20%7C%20FFmpeg-059669?style=flat-square)](#architecture)
[![Media editing and utilities](https://img.shields.io/badge/scope-editing%20%7C%20remux%20%7C%20encoding-e11d48?style=flat-square)](#implemented-workflows)
[![MCP stdio and HTTP](https://img.shields.io/badge/MCP-stdio%20%7C%20HTTP-7c3aed?style=flat-square)](#skills-plugins-and-mcp)
[![Unsigned initial release](https://img.shields.io/badge/releases-unsigned%20initial-b45309?style=flat-square)](#releases-and-tags)
[![Support donations](https://img.shields.io/badge/Support-donations-d04a9a?style=flat-square)](#donate)

</div>

## Overview

A **Pure Rust** media application with a local **FFmpeg/ffprobe** engine, shared
native/browser workspace, CLI and official MCP transports. FFmWiz and MuxCls
supply behavioral references for media utilities and the CLI; their Python or
PowerShell runtimes are not part of this repository or application.

**Version 1 is in development.** The review branch contains working cleanup,
registration, planning, job and artifact flows. The complete editor, utility
families and offline portable release described by the
[implementation mandate](docs/research-pack/Numera-Wiz-Implementation-Mandate-EN.md)
remain unfinished. A green development CI is evidence for its exercised scope.
Current work and required gaps are recorded in the
[continuation record](docs/development/continuation.md) and
[completion ledger](docs/development/completion.json).
The [owned two-input media stage](docs/development/continuation.md#owned-two-input-session-qualification)
has hosted native transport and real FFmpeg fixture evidence. General media
export and continuous preview remain in development.

## Implemented workflows

- Native and streamed browser media intake; exact original-index stream selection
  and metadata/tag/order resolution, using the shared MuxCls rules.
- Remove audio or subtitle tracks by their position within each stream type.
  Cleanup plans, reports and batches resolve the positions for each file.
- Inspect FFmpeg component declarations and verify a CPU FFV1 round trip.
  An explicit native-owner request can check H.264 and HEVC NVENC encoding.
- Import FFmWiz settings into a typed, versioned document with field diagnostics.
- Measure peak, RMS and decoded sample count for a selected audio stream in the
  shared GUI, CLI and MCP interface.
- Inspect exact chapter ranges, exchange FFmetadata and review chapter
  replacement or removal in a stream-copy plan.
- Inspect original RIFF and RF64 cue offsets, region lengths and labels.
- Set or remove selected container and stream tags in a verified Matroska copy.
- [Inspect video signaling, save source contact sheets, and review Matroska
  cover edits](docs/manuals/GUI.md#contact-sheets-covers-and-video-declarations).
- Add or replace authorized Matroska audio and SubRip tracks with verified
  original packet timing. Normalize supported PCM tracks from independently
  measured loudness.
- Cut or split compatible Matroska files at original keyframes and review
  ordered copy joins of compatible sources.
- Export registered SDR FFV1, H.264, HEVC, AV1, VP9 or MPEG-4 media as CPU H.264,
  HEVC, AV1, VP9 or MPEG-4 Part 2 in MP4 or Matroska, with optional AAC and
  verified presentation times.
- Burn embedded or external SubRip with the offline DejaVu Sans font. Review
  lossless FFV1 output with original SDR signaling or a PQ/HLG-to-BT.709 tone map.
- Edit ordered PCM sample ranges with independent reversal and tempo controls.
  Retime or reverse short FFV1 clips on a variable-rate presentation clock.
- Decode a single frame from a registered video stream in the shared GUI, CLI
  and MCP interface. The browser can also play and seek a bounded authorized
  two-second source excerpt with optional audio.
- Preview one exact frame of an opaque layered sequence, including its
  registered picture or an uncovered background.
- Authorized folder intake with deterministic relative paths, retained probe
  failures, explicit bounds/exclusions and companion inventories. A reviewed
  cleanup batch can preserve relative paths and copy the inventoried companion
  bytes into a separate tree.
- Immutable command review, exactly-once durable acceptance, bounded FFmpeg/copy
  execution, cancellation, recovery and verified no-replace output publication.
- CLI, shared Rust native/WASM controls, stdio and loopback HTTP MCP, scoped
  operator profiles, bounded artifact transfer and verified client Save As.
- [Commands workspace](docs/manuals/GUI.md#shared-commands) for reviewing and
  running registered media and project operations from the same owner catalog
  used by CLI discovery.
- [Track and asset exchange](docs/manuals/PROJECTS.md#exchange-a-track-with-opentimelineio)
  includes selected-track CMX 3600, OpenTimelineIO, Final Cut Pro 7 XML,
  Final Cut Pro XML, linked AAF picture or audio, linked OMF 2 audio, and
  Avid Log Exchange metadata for registered sources.
- [Project state editing](docs/manuals/PROJECTS.md) through shared CLI/MCP commands:
  authorized catalog discovery, nested bins and display-name search, exact
  sequence grids, place/move/split/lift, linked Slip, Roll, Slide and clip locks,
  atomic history and bounded revision snapshots. Shared
  native/browser controls implement catalog discovery, project/sequence creation,
  solid-color/registered-source placement, move/split/lift, bounded clip selection,
  Link/Unlink, Undo/Redo, explicit stale-view Refresh and catalog reopen.
  [Native and Chrome input checks](docs/development/evidence/gui-topology-ci277.json)
  passed finite solid-color Link/Unlink, Undo/Redo and frontend reopen. Mixed
  audio/video, cross-track input, decoded preview and the complete editor remain
  unfinished.
- Shared finite project input/result schemas and captured Read/Edit/command
  observations; discovery keeps static requirements separate from live policy
  facts. Validation and pending MCP wire evidence are recorded in the
  [project contract guide](docs/manuals/PROJECTS.md#command-contracts-and-qualification).
- [Finite timeline render reviews](docs/manuals/CLI.md#finite-timeline-review-in-development)
  capture a committed revision and check actual FFmpeg components. The initial
  solid-color/silence route returns a separate media plan. Its first generated
  media job passed [full signal/publication checks on Linux](docs/development/evidence/media-v1-first-output-ci257.json).
  [Four-native checks](docs/development/evidence/media-v1-native-ci263.json) passed
  the current CLI lifecycle and original prior/current package journey, including
  the existing Windows startup/restoration deadlines. Later changes need their own CI.
  The [adopted-r1 package lifecycle](docs/development/evidence/media-v1-package-ci265.json)
  also passed on all four targets: actual old-package refusal, restoration,
  one old-package edit and current-package receipt replay preserved the original source.
  [Fresh-root and migrated-r0 package cases](docs/development/evidence/media-origin-packages-ci277.json)
  subsequently passed on all four native targets, alongside the original and
  adopted-r1 journeys, under the unchanged shared deadline. Resource/RSS and
  fault-cut qualification remain open. Preview, general export and the complete
  editor remain under construction.
- [Mixed timeline export](docs/manuals/CLI.md#mixed-timeline-export) is in
  hosted qualification. It reviews registered picture and audio windows,
  composites opaque video and mixes overlapping audio to verified FFV1/PCM.
  Native and browser Projects controls use the same plans and jobs as the
  CLI and MCP.
- Rust repository automation; no first-party Python, shell, C, Go or JavaScript
  source. Browser glue is generated during the hosted WASM build.

## Install

Download the matching archive from [Releases](https://github.com/KiaroSama/Numera-Wiz/releases).
Verify its SHA-256 before extracting it. The app uses ext4 for protected Linux
state and NTFS for protected Windows state. Pass `--data-dir` to choose a
writable local directory on one of those filesystems.

| Platform | Archive suffix | Executable |
| --- | --- | --- |
| Windows x64 | `windows-x64.zip` | `numera-wiz.exe` |
| Windows ARM64 | `windows-arm64.zip` | `numera-wiz.exe` |
| Linux x64 | `linux-x64.tar.gz` | `./numera-wiz` |
| Linux ARM64 | `linux-arm64.tar.gz` | `./numera-wiz` |

The executable embeds its validated FFmpeg, ffprobe, and browser assets. The
Linux and Windows guides use the unpacked package and its sample. Install the
desktop launcher on Linux by placing `numera-wiz` on PATH and copying the
package's `share/applications` and `share/icons` entries into your user data
directory (`~/.local/share` by default).

| Plugin format | Manifest |
| --- | --- |
| Agent Plugins | [plugin.json](plugin.json) |
| Claude Code | [.claude-plugin/plugin.json](.claude-plugin/plugin.json) |
| Codex | [.codex-plugin/plugin.json](.codex-plugin/plugin.json) |
| Cursor | [.cursor-plugin/plugin.json](.cursor-plugin/plugin.json) |
| Antigravity | [.antigravity-plugin/plugin.json](.antigravity-plugin/plugin.json) |

## Usage

Start the executable without a subcommand to open the editor. For CLI automation,
list the active commands and query their schemas before submitting a job.

```sh
numera-wiz commands list
numera-wiz commands schema media.encode
numera-wiz media capabilities inspect
```

On Windows PowerShell 7, use the extracted executable directly:

```powershell
& '.\numera-wiz.exe' --data-dir 'C:\Media\NumeraData' commands list
```

Use the [first export walkthrough](docs/manuals/QUICKSTART.md) to register the
bundled clip, inspect the H.264 plan, wait for completion and retrieve the
verified result. Use [GUI](docs/manuals/GUI.md), [CLI](docs/manuals/CLI.md),
[MCP](docs/manuals/MCP.md), [project commands](docs/manuals/PROJECTS.md) and
[MuxCls cleanup](docs/manuals/MuxCls.md) for task-specific examples.

## Skills, plugins and MCP

The [Numera Wiz skill](skills/numera-wiz/SKILL.md) covers CLI and MCP discovery,
plan review, job observation and verified output. The root includes
manifests for Claude Code, Codex, Cursor, Antigravity and Agent Plugins clients.
Install the application first and put `numera-wiz` on PATH. Follow the
[agent setup instructions](docs/agents/README.md) for your client.

For Claude Code, run:

```text
/plugin install numera-wiz --marketplace KiaroSama/Numera-Wiz
```

MCP uses stdio or direct loopback HTTP on configurable port `1578`. Discovery
comes from actual shared command descriptors. The default `agent` profile can
discover capabilities; the owner must explicitly grant operation, object and
filesystem rights before an agent changes media. The skill explains how to probe,
review, submit, observe, cancel/retry and read authorized results.
For deliberate local owner automation, the [stdio owner option](docs/manuals/MCP.md#stdio)
uses the same owner authority as the native CLI; shipped client defaults stay scoped.
[Four-native MCP checks](docs/development/evidence/native-owner-mcp-ci269.json)
passed protected credential-file delivery, actual authentication/revocation and
known pre-issuance cancellation. The [later four-native evidence](docs/development/evidence/media-origin-packages-ci277.json)
retains the same actual 65-tool discovery frame with SDK3.10 and qualifies the
specified package-origin journeys. Claude Code and Codex connected to the
CI-built Linux bridge. See the [client verification](docs/agents/README.md) for
the platforms and loaders covered.

## Architecture

Native and browser views send the same typed commands as the CLI and MCP bridge.
The local owner manages access, project revisions, reviewable plans and job
publication. The planner chooses a bounded FFmpeg operation and returns the
stream decisions before the job starts. FFmpeg and ffprobe run as separate
processes with an admitted component profile.

## Workspace layout

| Path | Responsibility |
| --- | --- |
| [apps/numera-wiz](apps/numera-wiz) | Desktop entry point, CLI, HTTP and MCP |
| [crates/nw-domain](crates/nw-domain) | Data, command contracts and validation |
| [crates/nw-engine](crates/nw-engine) | FFmpeg inspection, planning and execution |
| [crates/nw-service](crates/nw-service) | Local ownership, access and jobs |
| [crates/nw-store](crates/nw-store) | Durable project state and transaction records |
| [crates/nw-platform](crates/nw-platform) | Operating system, file and process boundaries |
| [crates/nw-ui](crates/nw-ui) | Shared native and browser interface |
| [xtask](xtask) | Hosted build, package and evidence tooling |
| [skills/numera-wiz](skills/numera-wiz) | Agent usage skill and examples |

## Logging

Use `numera-wiz logs status` to inspect owner logging. The owner writes bounded
JSON Lines under the data directory's `logs/` folder. CLI diagnostics use
stderr, leaving stdout for command results. See the
[CLI logging guide](docs/manuals/CLI.md#authority-and-errors).

## Testing and verification

[GitHub Actions](https://github.com/KiaroSama/Numera-Wiz/actions/workflows/ci.yml)
records the exact source commit, native build, test inventory, media checks,
browser tests and packaged first export. Match the package verification
manifest to the release commit before comparing results. The
[completion ledger](docs/development/completion.json) records evidence per
requirement and identifies work still pending.
The performance guide records package measurements and native reference targets.
[Performance and measurements](docs/performance.md)

## Releases and tags

[Tags](https://github.com/KiaroSama/Numera-Wiz/tags) are source snapshots.
[Releases](https://github.com/KiaroSama/Numera-Wiz/releases) attach the four
portable packages, verification manifests, corresponding sources and
`SHA256SUMS.txt`. Publication of the unsigned initial release requires the
complete product qualification gate.

Verify the specific asset on Linux with `sha256sum <archive>` or on Windows
with `Get-FileHash -Algorithm SHA256 <archive>`. Compare the result with
the line for that filename in `SHA256SUMS.txt`.

## Current limits

The development build covers the workflows listed above. The completion ledger
tracks editing, the FFmWiz utility baseline and the MuxCls migration. Available
codecs and filters vary by package. See
`media capabilities` for your installed profile. GPU qualification
requires a supported physical device and matching artifact.

## Source policy and contributing

Spec Kit, feature specifications and private `.ai/` memory are local-only and
ignored. Third-party executable source snapshots are excluded, including from
compressed repository archives. Pinned source URLs and original hashes remain
under [research provenance](docs/research/README.md); the original supplied
research companion is kept outside this repository. Offline FFmpeg manuals and
licenses remain in `docs/vendor/ffmpeg/n9.0.2`.

The [reference implementation map](docs/research/reference-implementations.md) traces each donor to working code or a concrete remaining task.
The [upstream review](docs/research/upstream-review-2026-11-11.md) identifies
actual source changes and compatibility gates. The [November13 follow-up](docs/research/upstream-semantic-status-2026-11-13.md)
separates source reading, selected releases and pending hosted qualification.
`xtask verify-research` checks
retained document hashes, the tracked Pure Rust boundary and the original Rust
test inventory. [Contributing](CONTRIBUTING.md) describes review and validation.

## Author

[KiaroSama](https://github.com/KiaroSama) maintains Numera Wiz.

## License

First-party code: **GPL-3.0-or-later**. See [LICENSE](LICENSE) and
[third-party notices](THIRD-PARTY-NOTICES.md). The official owner-supplied logo
is preserved byte for byte; its hash is recorded in [branding](assets/branding/README.md).

## Donate

[Support development](https://github.com/KiaroSama/FFmWiz#donate).
