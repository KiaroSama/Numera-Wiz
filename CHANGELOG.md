# Changelog

All notable changes to Numera Wiz are documented in this file.

## [2.1.0] - 2026-12-31

### Added
- **Pure-Rust CI and packaging tooling (`xtask/src/browser_e2e/`, `xtask/src/build_windows_msi.rs`):** replaced `ci/browser_e2e.py`, `ci/build-windows-msi.ps1`, six unused `ci/qualification/*.bash` scripts, and `apps/studio-web/postcss.config.mjs` (moved PostCSS plugin config into `apps/studio-web/package.json`) while keeping CMake files. MSI Authenticode signing stays in `release.yml` via `CurrentUser\My` certificate store thumbprint pinning with zero password CLI arguments.
- **FFmpeg 9.1 GPU filter option tests (`crates/nw-engine/src/effect_lowering/gpu_routing.rs`):** added unit tests verifying `scale_cuda`, `bilateral_cuda`, `vpp_qsv`, `scale_qsv`, `scale_d3d11`, `nlmeans_vulkan`, `gblur_vulkan`, and `xfade_opencl` lowering and CPU fallbacks.

### Changed
- **Studio UI layout and copy polish (`apps/studio-web/src/`):** aligned 4 px gutters, panel hamburger menus, monitor transport bar and scrub ruler range handles, amber folder project bins with bottom toolbar, slim track badges with single head-frame clip thumbnails and filled audio waveforms, `116 px` `Audio Meters` rail, upgraded `OceanSunset` sky clouds and water shimmer, light-theme CSS token hygiene, and Sentence case UX copy.
- **Performance and bundle size (`fast-anything` pass):** hoisted row-invariant `OceanSunset` math in `crates/nw-gpu/src/demo_scene.rs` (`render_demo_rgba_into`) and `gpu_host.rs` (`rgba_scratch` buffer reuse), converted `scopes.rs` BT.709 math to fixed-point integers with precomputed column maps, removed `Vec<String>` planning allocation in `gpu_routing.rs`, memoized timeline waveforms/transitions, lazy-loaded non-initial views and modals (initial route app chunk `172,496 B` -> `87,286 B`, `-49.4%`; `next build` compile `1,458 ms` -> `607 ms`; `vitest` `6.37 s` -> `3.30 s`), removed unused npm deps (`clsx`, `motion`, `tailwind-merge`), and bumped `lucide-react 1.97.0`, `oxfmt 0.85.0`, and `oxlint 1.100.0`.

### Fixed
- **Top-right Close corner hit target:** caption buttons now fill the full `38 px` height and `46 px` width flush to the window edge (`pl-2 pr-0`, `rounded-none`, Close hover `#e81123`).
- **Maximize/Restore button icon:** tracks live Win32 window state via `is_window_maximized` and `onResized`, switching between overlapping double-squares when maximized and a single square when restored.
- **Windows taskbar icon:** calls `win.set_icon(...)` and sends Win32 `WM_SETICON` (`ICON_BIG` and `ICON_SMALL`) for embedded icon resource `#32512` on the main window `HWND`.
- **DX12 child `HWND` visibility:** promotes `NWGpuSurf` to `HWND_TOP` when the Program Monitor is unoccluded and hides it (`SW_HIDE`) whenever menus, modals, overlays, or non-Program views open.
- **FFmpeg 9.1 GPU filter lowering:** mapped `scale_cuda` `flags=` to `interp_algo=`, mapped `eq=` parameters onto `vpp_qsv=procamp=1:...`, stopped forwarding unsupported CPU keys to `scale_qsv`/`bilateral_cuda`/`nlmeans_vulkan`/`gblur_vulkan`/`xfade_opencl`, prevented multi-option `gblur=` from collapsing into `BoxBlur`, and added `scale_d3d11` under `D3d11va`.
- **Parallel test race (`crates/nw-engine/src/budget.rs`):** wait loop now checks both `budget.status().1 == 2` and `session_registry_status().admitted() == 0`.
- **Static analysis cleanup:** renamed `PASS` constant to `STATUS_PASSED` in `xtask/src/owner_preflight/observations.rs` and `overlap.rs`, switched MSI staging and WiX CLI dirs to `tempfile::Builder`, and used explicit loopback `SocketAddr` in `browser_e2e`.

## [2.0.1] - 2026-12-31

### Fixed
- **Program Monitor live GPU WebGL2 preview (`apps/studio-web/src/lib/webglProgram.ts`, `ProgramMonitor.tsx`):** renders all 6 demo scenes, live `ColorGrade`, and channel display modes directly on GPU via WebGL2 (with Canvas2D fallback) over an opaque Tauri window (`"transparent": false`, `"visible": false`), eliminating the solid white viewport box while keeping the native DX12-first `wgpu 31` child `HWND` (`nvspcap64.dll` / `D3D12Core.dll`) active and synced.
- **Zero headless focus theft (`crates/nw-platform/src/windows_titlebar.rs`, `window_chrome.rs`):** creates the window hidden and shows `NUMERA_WIZ_HEADLESS_WINDOW=1` strictly with `HWND_BOTTOM | SWP_NOACTIVATE | SWP_SHOWWINDOW` (maximizes/focuses only in normal interactive launches).
- **Timeline & Project layout polish (`Timeline.tsx`, `StudioApp.tsx`):** separates marker diamonds cleanly beneath the `32 px` timecode ruler labels, pins the `Mix` slider bar flush with the left track-header footer outside the scroll container, and widens the default bottom-left `Project` dock from `330 px` to `400 px`.

## [2.0.0] - 2026-12-31

Migrates the desktop and browser Studio frontend from `egui/eframe/WASM` to **Tauri v2 + Next.js 16 (static export) + strict TypeScript + Tailwind CSS v4 + `wgpu 31` (`DX12` / `Vulkan`)** while keeping 100% of the Rust core, `Numera-Wiz-cli`, and MCP (`stdio` + loopback HTTP `1578`).

### Added
- **Tauri v2 + Next.js 16 Studio (`apps/studio-web`, `apps/numera-wiz/src/desktop_tauri/`):** frameless 38 px custom title bar, 4-quadrant docked workspace with independent vertical and horizontal resizable splitters, 14 palettes + custom hex + brightness offset + `14 px` default font, 15-tool vertical rail with `Alt` zoom indicator, EN+FA physical-key shortcuts (`event.code`), real Donate modal with copyable wallet addresses, and unsaved-exit guard.
- **Native `wgpu 31` `DX12` / `Vulkan` child surface (`crates/nw-gpu`, `crates/nw-platform/src/windows_gpu_child.rs`):** defaults strictly to `DirectX 12` (`CreateSwapChainForHwnd`) on Windows beneath WebView2's transparent Program Monitor cutout with VSync presentation and runtime `DX12 <-> Vulkan` switching, fixing NVIDIA Overlay (`Alt+Z`) detection.
- **Strict frontend toolchain (`Oxlint` + `@cloudflare/oxlint-config` + `Oxfmt`):** zero ESLint/Prettier; 231 lint rules, `tsc --noEmit`, and Vitest unit/accessibility tests enforced locally and in Cloud CI.

### Fixed
- **FFmpeg 9.1 live detection & flags:** flipped `allow_system` to `true` in `apps/numera-wiz/src/lib.rs`, fixed `scale_d3d11` option names to `width`/`height`, and updated `av1_nvenc` `-cq` max (`63`) and `-tune uhq`.
- **Zero startup theme sweep:** initial palette hydrates with `data-theme-transition="none"`, firing transitions only on explicit user toggles.
- **Closed all 7 `v1.7.1` defects:** `V170-A11Y-MENU-001`, `V170-A11Y-SWITCH-001`, `V170-UI-AUD-HEADER-001`, `V170-UI-MIXER-001`, `V170-UI-LAYER-ID-001`, `V170-UI-CAP-WIDTH-001`, and `V170-UI-EXPORT-001`.
- **Static bundle footprint:** Next.js static export compiles down to **754 KB** across 13 files under `_next/static/`.

## [1.7.0] - 2026-12-29

### Added
- **Full 9-menu studio hierarchy:** Rebuilt the top menu bar (`File`, `Edit`, `Clip`, `Sequence`, `Markers`, `Graphics`, `View`, `Window`, `Help`) with nested submenus, live checkmarks, dynamic enabled states, keyboard shortcuts, and real actions replacing earlier placeholder items.
- **Undo/Redo History & mutable studio engine:** Added a bounded 100-entry snapshot history stack with click-to-jump rewind/fast-forward, 16 studio label colors, clipboard Copy/Paste/Paste Attributes/Remove Attributes, dynamic tracks, generated project items, markers CRUD with CSV export, and SRT/VTT caption export.
- **Live Color Grading & Video Scopes:** Added the 6-accordion Color Grading panel (`Basic Correction`, `Creative`, `Curves`, `Color Wheels & Match`, `HSL Secondary`, `Vignette`) with gradient sliders that update the Program frame live and lower to FFmpeg filtergraphs (`eq`, `colorbalance`, `vignette`, `unsharp`), paired with lazy BT.709 `Parade (RGB)`, `Waveform`, `Histogram`, and `Vectorscope` scopes.
- **Interactive studio panels & modal dialogs:** Added functional bodies for `Effect Controls` (split inspector + mini keyframe timeline), `Properties`, `Audio Track Mixer`, `Essential Graphics`, `Text`, `Effects` quick-apply, `Markers`, `History`, `Metadata`, `Info`, `Media Browser`, `Home`, and `Export` (Destinations/Queue, 31 presets, live preview, Summary, plus toggleable `Advanced FFmpeg Studio`), plus `Sequence Settings`, `Clip Speed / Duration`, `Audio Gain`, `Audio Channels`, `Add/Delete Tracks`, `New Project`, `New Sequence`, `Edit Marker`, `Paste/Remove Attributes`, `Find`, `Export Frame`, and visual color-coded `Keyboard Shortcuts`.

### Fixed
- **Project breadcrumb truncation (`V160-BREADCRUMB-001`):** Truncated the Project panel breadcrumb cleanly with ellipsis so `.nwproj` never clips on narrow panel widths.
- **Clean menu bar:** Removed the temporary `Mark Unsaved (Test Exit Prompt)` debug item from `File`.
## [1.6.0] - 2026-12-29

Switches the Windows desktop renderer to native `wgpu` (DirectX 12 and Vulkan) with discrete GPU driver exports, opens the window immediately while attaching the background engine asynchronously, tightens Editing workspace visual parity, and prevents stale recovery probes or GUI/CLI build-hash conflicts from blocking launches.

### Added

- **Native Windows DX12/Vulkan GPU renderer (`apps/numera-wiz/Cargo.toml`, `src/desktop.rs`, `src/main.rs`, `build.rs`):** defaults Windows desktop launches to `eframe::Renderer::Wgpu` (`DX12 | VULKAN`, `HighPerformance`) and exports `NvOptimusEnablement` and `AmdPowerXpressRequestHighPerformance` from `Numera-Wiz` so discrete GPUs drive the UI swapchain and hardware overlays attach automatically. Non-Windows and WASM builds continue using `Glow`, and `NUMERA_WIZ_RENDERER=glow` remains available as a Windows fallback.
- **Native Windows startup error dialog (`crates/nw-platform/src/windows_titlebar.rs`, `apps/numera-wiz/src/lib.rs`, `src/desktop.rs`):** shows a Win32 `MessageBoxW` error dialog if interactive desktop startup or background engine attachment fails outside headless QA mode.
- **Automatic cleanup of retired recovery probes (`crates/nw-store/src/lib.rs`, `apps/numera-wiz/src/server.rs`):** adds `Store::prune_retired_recovery_probes()`, which deletes stale `recovery-probes/` folders only after clean owner open with no pending migration, media maintenance, or `restoration-control/` barrier.

### Changed

- **Faster click-to-window startup (`apps/numera-wiz/src/desktop.rs`, `src/client.rs`, `src/server.rs`, `src/lib.rs`, `crates/nw-engine/src/lib.rs`):** skips synchronous parent `ffmpeg -version` probes during startup discovery, replaces dual 97+ MB executable SHA-256 hashes with a shared compile-time release `build` ID (also stopping `OWNER_VERSION_CONFLICT` when `Numera Wiz.exe` launches right after `Numera-Wiz-cli.exe`), parallelizes `Engine::new` `ffmpeg`/`ffprobe` identity checks, adds `CREATE_NO_WINDOW` to manual validation probes, and starts the desktop window immediately while attaching the background owner concurrently (preserving synchronous attach for `FrameObserver` and `NUMERA_WIZ_SYNC_ATTACH`).
- **Editing workspace visual refinements (`crates/nw-ui/src/`):** restores the gap-centered project title in the 36 px custom title bar (`help_resp.rect.max.x`), removes blue underlines from dock panel tabs (keeping the underline only on the active top-bar mode tab), trims panel headers to 28 px and the Tools rail to 36 px, keeps the default top-center Editing header to a single `Program` tab (with `Video Scopes`, `Color Grading`, and `Reference` available via the panel menu, `Window` menu, and non-Editing presets), uses a deep `#0a0a0a` monitor canvas with flat sunken `Fit`/`1/2` selectors, a higher-contrast scrub bar, and 12 centered transport buttons, updates the `Project` bin search pill and custom rectangular zoom slider thumb, and redraws `Timeline` with neutral toolbar toggles, a single 2 px yellow render bar, slim `18×34` track badges, a single left head-frame video thumbnail with solid clip body, smooth bottom-anchored filled audio waveforms, `[X]` cross-dissolve on `A1` only, and a filled bottom scrollbar thumb.

## [1.5.1] - 2026-12-28

Precision visual polish following the `v1.5.0` `3440×1392` headless OpenGL screenshot audit: restored the gap-centered project title in the custom title bar, supersampled Phosphor SVG icon rasterization `2×` for sharper `1.0×` DPI strokes (hamburger menus and `folder-up`), improved `folder-up` icon legibility, and expanded bottom padding beneath the `Aud` meter `L/R/dB` and `M/S/I/TP` LUFS footer.

### Fixed

- **Centered title bar project name (`titlebar_menus.rs`, `titlebar.rs`):** returned the `"Help"` menu right edge from `inline_menus` instead of the full bar's `ui.min_rect().max.x`, restoring the centered project title and gap-only drag region.
- **Razor-sharp `1.0×` DPI Phosphor SVGs (`svg_icons.rs`, `studio_ref_edit.rs`, `studio_ref_timeline.rs`, `studio_ref_meter.rs`, `studio_ref_project.rs`):** `2×` supersampled SVG rasterization (`32..=128 px`, 16 px buckets), bumped panel hamburger `UiIcon::List` from `13 px` to `15 px`, and brightened `UiIcon::FolderUp` at `16 px`.
- **`Aud` meter footer spacing (`studio_ref_meter.rs`):** reserved `90 px` below the meter well (up from `76 px`) with `13.5 px` row spacing so `TP – dBTP` sits cleanly above the bottom pane border.

## [1.5.0] - 2026-12-28

Pixel-exact studio editing workspace rebuild backed by 63 real MIT/Apache-2.0 Phosphor SVG icons rendered via `resvg` + `tiny-skia`, exact dark/light studio palette hex tokens, exact docking proportions, crisp `1 px` inside pane borders, non-overlapping track headers, clipped timeline ruler and filmstrip clips, `116 px` dB/LUFS `Aud` meter, and slim `24 px` status bar.

### Added

- **Phosphor SVG icon renderer (`crates/nw-ui/src/svg_icons.rs`, `assets/icons/`):** bundled 63 MIT/Apache-2.0 Phosphor SVGs (with `assets/icons/ATTRIBUTION.md`) rasterized once in pure Rust via `resvg = "0.51.0"` (`default-features = false`) + `tiny-skia = "0.12.0"` into cached `TextureHandle` textures tinted at draw time (WASM-clean, zero system-font/fontconfig dependency).

### Changed

- **Exact palette tokens, pane borders, and dock layout (`theme_palettes.rs`, `studio_dock.rs`, `studio_ref_edit.rs`):** applied exact dark (`#000000` gutter, `#1d1d1d` panel, `#242426` header, `#0e0e0e` sunken, `#303030` border, `#2f6bdf` accent, `#4096f3` accent text) and light studio hex tokens, `top_ratio = 0.54`, `top_left_ratio = 0.36`, `top_mid_ratio = 0.36`, `bottom_col_ratio = 0.29`, `TOOLS_WIDTH = 40.0`, `meters_width = 116.0`, `PANEL_HEADER_H = 32.0`, `PANE_GAP = 4.0`, and crisp `1.0 px` `StrokeKind::Inside` pane borders.
- **Integrated title bar (`titlebar.rs`, `titlebar_menus.rs`):** `14.5 px` mode tabs with `16 px` spacing, spacious `12.5 px` inline menus, gap-centered project title, `EDITING` + `Layout` workspace switcher, removed redundant Gear icon, and Phosphor SVGs for every chrome control.
- **Source & Program monitors (`studio_ref_monitors.rs`):** `#1d1d1d` Source well, `show_rulers: false` default (`crates/nw-domain/src/preferences.rs`), `82 px` 3-row Program footer with Wrench settings popup, ticks, 4 pentagon flags, ring scrollbar handles, and 13-button Phosphor transport strip + far-right `+`.
- **Project bin (`studio_ref_project.rs`):** `folder-up` breadcrumb, bordered `#0e0e0e` search box with lens icon, `124×86 px` amber folder cards with zero label overlap, and `28 px` bottom bar with view toggles + `Search`, `FolderOpen`, `FilePlus`, and `Trash` actions.
- **Tools rail, Timeline, and `Aud` meter (`studio_ref_timeline.rs`):** `40 px` Tools rail with `30×30` slots and `16×16` SVGs, `166 px` non-overlapping track headers (`Nest`, `Magnet`, `Link`, `Marker`, `Wrench` toolbar + lock icon clear of patch badges), clipped ruler with yellow/green render bar, tiled filmstrip thumbnails across video clips, `116 px` `Aud` meter with full `0..-57` dB scale, `L`/`R`/`dB` labels, and right-aligned `M`/`S`/`I`/`TP` LUFS readout.
- **Slim status bar (`studio_shell.rs`):** `24.0 px` muted tool-hint bar without the idle green `Ready` pill.

### Removed

- Deleted superseded hand-drawn chrome icon module `crates/nw-ui/src/icons_chrome.rs` and unused dead helpers (`status_bar_frame`, `ChromeIcon`, `focus_label`).

## [1.4.0] - 2026-12-27

Full Editing workspace redesign matching the studio reference layout, unified 38 px custom integrated title bar, Inter + JetBrains Mono typography with Vazirmatn Persian fallback, 17 grouped vector NLE tools with dynamic `Alt` Zoom, built-in Demo Project (`Ocean_Sunset`, `Aurora_Timelapse`, `City_Night_Drive`, `Desert_Dunes`, `Misty_Forest`, `Neon_Loop`, `Ambient_Score`), Rust `1.101.0`, exact-case `Uninstall.exe`, `V13-BACKLOG-001` & `V13-BACKLOG-002` fixes, and zero-intrusion headless QA support.

### Added

- **Unified 38 px custom integrated title bar (`titlebar.rs`, `titlebar_menus.rs`):** frameless resizable window with drag-to-move, double-click Maximize/Restore, edge resize handles, `Home`, underlined `Import` / `Edit` / `Export` mode tabs, inline `File..Help` menus, centered project title, workspace switcher, theme/prefs/quick-export/progress/search/volume/full-screen icons, and Windows-style caption buttons (`Minimize`, `Maximize/Restore`, `Close` routing through unsaved-changes prompt).
- **Reference 6-panel Editing workspace (`studio_ref_edit.rs`, `studio_ref_monitors.rs`, `studio_ref_timeline.rs`):** `Source` / `Effect Controls` / `Audio Clip Mixer` / `Metadata`, `Program` monitor with 3-row vector scrub/transport controls, `Properties` / `Essential Graphics` / `Text`, `Project` bin with amber folders and thumbnails, vertical `Tools` rail, `Main Edit` timeline (`V3..V1`, `A1..A3`, `Mix`, cross-dissolve box, waveforms, hatch strips, `[1]` channel tags, colored markers), and `Aud` vertical dB/LUFS peak meter — all with independent draggable splitters and 4 px flat gutters.
- **Built-in Demo Project & procedural video engine (`demo_video.rs`, `demo_project.rs`, `demo_materialize.rs`):** deterministic 6-scene + 3-graphic renderer displaying `Ocean_Sunset.mp4` at playhead `00:00:04:06` on launch, plus background FFmpeg 9.1 MP4/WAV materialization (`File -> Save Demo Media Files (.mp4)…`).
- **17 grouped vector NLE tools (`icons_tools.rs`, `icons_chrome.rs`):** 9 rail slots with flyout corner triangles, solid `#265bc1` active highlight, tooltips, dynamic `Alt`-held Zoom `+`/`-`, and crisp vector chrome glyphs replacing all emoji/dingbat fallbacks.
- **Headless QA window mode (`NUMERA_WIZ_HEADLESS_WINDOW=1`):** launches at the bottom of the Z-order sized to the primary work area without focus theft.

### Changed

- **Rust `1.101.0`:** upgraded toolchain pin, workspace/xtask `rust-version`, CI/release workflows, README badge, and docs from `1.100.1` to `1.101.0`.
- **Exact-case `Uninstall.exe`:** renamed Windows MSI uninstaller helper from `uninstall.exe` to `Uninstall.exe` across WiX, staging script, release signing workflow, and docs.
- **Bundled typography:** added SIL OFL-1.1 `Inter` (`Regular`, `Medium`, `SemiBold`, `Bold`, `Italic`) and `JetBrains Mono` alongside `Vazirmatn` fallback, explicitly registering the `Regular` font family.

### Fixed

- **`V13-BACKLOG-001`:** `Preferences -> Media & Import` format chips now wrap cleanly (`ui.horizontal_wrapped`) with spacing.
- **`V13-BACKLOG-002`:** opening any of the 9 top menus (`File`..`Help`) immediately dismisses open transient modals/overlays.

## [1.3.0] - 2026-12-26

Major studio overhaul, pure-Rust FFmWiz & MuxCls parity tools, WiX v5 custom-directory `.msi` installer with signed `Uninstall.exe`, renamed GUI executable (`Numera Wiz.exe` / `Numera Wiz`), smart FFmpeg discovery without bundled duplicates, user-configurable cache/temp storage off `C:`, 14 palettes + custom hex builder, independent 4-quadrant splitters, monitor guides with magnetic snapping, EN/FA layout-independent shortcuts, and deep-debug fixes (`DD-001`–`DD-025`).

### Added

- **Pure-Rust FFmWiz & MuxCls parity (`donor_tools`, `rust-anything` gated `1941/1941`):** Quick Outputs (GIF/Boomerang/Loop/Thumbnail), PiP/Overlay/HStack/VStack/XStack compositing, multi-part splitting with output size estimator, `1.5`/`150%`/`+6dB` volume parser, picture look summary, smart language-aware remux naming, output-folder recursion safety guard, plus **Quick Tools** GUI tab and interactive `Numera-Wiz-cli wizard` / `Numera-Wiz-cli mux-clean` modes.
- **Custom-directory WiX v5 `.msi` installer:** signed `windows-x64` and `windows-arm64` MSIs using `WixUI_InstallDir`, Control Panel registration, and signed in-folder `Uninstall.exe` invoking `msiexec.exe /x {ProductCode}` (retired Inno Setup `-setup.exe`).
- **Smart multi-tier FFmpeg discovery & custom path UI/CLI:** auto-detects `PATH`, WinGet, Scoop, Chocolatey, POSIX dirs, or custom saved paths (`ffmpeg.status` / `ffmpeg.set_path`) with zero duplicate bundled FFmpeg inside release archives or MSI.
- **Custom cache/temp storage paths:** relocate workspace `cache_dir` and `temp_dir` off drive `C:` via Preferences, `NW_CACHE_DIR`/`NW_TEMP_DIR`, `storage-paths.json`, or `storage.paths.{get,set}`.
- **14 studio palettes, brightness slider, 11 accents & Custom `#RRGGBB` hex builder:** live WCAG contrast check and `14 px` default base font size.
- **Independent 4-quadrant splitters & monitor guides:** draggable horizontal row and independent top/bottom column splitters, toggleable monitor rulers, draggable H/V guides with `8 px` magnetic snap, and interactive crop overlay on Source and Program monitors.
- **Layout-independent EN/FA shortcuts:** physical-key and Persian ISIRI 9147 character mapping for single-key tools, playback, markers, `Ctrl+K`, and `Ctrl+,`.
- **Complete 0-to-100 tutorial:** added [docs/TUTORIAL.md](docs/TUTORIAL.md).
- **Updated branding:** rebuilt all icon and PNG assets directly from the supplied transparent logo without cropping or distortion.

### Changed

- **GUI binary name:** renamed staged Studio executable to `Numera Wiz.exe` (Windows) and `Numera Wiz` (Linux); dedicated CLI/MCP bridge remains `Numera-Wiz-cli[.exe]`.
- **Header, menu, and icon polish:** replaced text chrome buttons with minimalist Sun/Moon/Gear/Help icons, crisp horizontal double-edge razor / arrow+`>>` / bracket / 5-finger palm / Alt-aware Zoom tool icons, universal `PointingHand` hover cursors, responsive multi-column Effects cards, accurate GPU-aware live FFmpeg command preview, and updated Donate subtitle (`"If this project helps you, donations are appreciated."`).
- **Opaque silver theme sweep:** clips the previous theme's solid surface and header/status bands behind the brushed-silver ribbon.
- **Startup latency:** cached CLI executable identity read with `OnceLock` (eliminates repeated 58.8 MB hashing per command).
- **Brand cleanup:** removed third-party suite names from active UI, tooltips, source labels, docs, and manifests.

### Fixed

- **`DD-022` (Theme toggle `VALIDATION_ERROR`):** switched `ui.preferences.set` dispatch in `workspace.rs` from `mutate` to `query` so toggling themes no longer triggers red `Attention`.
- **`DD-002` (Preferences width blowout):** enforced bounded `fixed_size` window and explicit `set_max_width` inside `ScrollArea::vertical()`.
- **`DD-023` (Overlapping popups):** added `close_transient_overlays()` so opening any modal or popover dismisses sibling overlays cleanly.
- **`DD-024` (Empty FFmpeg Engine prefs):** wired live status detection, custom path inputs, and verify/apply actions.
- **`DD-025` (`Mode: Commands` UIA ref orphan):** kept the Studio mode bar visible in `Commands` mode.
- **`DD-003` (Hardcoded command count):** replaced hardcoded `559` counts with live `commands::active_registry().len()` (`570`).
- **`Item 41` (CTI covering `00:00`):** separated CTI scrub cap band (`16 px`) above ticks and enforced adaptive `>= 88 px` timecode label stride.
- **Single-frame `tiff_pipe` intake:** verified `nb_read_packets >= 1` when `nb_read_frames == "1"` and dimensions are valid.

## [1.2.0] - 2026-12-26

studio-aligned UI overhaul, Preferences with 6 Studio palettes and font scaling, 34 FFmpeg 9.1 import format families, 11 FFmpeg 9.1 engine fixes, tighter branding assets, Windows Inno Setup installer/uninstaller, and performance cleanup.

### Added

- **Studio Preferences (`Ctrl+,`, `ui.preferences.get` / `ui.preferences.set`):** 6 color palettes (`Obsidian`, `Graphite`, `Charcoal`, `Slate`, `Warm Ash`, `Daylight`), 6 accent swatches, adjustable font size (`11–20 px`, default `13.5 px`), UI density modes, reduced-motion toggle, frame cache and GPU probe controls, and persisted preferences synced across GUI, Web WASM, CLI, and MCP.
- **Broad FFmpeg 9.1 format registry (`media.formats.list`):** 34 self-contained video, audio, still-image, and subtitle format families listed in Preferences and categorized file dialogs, with strict rejection of playlist/external-reference inputs (`.m3u`, `.m3u8`, `.ffconcat`, `.mpd`).
- **Vector timeline & transport icons:** DPI-independent icons for all 10 timeline tools with live `Alt`-key `+`/`-` indicator on the Zoom tool, floating cursor zoom badge, rich tooltips, and crisp transport controls.
- **3-column Export Studio:** source/format summary, encoding/GPU controls, and live FFmpeg CLI command preview with Copy button.
- **Help -> Donate & GitHub link:** copyable wallet addresses matching the repository Donate section and clickable link to `https://github.com/KiaroSama/Numera-Wiz`.
- **Unsaved changes exit guard:** intercepts window close and `File -> Exit` when edits are pending with `Save and close`, `Discard changes`, and `Cancel` actions.
- **Windows Inno Setup 6 installer & uninstaller:** signed `windows-x64` and `windows-arm64` setup executables installing `unins000.exe` inside the install folder, Control Panel Uninstall registration, and optional `/PURGEDATA` cleanup.
- **Native Windows DWM titlebar sync:** synchronizes dark mode, caption color, and caption text immediately on every palette switch.

### Changed

- **Cleaner top bar & maximized startup:** window opens maximized by default, removes the duplicate logo/title banner from the header, and enlarges the tight-cropped transparent app icon across Windows taskbar and branding assets.
- **Timeline & CTI responsiveness:** separate ruler scrub ID, pentagon CTI cap, plain wheel vs `Shift+Wheel` horizontal pan vs `Ctrl/Alt+Wheel` cursor-anchored zoom, and Hand tool 2D pan.
- **Performance & accessibility:** stopped per-frame token recomputation, reused preview GPU textures via `TextureHandle::set`, virtualized `Commands` explorer (now 2-column split pane) and `Ctrl+K` palette with `show_rows`, raised status bar height so pills never clip, and gave every top menu distinct `Menu: <name>` AccessKit labels and painted hover/focus states.
- **Dependencies:** bumped `quick-xml` (`0.43.0`), `rmcp` (`3.17.0`), `rustix` (`1.1.7`), `schemars` (`1.2.3`), `sha2` (`0.11.3`), `serde` (`1.0.230`), `serde_json` (`1.0.157`), and pinned `taiki-e/install-action` (`v2.91.6`).

### Fixed

- **11 FFmpeg 9.1 filter & encoder bugs:** `colorspace_cuda` option syntax, `procamp_vaapi` brightness scaling and gamma guard, `hdr_compand` Hable tonemap, `invert_channels` RGB negate, `drawvg=script=`, Windows `drawtext` font path, explicit `[0:a]` pad on audio visualizers, `twirl` rotate expression, and QSV `-look_ahead` guard for `h264_qsv` only.
- **Workspace switching:** `open_edit_mode()` now clears `command_workspace.open` so switching out of `Commands` works cleanly.
- **Security hardening:** canonicalized subprocess/chromedriver paths and rejected parent-traversal root paths flagged by static analysis.

## [1.1.1] - 2026-12-24

Accessibility and status-bar polish patch following live `agent-desktop` and Chrome E2E review of `v1.1.0`.

### Fixed

- **studio dock tab accessibility and clicks:** replaced custom `allocate_exact_size` tab strips with flat studio-styled `egui::Button` widgets, explicit quadrant `id_salt` values, and `request_repaint()` so both pointer and Windows UIA / AccessKit clicks reliably switch `Source`, `Effect Controls`, `Audio Clip Mixer`, `Metadata`, `Program`, `Video Scopes`, `Color Grading`, `Reference`, and bottom-left tabs.
- **Command Palette row accessibility:** replaced non-button clickable row wrappers with accessible `Role::Button` `egui::Button` rows using `LayoutJob` formatting so UIA / AccessKit clicks close the palette and activate the selected command, effect, or workspace.
- **Status bar FPS readout:** widened the bottom-right frame-rate chip from `116px` to `142px` so `60 fps · 16.7 ms` renders without truncation.

## [1.1.0] - 2026-12-24

Silent Windows launch, studio-faithful workspace layout, theme transitions, caching performance, CLI ergonomics, and paired browser E2E checks.

### Added

- **Silent Windows GUI launch:** switched Windows release builds of `Numera-Wiz.exe` to the GUI subsystem, added `CREATE_NO_WINDOW` on helper process spawns, and updated the desktop icon asset to 256px while keeping `Numera-Wiz-cli.exe` as a console binary.
- **studio 4-quadrant Studio workspace:** embedded SIL-OFL `Inter` and `JetBrains Mono` fonts (with `Vazirmatn` RTL fallback), exact studio Darkest/Medium/Light tokens, a 9-menu application bar (`File` through `Help`), 9 workspaces with `Shift+1..9` focus shortcuts, a 38px header bar, and a 24px live status bar.
- **Glimm silver theme sweep:** added a 680ms horizontal metallic sweep animation when switching between Dark/Medium and Light themes, with Reduced Motion bypass.
- **Command Palette and Quick Export:** added `Ctrl+K` command/effect/workspace search and a header Quick Export popover with GPU presets.
- **Performance and caching:** added adaptive owner attach backoff, cached immutable `commands.list` payloads, a 64 MiB byte-budgeted LRU `FrameCache`, and cached UI filter index lists.

### Changed

- **CLI `op` ergonomics:** mutating `Numera-Wiz-cli op` calls automatically issue a replay scope and idempotency key when omitted.
- **Active documentation:** updated current-release archive and version labels in `README.md` and active manuals to `v1.1.0` while leaving historical evidence logs and receipts unchanged.

### Fixed

- **GPU panel layout:** fixed `Extra HW frames` slider and numeric readout clipping in narrow panes.
- **Paired browser E2E (`ci/browser_e2e.py`):** replaced dynamic dict-lookup binary resolution with explicit `if` branches, asserted unauthenticated `/api/v1/session` rejection (`401`/`403`), added `/internal/pair` browser pairing verification checking `#pair=` stripping and hidden `#boot-status`, and verified non-blank rendered `<canvas>` pixels via stdlib PNG decoding.

### Removed

- Removed unused `xtask/src/macos_component.rs` helper module.

## v1.0.1 (2026-12-24)

Full `1.md` Rev 7.0 compliance closure across accessibility, media lowering, browser E2E, and hardware qualification.

### Added

- **Native AccessKit UIA bridge:** enabled `eframe` `"accesskit"` feature on desktop targets (`nw-ui`, `numera-wiz`) so Windows UI Automation exposes Studio controls alongside labels.
- **Mandate FFmpeg 9.1 lowering (`R21`):** wired `nw_engine::mandate_media::{audio_mix, visual_ops}` into `MandateRuntime::dispatch` to attach structured `ffmpeg_plan` (`filtergraph` + `argv_preview`) payloads to media-producing mandate commands (`crates/nw-service/src/runtime/mandate/media_lowering.rs`).
- **Real FFmpeg 9.1 E2E suite:** added `crates/nw-engine/tests/mandate_ffmpeg_e2e.rs` verifying `mandate_media`, all 6 Annex B effect families (plus `CAPABILITY_UNAVAILABLE` rejections), and `MuxCls` multi-track MKV cleanup with `ffprobe` across all 4 CI OS targets.
- **Headless Chrome browser E2E (`R13`, `R14`, `C02`):** added stdlib CDP script `ci/browser_e2e.py` and the `browser-e2e` job in `.github/workflows/ci.yml` testing embedded WASM Studio canvas rendering, zero JS/WASM exceptions, and authenticated vs unauthenticated loopback API behavior.

### Notes

- Per explicit owner decision, portable releases retain the signed ZIP layout (`bin/Numera-Wiz.exe` + `bin/Numera-Wiz-cli.exe` + `components/{ffmpeg.exe,ffprobe.exe}`) rather than a single self-extracting EXE.

## v1.0.0 (2026-12-23)

First public v1.0.0 baseline for Numera Wiz as a Pure Rust and FFmpeg media editor and utility suite.

### Added

- **Pure Rust workspace:** `nw-domain`, `nw-platform`, `nw-engine`, `nw-store`, `nw-service`, `nw-ui`, `apps/numera-wiz`, and `xtask` targeting Rust `1.101.0` (edition `2024`) with `unsafe_code = "deny"` and `clippy::await_holding_lock = "deny"`.
- **Studio UI (desktop and WASM):** `eframe`/`egui` shell with `Media Tools`, `Projects & Edit`, `Color & Effects`, and `Commands` workspaces plus `Dark`, `Medium`, and `Light` themes modeled around studio and compositor workflows.
- **Media Tools workspaces:** seven tabs covering `Stream Cleanup`, `Probe & Reports`, `Cut & Join`, `Audio & Loudness`, `Encode & Retime`, `Subtitles & Covers`, and `Engine & Import`.
- **FFmWiz utility baseline (F01 through F15):** probing, HTML/text/JSON inventory reports, Avid ALE clip logs, packet cuts and joins, track append, audio loudness and volume edits, H.264/HEVC/AV1/VP9 encoding, video retiming, scene detection, subtitle burning, cover art edits, contact sheets, and typed FFmWiz settings import.
- **MuxCls Rust rewrite:** exact original-index and per-type position track removal, disposition updates, Matroska and MP4 tag edits, chapter review and FFmetadata exchange, RIFF/RF64 cue inspection, and video signaling checks.
- **Durable local owner and storage:** `redb`-backed state with immutable plan hashing, replay scopes, idempotency keys, background job persistence, and bounded rotating JSON Lines logging under `<data-dir>/logs/owner.jsonl` with automatic field redaction.
- **Dual binaries and permanent four-surface parity:** `Numera-Wiz` (Desktop GUI, embedded offline Web WASM UI via `serve`, full CLI, and MCP bridge) and `Numera-Wiz-cli` (dedicated headless agent CLI and MCP bridge that never opens a GUI window and prints help when called with no arguments), plus the standalone Web WASM bundle (`Numera-Wiz-v1.0.0-web.zip`). All four surfaces share `ACTIVE_COMMANDS` with CI enforcement in `apps/numera-wiz/src/parity_tests.rs` ([ADR-0001](docs/adr/0001-surface-parity-gui-web-cli-mcp.md)).
- **CLI and MCP transports:** shared live command registry across CLI subcommands, canonical `request`, official MCP `stdio` bridge (`Numera-Wiz-cli --access-profile agent bridge --transport stdio`), and loopback HTTP `/mcp` on port `1578`, with discovery-only default `agent` access and scoped owner-issued bearer profiles.
- **Multi-harness agent integration:** 14 synced plugin/marketplace manifests at `1.0.0`, `agents setup` config generator (`claude`, `codex`, `cursor`, `generic`), standalone MCP templates targeting `Numera-Wiz-cli`, Claude Code loopback HTTP PowerShell launcher, and shared `skills/numera-wiz/` + `skills/numera-wiz-ffmpeg/` workflow instructions with direct CLI quick reference.
- **Packaging and release docs:** three release editions across four 64-bit targets (`windows-x64`, `windows-arm64`, `linux-x64`, `linux-arm64`) — Portable (`Numera-Wiz-v1.0.0-*`), dedicated Agent CLI (`Numera-Wiz-cli-v1.0.0-*`), and Standalone Web WASM (`Numera-Wiz-v1.0.0-web.zip`) — with SHA-256 checksums, RSA-3072 signature verification, Windows Authenticode checks, and GitHub attestation steps in [docs/INSTALL.md](docs/INSTALL.md).
- **Security and CI gates:** `Gitleaks` secret-scanning workflow backed by `xtask/security-scan`, `ci.yml` build and verification workflows, `workflow_dispatch` release/qualification gating, and contributor policies for `Snyk`, `Semgrep`, `CodeQL`, and the 800-line file ceiling.
- **Multi-vendor GPU acceleration everywhere:** unified `gpu_accel` runtime probing and tuning across `CUDA`/`NVENC`, `Vulkan Video`, `AMD AMF`, `Intel QSV`, `VAAPI`, and `D3D11VA`, zero-copy VRAM filter coalescing, tuned encoder flags, automatic CPU fallback with exact `fallback_reason`, `HardwareAcceleration::Preferred` UI rendering, `ComputePolicy::GpuAuto`, and synced `gpu.status`, `gpu.configure`, and `gpu.benchmark` commands across GUI, Web, `Numera-Wiz-cli`, and MCP.
- **Bundled FFmpeg 9.1 (`n9.1-56-ge31618adba`):** pinned and SHA-256-verified static FFmpeg/ffprobe 9.1 across all four 64-bit portable release archives (`components/`) with automatic sibling discovery in both `Numera-Wiz` and `Numera-Wiz-cli`, plus SVT-AV1 4.x VBR `mbr=0` compatibility and FFmpeg 9.1 CI verification.
