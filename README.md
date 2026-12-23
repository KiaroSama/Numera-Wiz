<div align="center">

<img src="assets/branding/numera-wiz.png" alt="Numera Wiz logo" width="240" />

# Numera Wiz

**Pure Rust and FFmpeg media editor and utility suite for desktop, browser, CLI, and MCP.**

[![CI](https://img.shields.io/github/actions/workflow/status/KiaroSama/Numera-Wiz/ci.yml?branch=main&label=CI&style=flat-square)](https://github.com/KiaroSama/Numera-Wiz/actions/workflows/ci.yml)
[![coverage](https://img.shields.io/endpoint?url=https://kiarosama.github.io/Numera-Wiz/coverage-badge.json&style=flat-square)](https://github.com/KiaroSama/Numera-Wiz/actions/workflows/ci.yml)
[![Gitleaks](https://img.shields.io/github/actions/workflow/status/KiaroSama/Numera-Wiz/gitleaks.yml?branch=main&event=push&label=Gitleaks&style=flat-square)](https://github.com/KiaroSama/Numera-Wiz/actions/workflows/gitleaks.yml)
[![License](https://img.shields.io/github/license/KiaroSama/Numera-Wiz?style=flat-square&color=2563eb)](LICENSE)
[![Latest tag](https://img.shields.io/github/v/tag/KiaroSama/Numera-Wiz?sort=semver&style=flat-square&color=ea580c&label=tag)](https://github.com/KiaroSama/Numera-Wiz/tags)
[![Rust 1.100.1](https://img.shields.io/badge/Rust-1.100.1-8b5cf6?style=flat-square)](rust-toolchain.toml)
[![Platforms: Windows and Linux x64/ARM64](https://img.shields.io/badge/platform-Windows%20x64%2Farm64%20%7C%20Linux%20x64%2Farm64-0891b2?style=flat-square)](.github/workflows/release.yml)
[![Install: Signed release](https://img.shields.io/badge/install-Signed%20release-4f46e5?style=flat-square)](docs/INSTALL.md)
[![Signing: Authenticode and RSA-3072](https://img.shields.io/badge/signing-Authenticode%20%7C%20RSA--3072-475569?style=flat-square)](docs/INSTALL.md#verify-a-release)
[![Documentation: guides and design](https://img.shields.io/badge/docs-guides%20%7C%20design-0284c7?style=flat-square)](docs/DESIGN.md)
[![Repository size](https://img.shields.io/github/repo-size/KiaroSama/Numera-Wiz?style=flat-square&color=ca8a04&label=size)](https://github.com/KiaroSama/Numera-Wiz)
[![UI: egui and WASM](https://img.shields.io/badge/UI-egui%20%7C%20WASM-0d9488?style=flat-square)](docs/DESIGN.md)
[![Media engine: FFmpeg 9](https://img.shields.io/badge/media-FFmpeg%209-15803d?style=flat-square)](#requirements)
[![MCP: stdio and HTTP port 1578](https://img.shields.io/badge/MCP-stdio%20%7C%20HTTP%201578-7c3aed?style=flat-square)](docs/agents/README.md)
[![Agent plugins: 14 harnesses](https://img.shields.io/badge/plugins-14%20harnesses-c2410c?style=flat-square)](docs/agents/README.md)
[![Support donations](https://img.shields.io/badge/Support-donations-d04a9a?style=flat-square)](#donate)

</div>

Numera Wiz edits timelines, inspects streams, cleans tracks, and runs FFmpeg jobs from one local Rust binary. It shares the same command registry and local owner across the desktop window, the browser WASM UI, the CLI, and MCP (`stdio` and loopback HTTP on port `1578`). No Python, Node.js, or PowerShell runtime is required to run the app.

## What it does

- **Studio media editing and effects:** timeline projects, bins, sequences, markers, undo history, RGB curves, minimax filters, channel arithmetic, luma ranges, and contact sheets modeled around FilmCraft and EffectCraft editing workflows.
- **FFmWiz utility baseline (F01 through F15):** media probing, HTML/text/JSON inventory reports, Avid ALE clip logs, packet cuts and joins, track append, audio loudness and volume edits, H.264/HEVC/AV1/VP9 encoding, video retiming, scene detection, subtitle burning, cover art add/extract/replace/remove, and typed FFmWiz config import.
- **MuxCls stream cleanup in Rust:** exact original-index and per-type position selection for removing audio or subtitle tracks, updating dispositions, editing Matroska and MP4 container/stream tags, reviewing chapters, inspecting RIFF/RF64 cue offsets, and checking video signaling.
- **Reviewable plans and durable jobs:** every media change builds an immutable plan with a hash before execution. Accepted jobs persist in a local `redb` store and survive client exits.
- **CLI and MCP automation:** `numera-wiz` exposes the live command registry over CLI and official MCP transports (`stdio` or loopback HTTP on port `1578`). Default `agent` access is discovery-only until the owner grants a scoped profile.
- **Multi-harness plugins:** root and client manifests ship with shared usage instructions and templates covering 14 agent harnesses. In Claude Code, run `/plugin install numera-wiz --marketplace KiaroSama/Numera-Wiz`.

## Requirements

| Requirement | Supported values |
| --- | --- |
| Operating systems | Windows x64, Windows ARM64, Linux x64, Linux ARM64 |
| State filesystem | NTFS (Windows) or ext4 (Linux) for `--data-dir` |
| Media engine | Bundled FFmpeg / ffprobe 9.0.2 profile in standalone releases; external FFmpeg 6.1+ / 9.x via `--components-dir` for bare dev builds |
| Browser UI | Modern Chromium, Firefox, or Safari (served locally on `127.0.0.1:1578`) |

GPU encoding routes (such as `h264_nvenc`, `hevc_nvenc`, and `av1_nvenc`) require a matching physical device and explicit owner capability check. CPU FFmpeg execution remains the default baseline.

## Studio workspaces

Start `numera-wiz` with no subcommand to open the desktop app, or run `numera-wiz serve --open-browser` for the same interface in a browser. Switch between `Dark`, `Medium`, and `Light` themes from the top bar.

| Workspace | What you do there |
| --- | --- |
| **Media Tools** | Seven tool tabs: `Stream Cleanup`, `Probe & Reports`, `Cut & Join`, `Audio & Loudness`, `Encode & Retime`, `Subtitles & Covers`, and `Engine & Import` |
| **Projects & Edit** | Bins, sequences, source and program monitors, linked track lanes, trimming, markers, captions, and export plans |
| **Color & Effects** | RGB curves, alpha remapping, minimax, channel matrix, arithmetic ops, luma range controls, and signal scopes |
| **Commands** | Direct typed access to the live command registry, schema inspection, and job/batch tracking |

## Quick start and install

Download the archive for your platform from [GitHub Releases](https://github.com/KiaroSama/Numera-Wiz/releases), verify its checksum and signature, and extract it to a writable directory.

| Platform | Binary path |
| --- | --- |
| Windows x64 / ARM64 | `bin/numera-wiz.exe` (or `numera-wiz.exe` in portable archives) |
| Linux x64 / ARM64 | `bin/numera-wiz` (or `./numera-wiz` in portable archives) |

Full download, single-binary layout, and release verification instructions (SHA-256 checksums, RSA-3072 `.sig`, Windows Authenticode, and GitHub provenance) live in [docs/INSTALL.md](docs/INSTALL.md). For a worked clip export using the bundled sample at [examples/quickstart/clip.mkv](examples/quickstart/clip.mkv), see [docs/manuals/QUICKSTART.md](docs/manuals/QUICKSTART.md).

## CLI and MCP usage

Inspect active commands, schemas, and installed FFmpeg capabilities before submitting work:

```sh
numera-wiz doctor
numera-wiz commands list
numera-wiz commands schema media.encode
numera-wiz media capabilities inspect
```

On Windows PowerShell 7:

```powershell
& '.\bin\numera-wiz.exe' --data-dir 'C:\Media\NumeraData' commands list
```

Launch the MCP adapter over `stdio` or loopback HTTP on port `1578`:

```sh
# Discovery-only stdio MCP (default agent profile)
numera-wiz --data-dir /absolute/numera-data --access-profile agent bridge --transport stdio

# Scoped loopback HTTP API and MCP listener
numera-wiz --data-dir /absolute/numera-data serve --port 1578 --access-profile operator --token-file /private/token

# Print a client config fragment (claude, codex, cursor, or generic)
numera-wiz --data-dir /absolute/numera-data agents setup --client codex
```

Task-specific manuals:

- [GUI](docs/manuals/GUI.md)
- [CLI](docs/manuals/CLI.md)
- [MCP](docs/manuals/MCP.md)
- [Projects & timeline](docs/manuals/PROJECTS.md)
- [MuxCls cleanup](docs/manuals/MuxCls.md)
- [RGB curves](docs/manuals/CURVES.md) and [Clip Minimax](docs/manuals/MINIMAX.md)
- [Sequence marker navigation](docs/manuals/SEQUENCE_MARKER_NAVIGATION.md)
- [Agent and plugin setup](docs/agents/README.md)

## Runtime logging

CLI diagnostics go to stderr so stdout stays clean for JSON results and MCP protocol traffic. Every line uses UTC RFC 3339 timestamps and severity tags (`ERROR`, `WARNING`, `INFO`, `DEBUG`).

The local owner writes bounded JSON Lines under `<data-dir>/logs/`:

- Active file: `owner.jsonl`
- Rotated history: `owner.1.jsonl` through `owner.4.jsonl` (5 files total, 2 MiB max per file, 16 KiB max per record)
- Automatic redaction replaces sensitive fields (`bearer`, `token`, `password`, `authorization`, `credential`, `replay_scope`, `idempotency_key`, `headers`, `request`, `response`, `params`, `context`, `error`) with `<redacted>`

Check active log health with:

```sh
numera-wiz --data-dir /absolute/numera-data logs status
```

## Architecture and security

Every surface sends typed requests to the same local owner port, which enforces access profiles, path admission, plan hashes, and bounded FFmpeg/ffprobe subprocess execution. Durable state sits in `redb` inside `--data-dir`. The workspace sets `unsafe_code = "deny"` and `clippy::await_holding_lock = "deny"`.

See [docs/architecture.md](docs/architecture.md) for the crate map and [SECURITY.md](SECURITY.md) for vulnerability reporting, trust boundaries, and secret-scanning details. [CONTRIBUTING.md](CONTRIBUTING.md) covers build and review expectations. Change history is in [CHANGELOG.md](CHANGELOG.md).

## Author

[KiaroSama](https://github.com/KiaroSama) ([Kiaro.Sama.Dev@gmail.com](mailto:Kiaro.Sama.Dev@gmail.com))

## License

Copyright KiaroSama. Numera Wiz is licensed under [GPL-3.0-or-later](LICENSE); see [THIRD-PARTY-NOTICES.md](THIRD-PARTY-NOTICES.md) for third-party attributions and [assets/branding/README.md](assets/branding/README.md) for logo provenance.

## Donate

Send donations only on the network listed for the address.

| Currency | Network | Address |
| --- | --- | --- |
| Bitcoin (BTC) | Bitcoin | `bc1qmth5m03pu5hujw5xw5jmywam3jj3sqwqupesdt` |
| USDT, BNB, USDC, etc. | BEP20 | `0x0Bd0BA443a8B9cf15922bf7f0Bb0a4b495fD06Ef` |
| USDT, TRX, USDC, etc. | TRC20 | `TWBA3xFTqgZAeAYMxqo85xWnzvty3DcAhw` |
| Ethereum (ETH) | ERC20 | `0x0Bd0BA443a8B9cf15922bf7f0Bb0a4b495fD06Ef` |
| TON | TON | `UQCN8Umo_OfOWqImZetQsrNStPcmLkMAKajFyiCOhso23NDb` |
| Litecoin (LTC) | LTC | `ltc1qntqnnrunadurnw4cshv3qgspywrueyyeyngwuy` |
| Solana (SOL) | Solana | `7B2wkczUjmkDhETwQuknBL8sUsbuV7nErxc317TmQuwR` |
| Polygon (POL) | Polygon | `0x0Bd0BA443a8B9cf15922bf7f0Bb0a4b495fD06Ef` |
