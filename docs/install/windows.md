# Install Numera Wiz on Windows

Numera Wiz ships signed WiX v5 `.msi` installers (supporting custom install directories, an in-folder signed `Uninstall.exe`, and Control Panel Uninstall integration) and lightweight portable archives for 64-bit Windows (`x64` and `ARM64`). Neither package bundles duplicate FFmpeg copies — Numera Wiz discovers your installed FFmpeg 9.1 automatically (`PATH`, WinGet, Scoop, Chocolatey) or accepts a custom path in **Preferences -> FFmpeg Engine**. No Python, Node.js, or PowerShell runtime is required to run either executable or the MCP bridge.

## Supported editions

| Edition | Archive | Contents |
| --- | --- | --- |
| Portable Studio (GUI + Web + CLI + MCP) | `Numera-Wiz-v1.5.1-windows-x64.zip`, `Numera-Wiz-v1.5.1-windows-arm64.zip` | `bin/Numera Wiz.exe`, `bin/Numera-Wiz-cli.exe`, embedded WASM UI, logo, docs, and skills (no bundled FFmpeg) |
| Windows Installer & Uninstaller | `Numera-Wiz-v1.5.1-windows-x64.msi`, `Numera-Wiz-v1.5.1-windows-arm64.msi` | Signed WiX v5 `.msi` (`WixUI_InstallDir`) with custom install directory, Start Menu shortcuts, signed `Uninstall.exe`, and Control Panel entry |
| Dedicated Agent CLI + MCP | `Numera-Wiz-cli-v1.5.1-windows-x64.zip`, `Numera-Wiz-cli-v1.5.1-windows-arm64.zip` | `Numera-Wiz-cli.exe` only (headless, never opens a GUI window, prints help with no subcommand) |
| Standalone Web WASM | `Numera-Wiz-v1.5.1-web.zip` | Browser UI compiled from the shared `nw-ui` crate |

All four surfaces (Desktop GUI, Web WASM, `Numera-Wiz-cli.exe`, and MCP) stay synchronized on the same command registry. See [ADR-0001](../adr/0001-surface-parity-gui-web-cli-mcp.md).

macOS targets are not shipped in v1.5.1.

## System requirements

- Windows 10 or Windows 11 (64-bit `x64` or `ARM64`).
- A writable local **NTFS** directory for `--data-dir`. Do not place `--data-dir` on a network share or virtual overlay volume, or startup fails with `RESTORATION_UNAVAILABLE`.
- FFmpeg and `ffprobe` `9.1` installed on `PATH` (for example via WinGet, Scoop, or Chocolatey) or configured via **Preferences -> FFmpeg Engine** / `--components-dir`. Symlinked WinGet and Scoop installs resolve automatically to their real target directory.
- Optional GPU drivers for hardware acceleration (`CUDA`/`NVENC`, `Vulkan Video`, `AMD AMF`, `Intel QSV`, or `D3D11VA`). CPU fallback runs automatically when no compatible hardware backend is ready.

## Download and verify

Download the installer or archive for your architecture plus `SHA256SUMS`, the matching `.sig` file, and `publisher-key.pem` from [GitHub Releases](https://github.com/KiaroSama/Numera-Wiz/releases).

### 1. Check SHA-256

Run in PowerShell 7 (`pwsh`):

```powershell
$archive = '.\Numera-Wiz-v1.5.1-windows-x64.zip'
Get-FileHash -Algorithm SHA256 $archive
Select-String -Path '.\SHA256SUMS' -SimpleMatch (Split-Path -Leaf $archive)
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

### 3. Install via MSI or extract the portable zip

Option A — MSI installer (supports custom folder):

```powershell
msiexec /i '.\Numera-Wiz-v1.5.1-windows-x64.msi' INSTALLFOLDER="D:\Apps\Numera Wiz"
```

Option B — Portable zip:

```powershell
$dest = 'C:\Apps\Numera-Wiz'
Expand-Archive -Path $archive -DestinationPath $dest
```

To remove an MSI installation, run `Uninstall.exe` inside your chosen install folder or uninstall **Numera Wiz** from Windows Settings / Control Panel.

### 4. Check Windows Authenticode

```powershell
Get-AuthenticodeSignature "$dest\bin\Numera Wiz.exe", "$dest\bin\Numera-Wiz-cli.exe" |
  Format-List Path, Status, SignerCertificate, StatusMessage
```

Release binaries signed with the publisher certificate carry an Authenticode signature with an RFC 3161 DigiCert timestamp. Unsigned development builds report `NotSigned`; use those only after checking their SHA-256 digest.

### 5. Optional build provenance check

```powershell
gh attestation verify $archive --repo KiaroSama/Numera-Wiz
```

## Windows x64 vs ARM64 notes

- Use `windows-x64` on Intel/AMD PCs and `windows-arm64` on Snapdragon/Windows-on-ARM devices.
- Hardware video backends differ by silicon. Run `gpu status --probe` after setup to verify which backends pass a live FFmpeg check on that machine.
- Use **Preferences -> General & Storage** (or `NW_CACHE_DIR` / `NW_TEMP_DIR`) to move cache and temporary folders off drive `C:`.

## Launch the app

### Desktop Studio GUI

Launching `Numera Wiz.exe` without a subcommand opens the desktop window maximized:

```powershell
& 'C:\Apps\Numera-Wiz\bin\Numera Wiz.exe' --data-dir 'C:\Media\NumeraData'
```

### Synchronous CLI pipelines

Use `Numera-Wiz-cli.exe` in scripts and terminals. It never opens a window and writes structured JSON to stdout while diagnostics stay on stderr:

```powershell
$cli  = 'C:\Apps\Numera-Wiz\bin\Numera-Wiz-cli.exe'
$data = 'C:\Media\NumeraData'

& $cli --data-dir $data doctor
& $cli --data-dir $data gpu status --probe
& $cli --data-dir $data commands list
& $cli ffmpeg-status
& $cli wizard
& $cli mux-clean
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
& 'C:\Apps\Numera-Wiz\bin\Numera Wiz.exe' --data-dir 'C:\Media\NumeraData' serve --port 1578 --open-browser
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

Numera Wiz stores user state in `--data-dir`, separate from the installation folder.

1. Stop any running `Numera Wiz.exe` window or `serve` / `bridge` process.
2. Back up your `--data-dir` folder before crossing a version boundary.
3. Install the new `.msi` (or extract the new `.zip` into a fresh directory), verify its signature, and run `doctor` against a copy of your data directory first if testing a major change.
4. Keep the previous extracted folder until your workflows pass. To roll back, stop the new binary and point shortcuts and MCP configs back to the previous folder (and restore the data backup if a store migration ran).

## License

Numera Wiz is licensed under GPL-3.0-or-later. See [LICENSE](../../LICENSE).
