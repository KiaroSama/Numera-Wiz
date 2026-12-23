# Changelog

All notable changes to Numera Wiz are documented in this file.

## v1.0.0 (2026-12-23)

First public v1.0.0 baseline for Numera Wiz as a Pure Rust and FFmpeg media editor and utility suite.

### Added

- **Pure Rust workspace:** `nw-domain`, `nw-platform`, `nw-engine`, `nw-store`, `nw-service`, `nw-ui`, `apps/numera-wiz`, and `xtask` targeting Rust `1.100.1` (edition `2024`) with `unsafe_code = "deny"` and `clippy::await_holding_lock = "deny"`.
- **Studio UI (desktop and WASM):** `eframe`/`egui` shell with `Media Tools`, `Projects & Edit`, `Color & Effects`, and `Commands` workspaces plus `Dark`, `Medium`, and `Light` themes modeled around FilmCraft and EffectCraft workflows.
- **Media Tools workspaces:** seven tabs covering `Stream Cleanup`, `Probe & Reports`, `Cut & Join`, `Audio & Loudness`, `Encode & Retime`, `Subtitles & Covers`, and `Engine & Import`.
- **FFmWiz utility baseline (F01 through F15):** probing, HTML/text/JSON inventory reports, Avid ALE clip logs, packet cuts and joins, track append, audio loudness and volume edits, H.264/HEVC/AV1/VP9 encoding, video retiming, scene detection, subtitle burning, cover art edits, contact sheets, and typed FFmWiz settings import.
- **MuxCls Rust rewrite:** exact original-index and per-type position track removal, disposition updates, Matroska and MP4 tag edits, chapter review and FFmetadata exchange, RIFF/RF64 cue inspection, and video signaling checks.
- **Durable local owner and storage:** `redb`-backed state with immutable plan hashing, replay scopes, idempotency keys, background job persistence, and bounded rotating JSON Lines logging under `<data-dir>/logs/owner.jsonl` with automatic field redaction.
- **CLI and MCP transports:** shared live command registry across CLI subcommands, canonical `request`, official MCP `stdio` bridge, and loopback HTTP `/mcp` on port `1578`, with discovery-only default `agent` access and scoped owner-issued bearer profiles.
- **Multi-harness agent integration:** root and client plugin manifests, `agents setup` config generator (`claude`, `codex`, `cursor`, `generic`), standalone MCP templates, Claude Code loopback HTTP PowerShell launcher, and shared `skills/numera-wiz/` workflow instructions.
- **Packaging and release docs:** four-target 64-bit layout (`windows-x64`, `windows-arm64`, `linux-x64`, `linux-arm64`) with SHA-256 checksums, RSA-3072 signature verification, Windows Authenticode checks, and GitHub attestation steps in [docs/INSTALL.md](docs/INSTALL.md).
- **Security and CI gates:** `Gitleaks` secret-scanning workflow backed by `xtask/security-scan`, `ci.yml` build and verification workflows, `workflow_dispatch` release/qualification gating, and contributor policies for `Snyk`, `Semgrep`, `CodeQL`, and the 800-line file ceiling.
