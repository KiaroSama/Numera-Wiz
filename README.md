<div align="center">

<img src="assets/branding/numera-wiz.png" alt="Numera Wiz logo" width="240" />

# Numera Wiz

**Rust and FFmpeg video editor and media suite powered by Tauri v2, Next.js, TypeScript, and `wgpu 31` (`DX12` / `Vulkan`).**

[![CI](https://img.shields.io/github/actions/workflow/status/KiaroSama/Numera-Wiz/ci.yml?branch=main&label=CI&style=flat-square)](https://github.com/KiaroSama/Numera-Wiz/actions/workflows/ci.yml)
[![coverage](https://img.shields.io/endpoint?url=https://kiarosama.github.io/Numera-Wiz/coverage-badge.json&style=flat-square)](https://github.com/KiaroSama/Numera-Wiz/actions/workflows/ci.yml)
[![Gitleaks](https://img.shields.io/github/actions/workflow/status/KiaroSama/Numera-Wiz/gitleaks.yml?branch=main&event=push&label=Gitleaks&style=flat-square)](https://github.com/KiaroSama/Numera-Wiz/actions/workflows/gitleaks.yml)
[![License](https://img.shields.io/github/license/KiaroSama/Numera-Wiz?style=flat-square&color=2563eb)](LICENSE)
[![Latest tag](https://img.shields.io/github/v/tag/KiaroSama/Numera-Wiz?sort=semver&style=flat-square&color=ea580c&label=tag)](https://github.com/KiaroSama/Numera-Wiz/tags)
[![Rust 1.101.0](https://img.shields.io/badge/Rust-1.101.0-8b5cf6?style=flat-square)](rust-toolchain.toml)
[![Platforms: Windows and Linux x64/ARM64](https://img.shields.io/badge/platform-Windows%20x64%2Farm64%20%7C%20Linux%20x64%2Farm64-0891b2?style=flat-square)](.github/workflows/release.yml)
[![Install: Signed MSI and portable](https://img.shields.io/badge/install-Signed%20MSI%20%7C%20portable-4f46e5?style=flat-square)](docs/INSTALL.md)
[![Signing: Authenticode and RSA-3072](https://img.shields.io/badge/signing-Authenticode%20%7C%20RSA--3072-475569?style=flat-square)](docs/INSTALL.md#verify-a-release)
[![Tutorial: 0 to 100 guide](https://img.shields.io/badge/tutorial-0%20to%20100%20guide-0284c7?style=flat-square)](docs/TUTORIAL.md)
[![Repository size](https://img.shields.io/github/repo-size/KiaroSama/Numera-Wiz?style=flat-square&color=ca8a04&label=size)](https://github.com/KiaroSama/Numera-Wiz)
[![UI: Tauri v2 and Next.js](https://img.shields.io/badge/UI-Tauri%20v2%20%7C%20Next.js-0d9488?style=flat-square)](docs/DESIGN.md)
[![Media engine: FFmpeg 9.1](https://img.shields.io/badge/media-FFmpeg%209.1-15803d?style=flat-square)](#requirements)
[![MCP: stdio and HTTP port 1578](https://img.shields.io/badge/MCP-stdio%20%7C%20HTTP%201578-7c3aed?style=flat-square)](docs/agents/README.md)
[![Agent plugins: 14 harnesses](https://img.shields.io/badge/plugins-14%20harnesses-c2410c?style=flat-square)](docs/agents/README.md)
[![Support donations](https://img.shields.io/badge/Support-donations-d04a9a?style=flat-square)](#donate)

</div>

Numera Wiz edits timelines, inspects streams, cleans tracks, and runs FFmpeg jobs from two synchronized local binaries: **`Numera Wiz`** (`Numera Wiz.exe` on Windows) for the Tauri v2 + Next.js Desktop Studio, embedded offline Web UI, CLI, and MCP, and **`Numera-Wiz-cli`** (`Numera-Wiz-cli.exe` on Windows) as the dedicated headless CLI and MCP bridge. Desktop Studio, embedded Web UI, `Numera-Wiz-cli`, and MCP (`stdio` and loopback HTTP on port `1578`) stay at 100% parity through one shared Rust command registry ([ADR-0001](docs/adr/0001-surface-parity-gui-web-cli-mcp.md)). No Python, Node.js, or PowerShell runtime is needed to run the app.

Read the complete step-by-step guide in [docs/TUTORIAL.md](docs/TUTORIAL.md).

## What it does

- **Studio media editing and effects:** 4-quadrant docked studio with independently resizable splitters, monitor rulers, draggable guides with magnetic snap, interactive crop overlay, timelines, bins, markers, undo history, RGB curves, minimax filters, and contact sheets.
- **Quick Tools and FFmWiz workflows:** GIF, Boomerang, Loop, and Thumbnail planners, PiP/Overlay/Stack compositing, multi-part splitting with output size estimation, `1.5` / `150%` / `+6dB` volume parsing, picture look presets, probing, HTML/text/JSON reports, ALE logs, packet cuts and joins, loudness edits, H.264/HEVC/AV1/VP9 GPU encoding, subtitle burning, cover art edits, and interactive `Numera-Wiz-cli wizard`.
- **Stream cleanup and MuxCls parity in Rust:** exact original-index and per-type position selection for removing audio or subtitle tracks, updating dispositions, editing Matroska and MP4 tags, reviewing chapters, smart language-aware naming, recursion safety guards, RIFF/RF64 cue inspection, and interactive `Numera-Wiz-cli mux-clean`.
- **Smart FFmpeg detection and custom storage:** finds system FFmpeg automatically (`PATH`, WinGet, Scoop, Chocolatey, POSIX dirs) or accepts a custom path in **Preferences -> FFmpeg Engine** without bundling duplicate copies. Move `cache_dir` and `temp_dir` off drive `C:` via Preferences, `NW_CACHE_DIR`/`NW_TEMP_DIR`, or portable `storage-paths.json`.
- **Reviewable plans and durable jobs:** every media change builds an immutable plan with a hash before execution. Accepted jobs persist in a local `redb` store and survive client exits.
- **CLI and MCP automation:** `Numera-Wiz-cli` exposes the live command registry over CLI and MCP (`stdio` or loopback HTTP on port `1578`). Default `agent` access is discovery-only until the owner grants a scoped profile.
- **Multi-harness plugins:** 15 synced manifests (14 JSON + Hermes YAML) covering 14 agent harnesses. In Claude Code, run `/plugin install numera-wiz --marketplace KiaroSama/Numera-Wiz`.

## Requirements

| Requirement | Supported values |
| --- | --- |
| Operating systems | Windows x64, Windows ARM64, Linux x64, Linux ARM64 |
| State filesystem | NTFS (Windows) or ext4 (Linux) for `--data-dir` |
| Media engine | System FFmpeg / ffprobe 6.1+ / 9.1 (auto-detected) or custom path configured in Preferences / `--components-dir` |
| Browser UI | Modern Chromium, Firefox, or Safari (served locally on `127.0.0.1:1578`) |

GPU encoding routes (`h264_nvenc`, `hevc_nvenc`, `av1_nvenc`, `vulkan`, `amf`, `qsv`, `vaapi`, `d3d11va`) require a matching physical device and explicit capability check. CPU FFmpeg execution remains available as fallback.

## Studio workspaces

Launch `Numera Wiz` (`Numera Wiz.exe` on Windows) to open the desktop app with its unified 38 px custom title bar, native `wgpu 31` surface (`DirectX 12` default on Windows for hardware swapchain output and NVIDIA Overlay support, runtime-switchable to `Vulkan`), and built-in **Demo Project** (`Ocean_Sunset.mp4`, `Aurora_Timelapse.mp4`, `City_Night_Drive.mp4`, `Desert_Dunes.mp4`, `Misty_Forest.mp4`, `Neon_Loop.mov`, `Ambient_Score.wav`). Run `Numera-Wiz-cli serve --open-browser` for the same interface in a browser. Open **Preferences** (`Ctrl+,`) to choose from 14 studio palettes, brightness offset, accent swatches and custom `#RRGGBB` hex colors, `14 px` default font size, storage paths, guides/snapping, GPU backend, and custom FFmpeg paths. Single-key shortcuts work identically on English and Persian (`FA`) keyboards via physical key codes.

| Workspace | What you do there |
| --- | --- |
| **Import** | Eight tool tabs: `Stream Cleanup`, `Quick Tools`, `Probe & Reports`, `Cut & Join`, `Audio & Loudness`, `Encode & Retime`, `Subtitles & Covers`, and `Engine & Import` |
| **Edit** | 6-panel docked NLE (`Source`, `Program`, `Properties`, `Project` amber-folder bins, 17-tool vertical rail, `Main Edit` timeline, and `Aud` dB/LUFS meter) with independent splitters and 9 workspace presets |
| **Export** | 3-column Export Studio with GPU settings and live FFmpeg command preview reflecting active encoder and hardware decode flags |
| **Effects** | Responsive multi-column card browser and full FFmpeg effect catalog |
| **Commands** | Searchable catalog and JSON schema inspector |

## Quick start and install

Download the edition and archive for your platform from [GitHub Releases](https://github.com/KiaroSama/Numera-Wiz/releases), verify its checksum and signature, and install or extract it.

| Release edition | Archive names | Contents |
| --- | --- | --- |
| Windows MSI Installer | `Numera-Wiz-v2.0.0-windows-{x64,arm64}.msi` | Signed WiX v5 MSI supporting custom install directory, Control Panel entry, and signed in-folder `Uninstall.exe` (no bundled FFmpeg) |
| Portable Desktop + Web + CLI + MCP | `Numera-Wiz-v2.0.0-{windows-x64.zip,windows-arm64.zip,linux-x64.tar.gz,linux-arm64.tar.gz}` | `bin/Numera Wiz[.exe]`, `bin/Numera-Wiz-cli[.exe]`, embedded Next.js static UI, logo, docs, and skills (no bundled FFmpeg) |
| Dedicated Agent CLI + MCP | `Numera-Wiz-cli-v2.0.0-{windows-x64.zip,windows-arm64.zip,linux-x64.tar.gz,linux-arm64.tar.gz}` | Headless `Numera-Wiz-cli[.exe]` only |
| Standalone Web UI | `Numera-Wiz-v2.0.0-web.zip` | Static Next.js browser edition built from `apps/studio-web` |

Detailed setup, checksum checks, RSA-3072 `.sig` verification, Authenticode checks, and provenance live in [docs/INSTALL.md](docs/INSTALL.md). For a worked clip export using [examples/quickstart/clip.mkv](examples/quickstart/clip.mkv), see [docs/manuals/QUICKSTART.md](docs/manuals/QUICKSTART.md).

## CLI and MCP usage

```sh
Numera-Wiz-cli doctor
Numera-Wiz-cli ffmpeg-status
Numera-Wiz-cli wizard
Numera-Wiz-cli mux-clean
Numera-Wiz-cli commands list
Numera-Wiz-cli gpu status --probe
Numera-Wiz-cli gpu configure --mode max-throughput --zero-copy true
Numera-Wiz-cli gpu benchmark --codec h264 --frames 60
```

On Windows PowerShell 7:

```powershell
& '.\bin\Numera-Wiz-cli.exe' --data-dir 'D:\NumeraWiz\data' commands list
```

Launch MCP over `stdio` or loopback HTTP on port `1578`:

```sh
Numera-Wiz-cli --data-dir /absolute/numera-data --access-profile agent bridge --transport stdio
Numera-Wiz-cli --data-dir /absolute/numera-data agents setup --client codex
```

Task-specific manuals:

- [Complete 0-to-100 Tutorial](docs/TUTORIAL.md)
- [GUI](docs/manuals/GUI.md) | [CLI](docs/manuals/CLI.md) | [MCP](docs/manuals/MCP.md)
- [Projects & timeline](docs/manuals/PROJECTS.md) | [MuxCls cleanup](docs/manuals/MuxCls.md)
- [RGB curves](docs/manuals/CURVES.md) | [Clip Minimax](docs/manuals/MINIMAX.md)
- [Sequence marker navigation](docs/manuals/SEQUENCE_MARKER_NAVIGATION.md)
- [Agent and plugin setup](docs/agents/README.md)

## Runtime logging

CLI diagnostics go to stderr so stdout stays clean for JSON results and MCP protocol traffic. Every line uses UTC RFC 3339 timestamps and severity tags (`ERROR`, `WARNING`, `INFO`, `DEBUG`).

The local owner writes bounded JSON Lines under `<data-dir>/logs/` (`owner.jsonl` plus rotated `owner.1.jsonl` through `owner.4.jsonl`, 2 MiB max per file, 16 KiB max per record) with automatic secret redaction. Inspect status with:

```sh
Numera-Wiz-cli --data-dir /absolute/numera-data logs status
```

## Architecture and security

Every surface sends typed requests to the same local owner port, which enforces access profiles, path admission, plan hashes, and bounded FFmpeg/ffprobe subprocess execution. Durable state sits in `redb` inside `--data-dir`. The workspace sets `unsafe_code = "deny"` and `clippy::await_holding_lock = "deny"`.

See [docs/architecture.md](docs/architecture.md), [ADR-0001](docs/adr/0001-surface-parity-gui-web-cli-mcp.md), [SECURITY.md](SECURITY.md), [CONTRIBUTING.md](CONTRIBUTING.md), and [CHANGELOG.md](CHANGELOG.md).

## Author

[KiaroSama](https://github.com/KiaroSama) ([Kiaro.Sama.Dev@gmail.com](mailto:Kiaro.Sama.Dev@gmail.com))

## License

Copyright KiaroSama. Numera Wiz is licensed under [GPL-3.0-or-later](LICENSE).

## Donate

If this project helps you, donations are appreciated.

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
