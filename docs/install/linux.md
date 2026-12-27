# Install Numera Wiz on Linux

Numera Wiz ships lightweight portable `.tar.gz` archives for 64-bit Linux (`x64` and `ARM64`). Neither executable needs Python, Node.js, or a wrapper script, and archives do not bundle duplicate FFmpeg copies.

macOS targets are not shipped in v1.4.0.

## Supported editions

| Edition | Archive | Contents |
| --- | --- | --- |
| Portable Studio (GUI + Web + CLI + MCP) | `Numera-Wiz-v1.4.0-linux-x64.tar.gz`, `Numera-Wiz-v1.4.0-linux-arm64.tar.gz` | `bin/Numera Wiz`, `bin/Numera-Wiz-cli`, embedded WASM UI, logo, desktop entry, docs, and skills (no bundled FFmpeg) |
| Dedicated Agent CLI + MCP | `Numera-Wiz-cli-v1.4.0-linux-x64.tar.gz`, `Numera-Wiz-cli-v1.4.0-linux-arm64.tar.gz` | `Numera-Wiz-cli` only (headless, prints help with no subcommand) |
| Standalone Web WASM | `Numera-Wiz-v1.4.0-web.zip` | Browser UI compiled from the shared `nw-ui` crate |

All four surfaces stay synchronized through `ACTIVE_COMMANDS` ([ADR-0001](../adr/0001-surface-parity-gui-web-cli-mcp.md)).

## System requirements

- 64-bit Linux (`x86_64` or `aarch64`).
- A writable local **ext4** directory for `--data-dir`. Overlay filesystems or network mounts can trigger `RESTORATION_UNAVAILABLE`.
- FFmpeg and `ffprobe` `9.1` installed on `PATH` (for example `/usr/bin`, `/usr/local/bin`, or `/opt/homebrew/bin`) or configured in **Preferences -> FFmpeg Engine** / `--components-dir`. Symlinked executables resolve automatically to their real target directory.
- Display libraries (`X11` or `Wayland` plus OpenGL via `glow`) only if you open the Desktop GUI. `Numera-Wiz-cli` runs completely headless without a display server.
- Optional GPU runtime (`VAAPI`, `Vulkan Video`, or `CUDA`/`NVENC` on NVIDIA drivers) for hardware acceleration. CPU fallback works automatically when a GPU backend fails probe verification.

## Download and verify

Download the matching archive, `SHA256SUMS`, the `.sig` signature file, and `publisher-key.pem` from [GitHub Releases](https://github.com/KiaroSama/Numera-Wiz/releases).

### 1. Check SHA-256

```sh
sha256sum -c SHA256SUMS --ignore-missing
```

Confirm the printed status ends with `: OK`.

### 2. Verify detached RSA-3072 signature

```sh
openssl dgst -sha256 -verify publisher-key.pem \
  -signature Numera-Wiz-v1.4.0-linux-x64.tar.gz.sig \
  Numera-Wiz-v1.4.0-linux-x64.tar.gz
```

OpenSSL prints `Verified OK` when the signature matches. Public key metadata (`KiaroSama`, RSA-3072 `rsa-pkcs1-sha256`, cert SHA-256 `99ac2331cd293a4e5faef8458e8ed6a750acf02e874136e93e459f4b40b0c963`, thumbprint `32C0EE18386975D78FD42C9D8992DFF11A725B87`) is recorded in [docs/signing/publisher.json](../signing/publisher.json).

### 3. Optional GitHub provenance check

```sh
gh attestation verify Numera-Wiz-v1.4.0-linux-x64.tar.gz --repo KiaroSama/Numera-Wiz
```

## Extract and set permissions

```sh
mkdir -p "$HOME/.local/opt/numera-wiz"
tar -xzf Numera-Wiz-v1.4.0-linux-x64.tar.gz -C "$HOME/.local/opt/numera-wiz"
chmod +x "$HOME/.local/opt/numera-wiz/bin/Numera Wiz" \
         "$HOME/.local/opt/numera-wiz/bin/Numera-Wiz-cli"
```

Numera Wiz automatically detects system FFmpeg (`PATH`, `/usr/local/bin`, `/usr/bin`, `/opt/homebrew/bin`) or accepts a custom path via **Preferences -> FFmpeg Engine** or `--components-dir /absolute/path/to/ffmpeg-dir`.

### Private token and data directory permissions

For `--data-dir` and any HTTP bearer token files, restrict directory and file access to your own user account:

```sh
mkdir -p "$HOME/.local/share/numera-wiz"
chmod 700 "$HOME/.local/share/numera-wiz"
```

## Linux x64 vs ARM64 notes

- Pick `linux-x64.tar.gz` on `x86_64` hosts and `linux-arm64.tar.gz` on `aarch64` hosts (servers, ARM workstations, or SBCs).
- On headless ARM64 or CI servers, install only `Numera-Wiz-cli-v1.4.0-linux-arm64.tar.gz` if you do not need the desktop window.
- Hardware acceleration availability depends on kernel drivers and installed libraries (such as `/dev/dri/renderD128` for `VAAPI` or NVIDIA drivers for `CUDA`/`NVENC`). Run `gpu status --probe` to see which backends pass live verification.

## First run

### Desktop Studio GUI

```sh
"$HOME/.local/opt/numera-wiz/bin/Numera Wiz" \
  --data-dir "$HOME/.local/share/numera-wiz"
```

To add a desktop menu entry, place `Numera Wiz` on `PATH` and copy `assets/branding/numera-wiz.desktop` to `~/.local/share/applications/` and `assets/branding/numera-wiz.png` to `~/.local/share/icons/hicolor/256x256/apps/numera-wiz.png`.

### Headless CLI and MCP

```sh
CLI="$HOME/.local/opt/numera-wiz/bin/Numera-Wiz-cli"
DATA="$HOME/.local/share/numera-wiz"

"$CLI" --data-dir "$DATA" doctor
"$CLI" --data-dir "$DATA" gpu status --probe
"$CLI" --data-dir "$DATA" commands list
"$CLI" ffmpeg-status
"$CLI" wizard
"$CLI" mux-clean
```

Connect an AI agent over stdio:

```sh
"$CLI" --data-dir "$DATA" --access-profile agent bridge --transport stdio
```

Or generate a client config:

```sh
"$CLI" --data-dir "$DATA" agents setup --client claude
"$CLI" --data-dir "$DATA" agents setup --client generic
```

See [Agent setup](../agents/setup.md) for scoped profiles and HTTP MCP transport.

### Browser UI

```sh
"$HOME/.local/opt/numera-wiz/bin/Numera Wiz" \
  --data-dir "$DATA" serve --port 1578 --open-browser
```

A busy port returns `PORT_IN_USE` instead of falling back to a random port.

## Logs

Bounded JSON Lines logs live in `<data-dir>/logs/`:

- `owner.jsonl` (active log)
- `owner.1.jsonl` through `owner.4.jsonl` (max 5 files, 2 MiB each, 16 KiB per record)

Inspect log writer health with:

```sh
"$CLI" --data-dir "$DATA" logs status
```

## Upgrade and rollback

1. Stop active `Numera Wiz` GUI, `serve`, and `bridge` processes.
2. Back up `"$DATA"`.
3. Extract the new archive into a separate folder (for example `$HOME/.local/opt/numera-wiz-new`), verify its checksum and signature, and run `doctor`.
4. Swap your symlink or `PATH` entry once checks pass. Keep the previous folder for quick rollback, and restore the `--data-dir` backup if a store migration ran.

## License

Numera Wiz is licensed under GPL-3.0-or-later. See [LICENSE](../../LICENSE).
