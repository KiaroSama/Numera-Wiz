# Install and verify Numera Wiz

Numera Wiz ships as a standalone Rust executable for 64-bit Windows and Linux. No Python, Node.js, or PowerShell runtime is required to run the app or its MCP bridge.

## Download

Get the release archive that matches your OS and CPU architecture from [GitHub Releases](https://github.com/KiaroSama/Numera-Wiz/releases):

| Platform | Archive suffix | Default binary path |
| --- | --- | --- |
| Windows x64 | `windows-x64.zip` | `bin/numera-wiz.exe` (or `numera-wiz.exe` in portable archives) |
| Windows ARM64 | `windows-arm64.zip` | `bin/numera-wiz.exe` (or `numera-wiz.exe` in portable archives) |
| Linux x64 | `linux-x64.tar.gz` | `bin/numera-wiz` (or `./numera-wiz` in portable archives) |
| Linux ARM64 | `linux-arm64.tar.gz` | `bin/numera-wiz` (or `./numera-wiz` in portable archives) |

Keep one executable per installation under `bin/` (or your chosen portable folder). Standalone release packages embed their validated FFmpeg, ffprobe, and browser WASM assets. Bare development executables require an explicit `--components-dir` containing both `ffmpeg` and `ffprobe` (`ffmpeg.exe` and `ffprobe.exe` on Windows).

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
Get-FileHash -Algorithm SHA256 '.\numera-wiz-windows-x64.zip'
Select-String -Path '.\SHA256SUMS.txt' -SimpleMatch 'numera-wiz-windows-x64.zip'
```

Confirm the printed hash matches the corresponding line in `SHA256SUMS.txt`.

### 2. Detached RSA-3072 / SHA-256 signature

When the release provides a public key (`publisher-rsa3072.pem`) and detached `.sig` file, verify the archive or binary with OpenSSL:

```sh
openssl dgst -sha256 -verify publisher-rsa3072.pem \
  -signature numera-wiz-linux-x64.tar.gz.sig \
  numera-wiz-linux-x64.tar.gz
```

OpenSSL prints `Verified OK` on a valid match.

### 3. Windows Authenticode signature

On Windows PowerShell 7, check the extracted executable:

```powershell
Get-AuthenticodeSignature '.\bin\numera-wiz.exe' | Format-List Status, SignerCertificate, StatusMessage
```

For a signed release binary, `Status` must be `Valid`. Unsigned initial/development builds report `NotSigned`; only proceed with them if you intentionally fetched an unsigned pre-release and verified its `SHA256SUMS.txt` entry.

### 4. GitHub build provenance

If the GitHub CLI (`gh`) is installed, verify the workflow attestation:

```sh
gh attestation verify numera-wiz-linux-x64.tar.gz --repo KiaroSama/Numera-Wiz
```

Confirm the attestation points to the expected `KiaroSama/Numera-Wiz` release commit and tag.

## First run

### Desktop app

Run the binary with no subcommand to open the Studio window:

- Windows PowerShell 7: `& '.\bin\numera-wiz.exe' --data-dir 'C:\Media\NumeraData'`
- Linux: `./bin/numera-wiz --data-dir "$HOME/.local/share/numera-wiz"`

On Linux, you can install the desktop launcher by placing `numera-wiz` on `PATH` and copying `assets/branding/numera-wiz.desktop` to `~/.local/share/applications/` and `assets/branding/numera-wiz.png` to `~/.local/share/icons/hicolor/256x256/apps/numera-wiz.png`.

### Browser UI

Launch the same UI over loopback HTTP port `1578`:

```sh
numera-wiz --data-dir /absolute/numera-data serve --port 1578 --open-browser
```

A busy port returns `PORT_IN_USE` rather than silently switching ports.

### Verify readiness

Check the active FFmpeg/ffprobe component profile and command registry:

```sh
numera-wiz --data-dir /absolute/numera-data doctor
numera-wiz --data-dir /absolute/numera-data commands list
```

For a worked first encode using the bundled clip, follow [docs/manuals/QUICKSTART.md](manuals/QUICKSTART.md). For AI client and MCP setup, see [docs/agents/README.md](agents/README.md).

## Logs location

Owner logs are written as bounded JSON Lines under `<data-dir>/logs/`:

- `owner.jsonl` (current log)
- `owner.1.jsonl` through `owner.4.jsonl` (rotated backups; 5 files max, 2 MiB each, 16 KiB max per record)

Timestamps use UTC RFC 3339 format. Sensitive fields such as tokens, credentials, headers, and request payloads are replaced with `<redacted>`. CLI diagnostics print to stderr so stdout stays reserved for command JSON or MCP protocol frames. Run `numera-wiz --data-dir <path> logs status` to inspect writer health.
