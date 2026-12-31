# Release Engineering and Signing

Releases build exclusively in GitHub Actions (`.github/workflows/release.yml`) from a tagged or pinned commit SHA matching `Cargo.toml` (`version = "1.3.0"`). Signed artifacts publish only from the protected `numera-signing` deployment environment.

## CI test FFmpeg 9.1 pins

Release archives do **not** bundle duplicate FFmpeg binaries. Users bring their own FFmpeg 9.1 (detected automatically on `PATH`, WinGet, Scoop, Chocolatey, or POSIX dirs, or configured in **Preferences -> FFmpeg Engine**). Cloud CI downloads, SHA-256 verifies, and tests against FFmpeg and `ffprobe` `9.1` (`n9.1-56-ge31618adba`) from `FFmpeg-Builds` release `autobuild-2026-12-23-12-40`:

| Platform | Upstream archive | SHA-256 |
| --- | --- | --- |
| `windows-x64` | `ffmpeg-n9.1-56-ge31618adba-win64-gpl-9.1.zip` | `add4d9fbd87a03df124c1f91527dca35ea04281ec198a60bae65638927c09a11` |
| `windows-arm64` | `ffmpeg-n9.1-56-ge31618adba-winarm64-gpl-9.1.zip` | `ac0263502cb7964f9e5652244749f1081b3fdf1be28993c1c45022e8e6379895` |
| `linux-x64` | `ffmpeg-n9.1-56-ge31618adba-linux64-gpl-9.1.tar.xz` | `808e45cac2689b10ae7191263da9030b6b35d5e46c7551e4fa0b8d69dad7e6c3` |
| `linux-arm64` | `ffmpeg-n9.1-56-ge31618adba-linuxarm64-gpl-9.1.tar.xz` | `d2dbeeb3c7011ed9a5628e97e02dc49589d3ce5ccb167279652c25b42f7f9f41` |

Any hash mismatch aborts the CI job.

## 11-deliverable release matrix (v2.0.0)

Version `2.0.0` targets **64-bit Windows and Linux only** plus the standalone browser edition. macOS binaries are **not** built or shipped in `v2.0.0`.

| # | Deliverable filename | Contents |
| --- | --- | --- |
| 1 | `Numera-Wiz-v2.0.0-windows-x64.zip` | `bin/Numera Wiz.exe`, `bin/Numera-Wiz-cli.exe`, embedded Next.js UI, logo, docs, skills (no bundled FFmpeg) |
| 2 | `Numera-Wiz-v2.0.0-windows-arm64.zip` | `bin/Numera Wiz.exe`, `bin/Numera-Wiz-cli.exe`, embedded Next.js UI, logo, docs, skills (no bundled FFmpeg) |
| 3 | `Numera-Wiz-v2.0.0-windows-x64.msi` | Signed WiX v5 `.msi` installer (`WixUI_InstallDir`, custom folder, signed `Uninstall.exe`, Control Panel entry, no bundled FFmpeg) |
| 4 | `Numera-Wiz-v2.0.0-windows-arm64.msi` | Signed WiX v5 `.msi` installer (`WixUI_InstallDir`, custom folder, signed `Uninstall.exe`, Control Panel entry, no bundled FFmpeg) |
| 5 | `Numera-Wiz-v2.0.0-linux-x64.tar.gz` | `bin/Numera Wiz`, `bin/Numera-Wiz-cli`, embedded Next.js UI, logo, desktop assets, docs, skills (no bundled FFmpeg) |
| 6 | `Numera-Wiz-v2.0.0-linux-arm64.tar.gz` | `bin/Numera Wiz`, `bin/Numera-Wiz-cli`, embedded Next.js UI, logo, desktop assets, docs, skills (no bundled FFmpeg) |
| 7 | `Numera-Wiz-cli-v2.0.0-windows-x64.zip` | `Numera-Wiz-cli.exe` only |
| 8 | `Numera-Wiz-cli-v2.0.0-windows-arm64.zip` | `Numera-Wiz-cli.exe` only |
| 9 | `Numera-Wiz-cli-v2.0.0-linux-x64.tar.gz` | `Numera-Wiz-cli` only |
| 10 | `Numera-Wiz-cli-v2.0.0-linux-arm64.tar.gz` | `Numera-Wiz-cli` only |
| 11 | `Numera-Wiz-v2.0.0-web.zip` | Standalone Next.js static export (`out/`) UI bundle built from `apps/studio-web` |

Each deliverable is accompanied by `<file>.sha256` and `<file>.sig`.

## Code signing and checksums

All signing executes inside the GitHub Actions `numera-signing` environment using repository secrets (`NUMERA_SIGNING_PFX_BASE64`, `NUMERA_SIGNING_PASSWORD`). Temporary PFX and PEM key files are deleted before upload.

- **Windows Authenticode:** `signtool.exe` signs `Numera Wiz.exe`, `Numera-Wiz-cli.exe`, `Uninstall.exe`, and the `.msi` installer with SHA-256 and DigiCert RFC 3161 timestamping (`http://timestamp.digicert.com`). The workflow verifies the signer thumbprint against `docs/signing/publisher.json` when present.
- **Detached RSA-3072 archive signatures:** OpenSSL signs every archive (`.sig`) and the aggregate `SHA256SUMS` manifest (`SHA256SUMS.sig`). The workflow runs a negative test flipping one byte of the web archive to confirm signature rejection.
- **Published verification files:** `SHA256SUMS`, `SHA256SUMS.sig`, `publisher-cert.pem`, and `publisher-key.pem` ship alongside the 11 deliverables.

## Live coverage badge (GitHub Pages)

CI publishes exact measured coverage (enforcing `>85%`) as a Shields.io endpoint JSON on GitHub Pages so the README coverage badge stays live and never renders `invalid`. Verify HTTP `200`, valid `<svg>`, exact numeric `%`, and green/red semantic colors on Badges #1 (`CI`), #2 (`coverage`), and #3 (`Gitleaks`) after publishing.

## Release checklist

1. Confirm `Cargo.toml` version matches the release tag (`v2.0.0`) and `CHANGELOG.md` is current.
2. Confirm exact-SHA CI is green (`>85%` coverage, `Gitleaks` executed and passing, `CodeQL` green).
3. Confirm `Semgrep` and `Snyk` scans report zero unfixed valid findings.
4. Run `.github/workflows/release.yml` and confirm all 11 deliverables, `.sha256`, `.sig`, `SHA256SUMS`, `SHA256SUMS.sig`, `publisher-cert.pem`, and `publisher-key.pem` uploaded cleanly.
5. Verify README badges #1, #2, and #3 return HTTP `200` with valid SVG and no `invalid` text.
6. Confirm stale merged branches are deleted both locally and remotely.
7. Record owner RTX 4070 Ti qualification receipt status truthfully (see [gpu-qualification.md](gpu-qualification.md)).
