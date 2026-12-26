# Install Numera Wiz on Windows

Numera Wiz ships signed Inno Setup installers (with `unins000.exe` and Control Panel Uninstall integration) and portable archives for 64-bit Windows (`x64` and `ARM64`). No Python, Node.js, or PowerShell runtime is required to run either executable or the MCP bridge.

## Supported editions

| Edition | Archive | Contents |
| --- | --- | --- |
| Portable Studio (GUI + Web + CLI + MCP) | `Numera-Wiz-v1.2.0-windows-x64.zip`, `Numera-Wiz-v1.2.0-windows-arm64.zip` | `bin/Numera-Wiz.exe`, `bin/Numera-Wiz-cli.exe`, bundled FFmpeg/ffprobe `9.1` (`n9.1-56-ge31618adba`) in `components/` |
| Windows Installer & Uninstaller | `Numera-Wiz-v1.2.0-windows-x64-setup.exe`, `Numera-Wiz-v1.2.0-windows-arm64-setup.exe` | Signed Inno Setup 6 installer creating `unins000.exe`, Control Panel entry, Start Menu shortcuts, and optional `/PURGEDATA` cleanup |
| Dedicated Agent CLI + MCP | `Numera-Wiz-cli-v1.2.0-windows-x64.zip`, `Numera-Wiz-cli-v1.2.0-windows-arm64.zip` | `Numera-Wiz-cli.exe` only (headless, never opens a GUI window, prints help with no subcommand) |
| Standalone Web WASM | `Numera-Wiz-v1.2.0-web.zip` | Browser UI compiled from the shared `nw-ui` crate |

All four surfaces (Desktop GUI, Web WASM, `Numera-Wiz-cli.exe`, and MCP) stay synchronized on the same command registry. See [ADR-0001](../adr/0001-surface-parity-gui-web-cli-mcp.md).

macOS targets are not shipped in v1.2.0.

## System requirements

- Windows 10 or Windows 11 (64-bit `x64` or `ARM64`).
- A writable local **NTFS** directory for `--data-dir`. Do not place `--data-dir` on a network share or virtual overlay volume, or startup fails with `RESTORATION_UNAVAILABLE`.
- Optional GPU drivers for hardware acceleration (`CUDA`/`NVENC`, `Vulkan Video`, `AMD AMF`, `Intel QSV`, or `D3D11VA`). CPU fallback runs automatically when no compatible hardware backend is ready.

## Download and verify

Download the archive for your architecture plus `SHA256SUMS.txt` (or `SHA256SUMS`), the matching `.sig` file, and `publisher-key.pem` from [GitHub Releases](https://github.com/KiaroSama/Numera-Wiz/releases).

### 1. Check SHA-256

Run in PowerShell 7 (`pwsh`):

```powershell
$archive = '.\Numera-Wiz-v1.2.0-windows-x64.zip'
Get-FileHash -Algorithm SHA256 $archive
Select-String -Path '.\SHA256SUMS.txt' -SimpleMatch (Split-Path -Leaf $archive)
```

Confirm both hashes match character for character.

### 2. Verify detached RSA-3072 signature

If OpenSSL is installed:

```powershell
openssl dgst -sha256 -verify '.\publisher-key.pem' `
  -signature "$archive.sig" `
  $archive
```

Expected output: `Verified OK`. Public verification metadata (publisher `KiaroSama`, RSA-3072 `rsa-pkcs1-sha256`, thumbprint `32C0EE18386975D78FD42C9D8992DFF11A725B87`, cert SHA-256 `99ac2331cd293a4e5faef8458e8ed6a750acf02e874136e93e459f4b40b0c963`) is checked into [docs/signing/publisher.json](../signing/publisher.json).

### 3. Extract the portable folder

```powershell
$dest = 'C:\Apps\Numera-Wiz'
Expand-Archive -Path $archive -DestinationPath $dest
```

Keep `bin\` and `components\` as siblings inside the extracted folder. Both `bin\Numera-Wiz.exe` and `bin\Numera-Wiz-cli.exe` auto-discover `components\ffmpeg.exe` and `components\ffprobe.exe` at startup.

### 4. Check Windows Authenticode

```powershell
Get-AuthenticodeSignature "$dest\bin\Numera-Wiz.exe", "$dest\bin\Numera-Wiz-cli.exe" |
  Format-List Path, Status, SignerCertificate, StatusMessage
```

Release builds signed with the publisher certificate report `Status : Valid`. Unsigned development builds report `NotSigned`; use those only after checking their SHA-256 digest.

### 5. Optional build provenance check

```powershell
gh attestation verify $archive --repo KiaroSama/Numera-Wiz
```

## Windows x64 vs ARM64 notes

- Use `windows-x64.zip` on Intel/AMD PCs and `windows-arm64.zip` on Snapdragon/Windows-on-ARM devices.
- Hardware video backends differ by silicon. Run `gpu status --probe` after extraction to verify which backends pass a live FFmpeg check on that machine.
- Bare developer builds without a sibling `components\` folder need `--components-dir C:\path\to\ffmpeg-dir` containing both `ffmpeg.exe` and `ffprobe.exe`.

## Launch the app (offline-ready)

### Desktop Studio GUI

Launching `Numera-Wiz.exe` without a subcommand opens the desktop window:

```powershell
& 'C:\Apps\Numera-Wiz\bin\Numera-Wiz.exe' --data-dir 'C:\Media\NumeraData'
```

### Synchronous CLI pipelines

Use `Numera-Wiz-cli.exe` in scripts and terminals. It never opens a window and writes structured JSON to stdout while diagnostics stay on stderr:

```powershell
$cli  = 'C:\Apps\Numera-Wiz\bin\Numera-Wiz-cli.exe'
$data = 'C:\Media\NumeraData'

& $cli --data-dir $data doctor
& $cli --data-dir $data gpu status --probe
& $cli --data-dir $data commands list
```

### Stdio MCP pipe for AI agents

AI clients launch `Numera-Wiz-cli.exe` directly over stdio (no wrapper scripts):

```powershell
& $cli --data-dir $data --access-profile agent bridge --transport stdio
```

Generate ready-to-paste client configs with:

```powershell
& $cli --data-dir $data agents setup --client claude
& $cli --data-dir $data agents setup --client codex
& $cli --data-dir $data agents setup --client cursor
& $cli --data-dir $data agents setup --client generic
```

See [Agent setup](../agents/setup.md) for scoped profiles and loopback HTTP MCP.

## Local browser mode

Serve the embedded `egui` WASM UI on loopback port `1578`:

```powershell
& 'C:\Apps\Numera-Wiz\bin\Numera-Wiz.exe' --data-dir 'C:\Media\NumeraData' serve --port 1578 --open-browser
```

If port `1578` is busy, startup fails with `PORT_IN_USE` instead of switching ports silently. Pass `--port <PORT>` to pick another port.

## Logs

Logs are written as bounded JSON Lines inside `<data-dir>\logs\`:

- `owner.jsonl` (active log)
- `owner.1.jsonl` through `owner.4.jsonl` (rotated backups; max 5 files, 2 MiB each, 16 KiB per record)

Check writer health with:

```powershell
& $cli --data-dir $data logs status
```

## Upgrade and rollback

Numera Wiz stores user state in `--data-dir`, separate from the extracted binary folder.

1. Stop any running `Numera-Wiz.exe` window or `serve` / `bridge` process.
2. Back up your `--data-dir` folder before crossing a version boundary.
3. Extract the new archive into a fresh directory (for example `C:\Apps\Numera-Wiz-new`), verify its signature, and run `doctor` against a copy of your data directory first if testing a major change.
4. Keep the previous extracted folder until your workflows pass. To roll back, stop the new binary and point shortcuts and MCP configs back to the previous folder (and restore the data backup if a store migration ran).

## License

Numera Wiz is licensed under GPL-3.0-or-later. See [LICENSE](../../LICENSE).
