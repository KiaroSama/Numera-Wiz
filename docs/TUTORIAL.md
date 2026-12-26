# Numera Wiz Complete Guide (0 to 100)

This guide walks from installation through timeline editing, Quick Tools, stream cleanup, GPU exports, CLI wizards, and MCP automation.

## 1. Install Numera Wiz

Choose the package for your platform from [GitHub Releases](https://github.com/KiaroSama/Numera-Wiz/releases):

- **Windows Installer (`.msi`):** `Numera-Wiz-v1.3.0-windows-x64.msi` or `Numera-Wiz-v1.3.0-windows-arm64.msi`. Run it to pick any custom folder (even on `D:` or `G:`). It registers in Control Panel under **Programs and Features** and places `uninstall.exe` inside your chosen install folder.
  - Silent custom-directory install:
    ```powershell
    msiexec /i Numera-Wiz-v1.3.0-windows-x64.msi INSTALLFOLDER="D:\Apps\Numera Wiz" /qn
    ```
  - Uninstall from Control Panel, Start Menu, or run `uninstall.exe` inside the install folder.
- **Portable Desktop + CLI:** extract `Numera-Wiz-v1.3.0-{windows-x64,windows-arm64}.zip` or `linux-{x64,arm64}.tar.gz`. Inside `bin/`:
  - Desktop Studio GUI: `Numera Wiz.exe` (Windows) or `Numera Wiz` (Linux)
  - Headless CLI & MCP bridge: `Numera-Wiz-cli.exe` (Windows) or `Numera-Wiz-cli` (Linux)
- **Standalone Web WASM:** `Numera-Wiz-v1.3.0-web.zip` runs in any modern browser.

## 2. Configure FFmpeg (No Forced Bundle)

Numera Wiz does not bundle a duplicate FFmpeg payload. On launch it searches in this order:

1. Explicit `--components-dir` flag
2. Custom FFmpeg path saved in **Preferences -> FFmpeg Engine**
3. Sibling `components/` directory next to the executable or data dir
4. `PATH` and standard install folders (WinGet, Scoop, Chocolatey, `/usr/local/bin`, `/usr/bin`, `/opt/homebrew/bin`)

To check or set a custom FFmpeg path:

- **GUI:** Open **Edit -> Preferences** (`Ctrl+,`) -> **FFmpeg Engine**. Click **Detect System FFmpeg** or paste custom `ffmpeg.exe` / `ffprobe.exe` paths and click **Verify & Apply Custom Path**.
- **CLI:**
  ```sh
  Numera-Wiz-cli ffmpeg-status
  Numera-Wiz-cli op ffmpeg.set_path '{"ffmpeg_path":"D:\\ffmpeg\\bin\\ffmpeg.exe"}'
  ```

If FFmpeg is absent, Numera Wiz shows a clear prompt instead of downloading silently.

## 3. Move Cache & Temp Off Drive C:

Open **Preferences -> General & Storage** to set custom `cache_dir` and `temp_dir` paths, then click **Verify & Save Storage Paths**.

You can also use environment variables or a portable `storage-paths.json` beside `Numera Wiz.exe`:

```powershell
$env:NW_CACHE_DIR = "D:\NumeraWiz\cache"
$env:NW_TEMP_DIR  = "D:\NumeraWiz\temp"
```

```json
{
  "data_dir": "D:\\NumeraWiz\\data",
  "cache_dir": "D:\\NumeraWiz\\cache",
  "temp_dir": "D:\\NumeraWiz\\temp"
}
```

## 4. Customize Studio Appearance

Open **Preferences -> Appearance** (`Ctrl+,`) or click the Sun/Moon icon in the top-right bar (right-click it to jump straight to any palette):

- **14 built-in palettes:** `Obsidian`, `Midnight`, `Graphite`, `Charcoal`, `Slate`, `Nord`, `Tokyo Night`, `Catppuccin`, `Dracula`, `Rosé Pine`, `Warm Ash`, `High Contrast`, `Daylight`, and `Custom`.
- **Workspace brightness slider:** shift surface luminance from `-0.20` to `+0.20`.
- **11 accent swatches + Custom hex:** type any `#RRGGBB` color code with live WCAG contrast ratio check.
- **Typography:** default base font size is `14 px` (adjustable `11–22 px`) using `Inter`, `JetBrains Mono`, and `Vazirmatn` for Persian/RTL text.
- **Motion:** toggle the horizontal silver sweep transition or enable **Reduce motion animations**.

## 5. Navigate Workspaces & Resize Quadrants

Numera Wiz opens maximized with five top-bar modes:

- **Import & Tools:** `Stream Cleanup`, `Quick Tools`, `Probe & Reports`, `Cut & Join`, `Audio & Loudness`, `Encode & Retime`, `Subtitles & Covers`, and `Engine & Import`.
- **Edit:** 4-quadrant docked NLE studio with 9 layout presets (`Editing`, `Assembly`, `Color`, `Effects`, `Audio`, `Captions and Graphics`, `Learning`, `Review`, `All Panels`).
- **Export:** 3-column Export Studio with live FFmpeg command preview reflecting active GPU settings.
- **Effects:** responsive multi-column card browser and full effect catalog.
- **Commands:** searchable catalog and JSON schema inspector. The mode bar remains visible so you can switch back at any time.

Drag the horizontal divider between the top and bottom rows, or drag the top and bottom vertical dividers independently to resize each quadrant.

## 6. Guides, Rulers, Crop Overlay & Timeline

Use **View** in the top menu bar:

- **Show Monitor Rulers:** displays percentage ticks on Source and Program monitors.
- **New Horizontal Guide / New Vertical Guide / Clear Guides:** draggable cyan guides with `8 px` magnetic snap (toggle in **Preferences -> Timeline & Guides**).
- **Interactive Crop Overlay:** drag the bottom-right corner handle; it snaps to guides when snapping is enabled.
- **Timeline CTI & Ruler:** the playhead cap sits in a dedicated top scrub band above the timecode ticks so `00:00` stays clear. Use `Ctrl+Wheel` or `Alt+Wheel` to zoom around the cursor and `Shift+Wheel` to pan horizontally. Hold `Alt` with the Zoom tool (`Z`) to switch between `+` and `-`.

## 7. Keyboard Shortcuts (English & Persian)

Single-key shortcuts match physical keys and work identically when your OS keyboard is set to Persian (`FA` ISIRI 9147):

| Key (EN) | Key (FA) | Action |
| --- | --- | --- |
| `V` | `ر` | Selection Tool |
| `A` | `ش` | Track Select Forward |
| `B` | `ذ` | Ripple Edit |
| `N` | `د` | Rolling Edit |
| `R` | `ق` | Rate Stretch |
| `C` | `ز` | Razor Tool |
| `Y` | `غ` | Slip Tool |
| `U` | `ع` | Slide Tool |
| `H` | `ا` | Hand Tool |
| `Z` | `ظ` | Zoom Tool (hold `Alt` to zoom out) |
| `I` / `O` | `ه` / `خ` | Mark In / Mark Out |
| `J` / `K` / `L` | `ت` / `ن` / `م` | Shuttle Back / Pause / Forward |
| `S` | `س` | Toggle Snap |
| `M` | `پ` / `ئ` | Add Marker |
| `Ctrl+K` | `Ctrl+ن` | Command Palette |
| `Ctrl+,` | `Ctrl+و` | Preferences |
| `Shift+1..9` | `Shift+1..9` | Focus Studio Panels |

## 8. Quick Tools & Interactive CLI Wizards

All pure-Rust workflows run identically across GUI (**Import & Tools -> Quick Tools**), Web WASM, CLI, and MCP:

- **Quick Outputs (`quick.output.plan`):** GIF (`gif=12:640`), Boomerang (`boomerang,loop=1`), Loops, and Thumbnails (`thumb=3.5`).
- **Multi-Input Compositing (`composite.plan`):** `pip`, `overlay`, `hstack`, `vstack`, and `xstack` (2×2 grid) with audio mix option.
- **Multi-Part Split & Size Estimator (`split.outputs.plan`):** compute exact timestamp ranges and estimated output size from duration + video/audio kbps.
- **Smart Remux Naming (`mux.smart_name`):** sanitize filenames, build language-aware track suffixes, and block recursive output folders inside input folders.
- **Volume Parser:** accepts linear (`1.5`), percentage (`150%`), or decibel (`+6dB`, `-3dB`) syntax.

Run interactive terminal modes from `Numera-Wiz-cli`:

```sh
Numera-Wiz-cli wizard
Numera-Wiz-cli mux-clean
```

## 9. GPU Acceleration & Export

Check detected accelerators (`CUDA`, `Vulkan`, `QSV`, `VAAPI`, `D3D11VA`, `AMF`, `OpenCL`) and run benchmarks:

```sh
Numera-Wiz-cli gpu status --probe
Numera-Wiz-cli gpu configure --mode max-throughput --zero-copy true
Numera-Wiz-cli gpu benchmark --codec h264 --frames 60
```

In **Export**, toggle hardware decode, zero-copy VRAM, filters, and encode; the live FFmpeg command preview updates immediately and includes a one-click **Copy** button.

## 10. MCP Integration for AI Agents

`Numera-Wiz-cli` runs as a local MCP server over `stdio` or loopback HTTP (`127.0.0.1:1578`):

```sh
Numera-Wiz-cli --data-dir /absolute/numera-data --access-profile agent bridge --transport stdio
Numera-Wiz-cli --data-dir /absolute/numera-data agents setup --client claude
```

## 11. Unsaved Changes Guard, Logs & Support

- Closing the window with unsaved changes prompts **Save and close**, **Discard changes**, or **Cancel** (toggle in **Preferences -> General & Storage**).
- Logs rotate automatically under `<data-dir>/logs/owner.jsonl` with secrets redacted. Check status via `Numera-Wiz-cli logs status`.
- Open **Help -> Donate** inside the app to copy wallet addresses or open the GitHub repository.
