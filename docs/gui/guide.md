# Desktop Studio GUI guide

`Numera Wiz` (`Numera Wiz.exe` on Windows) launches the native Studio desktop window built with `Tauri v2 + Next.js 16 + `wgpu 31` and OpenGL (`glow`). The browser edition renders the exact same `apps/studio-web` crate over loopback HTTP.

```powershell
& 'C:\Apps\Numera-Wiz\bin\Numera Wiz.exe' --data-dir 'C:\Media\NumeraData'
```

## Visual system and typography

Inspired by studio and compositor editing layouts, the Studio shell (`apps/studio-web/src/theme.rs`) ships three selectable themes from the top-right theme selector:

- **Dark** (default): deep slate canvas (`#0B0E14`), panel `#141922`, card `#19202C`.
- **Medium**: neutral studio gray canvas (`#1C2026`), panel `#272C35`, card `#2E3440`.
- **Light**: bright daylight workspace.

Shared visual rules across all three themes:

- **Cobalt Cyan accent**: `#0284C7` (hover `#0EA5E9`, focus ring `#38BDF8`).
- **Font family**: embedded `Vazirmatn` (`Regular`, `Medium`, `Bold`) used for both proportional UI text and fallback glyphs so Persian/RTL filenames, subtitles, and metadata render cleanly without system font hunting.
- **Tabular numbers**: numeric readouts, timecodes, byte counts, and benchmarks stay aligned without layout jitter.
- **Accessibility**: interactive rail buttons, pills, and controls publish explicit AccessKit roles and labels (`WidgetInfo::labeled`).

## Top studio header

The header bar provides single-click switching across every workspace:

- **Brand & version pill**: `Numera Wiz` with `v1.1.0`.
- **Media Tools**: quick tools rail, Stream Cleanup, encode/retime, audio, subtitles, covers, probes, and system settings.
- **Projects & Edit**: NLE project bins, sequences, timeline lanes, source/program monitors, markers, captions, and undo/redo history.
- **Effects Catalog**: Quick Studio Tools and the full `481`-entry Annex B Effect Catalog browser.
- **Commands**: direct command workspace exposing all active commands from `ACTIVE_COMMANDS`.
- **Events**: session event log window.
- **GPU status pill**: displays the active verified backend (`CUDA`/`NVENC`, `Vulkan Video`, `AMD AMF`, `Intel QSV`, `VAAPI`, `D3D11VA`, or CPU fallback). Clicking it jumps straight to the **Engine & Import** GPU Acceleration panel.
- **Theme dropdown**: switch between **Dark**, **Medium**, and **Light** live.

## Media Tools rail

Seven tabs organize single-file and batch media work (`apps/studio-web/src/studio_shell.rs`):

| Tab | Summary |
| --- | --- |
| **Stream Cleanup** | MuxCls rules, container/stream tags, audio/subtitle dispositions, and chapters |
| **Probe & Reports** | Registered inventory HTML/JSON/text reports, ALE export, metrics, and stream checks |
| **Cut & Join** | Lossless packet-boundary cut, split, and multi-clip join (2 to 8 compatible clips) |
| **Audio & Loudness** | Volume/loudness measurement, independent PCM normalization, and audio edits |
| **Encode & Retime** | CRF/quantizer/capped bitrate encoding, auto GPU detection, CPU fallback, and retiming |
| **Subtitles & Covers** | Burn-in subtitles (including Persian/RTL with `Vazirmatn`), cover extract/add/replace/remove |
| **Engine & Import** | Multi-vendor GPU Acceleration panel, FFmWiz config import, and owner engine readiness |

## GPU Acceleration panel

Inside **Engine & Import** (or by clicking the header GPU pill):

- Run **Probe** (`gpu.status` with `probe: true`) to test advertised hardware backends with bounded FFmpeg verification.
- Choose a tuning mode: **Max Throughput**, **Balanced**, **Max Quality**, or **CPU Only**.
- Select preferred backend (`auto`, `cuda`, `vulkan`, `amf`, `qsv`, `vaapi`, `d3d11va`, or `cpu-fallback`).
- Toggle **Zero-Copy** VRAM residency, playback hwaccel, decode hwaccel, filter offload, encode hwaccel, render hwaccel, and automatic CPU fallback.
- Adjust `extra_hw_frames` (`4` to `64`) or reset to defaults.
- Run **Benchmark** (`h264`, `hevc`, or `av1`, `12` to `240` frames) to compare active GPU throughput against CPU baseline.

## Quick Studio Tools and Full 481 Effect Catalog

Click **Effects Catalog** in the top header to switch between two sections (`apps/studio-web/src/effects_panel.rs`):

1. **Quick Studio Tools**: curated high-frequency FFmpeg workflows and delivery presets (encoding, cleanup, normalization, subtitles, retiming).
2. **Full Catalog (481)**: paginated browser (`25` items per page) backed by `nw_domain::effect_catalog` covering `74` native, `348` composed, `28` component, `11` application, `20` documented unsupported, and `234` GPU-capable entries.
   - Filter by domain (`video`, `audio`, `transition`, `graphic`, `clip`, `project_parameter`), category, search text, GPU-capable only, or runnable only.
   - Inspect full metadata, FFmpeg filter lowering, and alternatives.
   - Click **Copy ID** to copy the canonical capability ID for use in `Numera-Wiz-cli effects plan/apply` or MCP calls.

## Stream Cleanup workbench & sticky Plan Review drawer

Every destructive or container-changing cleanup action uses a two-step preview flow:

1. Select kept/dropped video, audio, and subtitle tracks, adjust tags, dispositions (`default`, `forced`, `commentary`, etc.), video signaling (`SAR`, color range), and chapters.
2. Open the **Plan Review** drawer to inspect the exact computed outcome, container changes, preserved tracks, and `plan_hash` before clicking submit.

Jobs only execute after you approve the reviewed plan. Identical plans executed from the CLI or MCP produce the same `plan_hash`.

## Projects, Timeline, Monitors, and Jobs

- **Projects & Edit**: create/open projects, organize bins, manage sequences and subsequences, edit linked video/audio tracks, slip/trim/split/move clips, add markers, inspect scopes (`Histogram`, `Waveform`, `RGB Parade`, `Vectorscope`), and step through undo/redo history.
- **Source & Program Monitors**: inspect individual source frames/segments and live program monitor previews streamed safely from the local owner process.
- **Jobs & Batches**: watch active, queued, completed, failed, and cancelled jobs in real time with bounded progress, cancel running jobs, and open verified outputs.

## Keyboard shortcuts

See [Keyboard shortcuts](shortcuts.md) for the exact studio Default bindings, scopes, and browser-reserved alternatives.

## Related docs

- [Browser edition](../browser.md)
- [Install on Windows](../install/windows.md)
- [Install on Linux](../install/linux.md)
- [CLI reference](../cli/reference.md)
