<p align="center">
  <img src="assets/branding/numera-wiz.png" width="160" height="160" alt="Numera Wiz official logo">
</p>

# Numera Wiz

[![Rust CI](https://img.shields.io/github/actions/workflow/status/KiaroSama/Numera-Wiz/ci.yml?branch=main&style=flat-square&label=Rust%20CI&color=247c56)](https://github.com/KiaroSama/Numera-Wiz/actions/workflows/ci.yml)
[![Gitleaks](https://img.shields.io/github/actions/workflow/status/KiaroSama/Numera-Wiz/gitleaks.yml?branch=main&style=flat-square&label=Gitleaks&color=8a3a41)](https://github.com/KiaroSama/Numera-Wiz/actions/workflows/gitleaks.yml)
[![Rust](https://img.shields.io/badge/Rust-1.100.1-DEA584?logo=rust&style=flat-square)](rust-toolchain.toml)
[![Platforms](https://img.shields.io/badge/Platforms-Windows%20%7C%20Linux-2868a9?style=flat-square)](#human-setup-and-builds)
[![Architectures](https://img.shields.io/badge/64--bit-x64%20%7C%20ARM64-427580?style=flat-square)](#human-setup-and-builds)
[![Release tags](https://img.shields.io/github/v/tag/KiaroSama/Numera-Wiz?include_prereleases&sort=semver&style=flat-square&color=825eb0)](https://github.com/KiaroSama/Numera-Wiz/tags)
[![FFmpeg](https://img.shields.io/badge/Media-FFmpeg-426538?logo=ffmpeg&style=flat-square)](docs/manuals/CLI.md)
[![MCP](https://img.shields.io/badge/MCP-stdio%20%2B%20HTTP-6853a3?style=flat-square)](docs/agents/README.md)
[![Plugins](https://img.shields.io/badge/Agent%20plugins-5%20clients-306879?style=flat-square)](#skills-plugins-and-mcp)
[![License](https://img.shields.io/badge/License-GPL--3.0--or--later-31643b?style=flat-square)](LICENSE)
[![Repository size](https://img.shields.io/github/repo-size/KiaroSama/Numera-Wiz?style=flat-square&color=64748b)](https://github.com/KiaroSama/Numera-Wiz)
[![Donations](https://img.shields.io/badge/Support-donations-d04a9a?style=flat-square)](#donate)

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

## Human setup and builds

The initial distribution targets are Linux x64, Linux ARM64, Windows x64 and
Windows ARM64. [GitHub Actions](https://github.com/KiaroSama/Numera-Wiz/actions/workflows/ci.yml)
builds and tests the exact source commit. Download qualified packages from
[Releases](https://github.com/KiaroSama/Numera-Wiz/releases). The first release
is unsigned and includes the executable, FFmpeg/ffprobe, source and license
records, and checksums. Owner GPU qualification requires the prebuilt Windows
package and the owner's hardware.

On Linux, put the executable on your PATH to use the included
`share/applications/numera-wiz.desktop` launcher. Copy the launcher under
`share/applications` and its icon under `share/icons` in your user data directory
(`~/.local/share` by default).

Run the [first export walkthrough](docs/manuals/QUICKSTART.md) with the bundled
one-second sample, then see the [GUI guide](docs/manuals/GUI.md), [CLI manual](docs/manuals/CLI.md),
[MCP manual](docs/manuals/MCP.md) and [agent setup](docs/agents/README.md).
The CLI exposes `commands list`, `commands schema <id>`, `media probe`, `media capabilities`,
`assets register-folder`, `streams clean`, `jobs submit`, `jobs wait`,
`jobs cancel`, batch controls and `artifacts save`. Parameters, access grants
and durable retry identities are documented in those manuals.

## Skills, plugins and MCP

The [Numera Wiz skill](skills/numera-wiz/SKILL.md) explains how to use the
GUI, CLI and MCP from a media task through verified output. The root includes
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
specified package-origin journeys. Named-client loading remains unfinished.

## Source policy and contributing

Spec Kit, feature specifications and private `.ai/` memory are local-only and
ignored. Third-party executable source snapshots are excluded, including from
compressed repository archives. Pinned source URLs and original hashes remain
under [research provenance](docs/research/README.md); the original supplied
research companion is kept outside this repository. Offline FFmpeg manuals and
licenses remain in `docs/vendor/ffmpeg/n9.0.2`.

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
