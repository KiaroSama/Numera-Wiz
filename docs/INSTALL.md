# Install and verify Numera Wiz

Numera Wiz ships three synchronized release editions for 64-bit Windows and Linux:

| Release edition | Archive names | Binaries / contents |
| --- | --- | --- |
| **Portable Desktop + Web + CLI + MCP** | `Numera-Wiz-v1.2.0-{windows-x64.zip,windows-arm64.zip,linux-x64.tar.gz,linux-arm64.tar.gz}` | `bin/Numera-Wiz[.exe]` (Desktop GUI, embedded Web WASM UI, CLI, MCP) and `bin/Numera-Wiz-cli[.exe]` (headless agent CLI + MCP), plus bundled FFmpeg/ffprobe 9.1 in `components/` |
| **Windows Installer & Uninstaller** | `Numera-Wiz-v1.2.0-windows-{x64,arm64}-setup.exe` | Signed Inno Setup 6 installer creating `unins000.exe`, Control Panel entry, Start Menu shortcuts, and optional `/PURGEDATA` cleanup |
| **Dedicated Agent CLI + MCP** | `Numera-Wiz-cli-v1.2.0-{windows-x64.zip,windows-arm64.zip,linux-x64.tar.gz,linux-arm64.tar.gz}` | `Numera-Wiz-cli[.exe]` only (never opens a GUI window; prints help with no subcommand) |
| **Standalone Web WASM** | `Numera-Wiz-v1.2.0-web.zip` | Static browser edition compiled from `nw-ui` |

All four surfaces stay permanently at 100% parity ([ADR-0001](adr/0001-surface-parity-gui-web-cli-mcp.md)). No Python, Node.js, or PowerShell runtime is required to run either binary or the MCP bridge.

## Download

Get the release edition and archive that match your OS and CPU architecture from [GitHub Releases](https://github.com/KiaroSama/Numera-Wiz/releases):

| Platform | Archive suffix | Portable binary paths | CLI-only binary path |
| --- | --- | --- | --- |
| Windows x64 | `windows-x64.zip` | `bin/Numera-Wiz.exe` and `bin/Numera-Wiz-cli.exe` | `Numera-Wiz-cli.exe` |
| Windows ARM64 | `windows-arm64.zip` | `bin/Numera-Wiz.exe` and `bin/Numera-Wiz-cli.exe` | `Numera-Wiz-cli.exe` |
| Linux x64 | `linux-x64.tar.gz` | `bin/Numera-Wiz` and `bin/Numera-Wiz-cli` | `./Numera-Wiz-cli` |
| Linux ARM64 | `linux-arm64.tar.gz` | `bin/Numera-Wiz` and `bin/Numera-Wiz-cli` | `./Numera-Wiz-cli` |

Standalone portable packages embed their validated FFmpeg 9.1 (`n9.1-56-ge31618adba`), ffprobe 9.1, and browser WASM assets inside `components/` (auto-discovered by both `bin/Numera-Wiz[.exe]` and `bin/Numera-Wiz-cli[.exe]`). Bare development executables require an explicit `--components-dir` containing both `ffmpeg` and `ffprobe` (`ffmpeg.exe` and `ffprobe.exe` on Windows).

### Filesystem requirement

Pass `--data-dir <path>` pointing to a writable local directory on a supported filesystem:

- **Windows:** NTFS
- **Linux:** ext4

If startup returns `RESTORATION_UNAVAILABLE`, point `--data-dir` at a local NTFS or ext4 volume instead of an overlay or network share.

## Verify a release

Check the archive before extracting or running it. Every published release includes `SHA256SUMS.txt` alongside detached RSA-3072 signatures (`.sig`) for signed artifacts.

### 1. SHA-256 checksum

Linux:

```sh
sha256sum -c SHA256SUMS.txt --ignore-missing
```

Windows PowerShell 7:

```powershell
Get-FileHash -Algorithm SHA256 '.\Numera-Wiz-v1.2.0-windows-x64.zip'
Select-String -Path '.\SHA256SUMS.txt' -SimpleMatch 'Numera-Wiz-v1.2.0-windows-x64.zip'
```

Confirm the printed hash matches the corresponding line in `SHA256SUMS.txt`.

### 2. Detached RSA-3072 / SHA-256 signature

When the release provides a public key (`publisher-rsa3072.pem`) and detached `.sig` file, verify the archive or binary with OpenSSL:

```sh
openssl dgst -sha256 -verify publisher-rsa3072.pem \
  -signature Numera-Wiz-v1.2.0-linux-x64.tar.gz.sig \
  Numera-Wiz-v1.2.0-linux-x64.tar.gz
```

OpenSSL prints `Verified OK` on a valid match.

### 3. Windows Authenticode signature

On Windows PowerShell 7, check the extracted executables:

```powershell
Get-AuthenticodeSignature '.\bin\Numera-Wiz.exe', '.\bin\Numera-Wiz-cli.exe' | Format-List Path, Status, SignerCertificate, StatusMessage
```

For a signed release binary, `Status` must be `Valid`. Unsigned initial/development builds report `NotSigned`; only proceed with them if you intentionally fetched an unsigned pre-release and verified its `SHA256SUMS.txt` entry.

### 4. GitHub build provenance

If the GitHub CLI (`gh`) is installed, verify the workflow attestation:

```sh
gh attestation verify Numera-Wiz-v1.2.0-linux-x64.tar.gz --repo KiaroSama/Numera-Wiz
```

Confirm the attestation points to the expected `KiaroSama/Numera-Wiz` release commit and tag.

## First run

### Desktop app

Run `Numera-Wiz` with no subcommand to open the Studio window:

- Windows PowerShell 7: `& '.\bin\Numera-Wiz.exe' --data-dir 'C:\Media\NumeraData'`
- Linux: `./bin/Numera-Wiz --data-dir "$HOME/.local/share/numera-wiz"`

On Linux, you can install the desktop launcher by placing `Numera-Wiz` on `PATH` and copying `assets/branding/numera-wiz.desktop` to `~/.local/share/applications/` and `assets/branding/numera-wiz.png` to `~/.local/share/icons/hicolor/256x256/apps/numera-wiz.png`.

### Browser UI

Launch the same UI over loopback HTTP port `1578`:

```sh
Numera-Wiz --data-dir /absolute/numera-data serve --port 1578 --open-browser
```

A busy port returns `PORT_IN_USE` rather than silently switching ports.

### Verify readiness

Check the active FFmpeg/ffprobe component profile and command registry with the headless CLI binary:

```sh
Numera-Wiz-cli --data-dir /absolute/numera-data doctor
Numera-Wiz-cli --data-dir /absolute/numera-data commands list
```

For a worked first encode using the bundled clip, follow [docs/manuals/QUICKSTART.md](manuals/QUICKSTART.md). For AI client and MCP setup, see [docs/agents/README.md](agents/README.md).

## Logs location

Owner logs are written as bounded JSON Lines under `<data-dir>/logs/`:

- `owner.jsonl` (current log)
- `owner.1.jsonl` through `owner.4.jsonl` (rotated backups; 5 files max, 2 MiB each, 16 KiB max per record)

Timestamps use UTC RFC 3339 format. Sensitive fields such as tokens, credentials, headers, and request payloads are replaced with `<redacted>`. CLI diagnostics print to stderr so stdout stays reserved for command JSON or MCP protocol frames. Run `Numera-Wiz-cli --data-dir <path> logs status` to inspect writer health.
