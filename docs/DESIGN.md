# Numera Wiz Studio Design System

Numera Wiz ships a precision, dark-first desktop and browser Studio UI (`apps/studio-web`, built with Next.js 16, strict TypeScript, and Tailwind CSS v4) paired with a native `wgpu 31` Program Monitor surface (`crates/nw-gpu`, `DX12` default on Windows and runtime-switchable to `Vulkan`).

## Color Themes

Three built-in themes switch live from the studio header selector (`ThemeKind::Dark`, `ThemeKind::Medium`, `ThemeKind::Light`):

| Token | Dark (Default) | Medium | Light | Role |
|---|---|---|---|---|
| `app_bg` | `#0B0E14` | `#1C2026` | `#E8EDF3` | Root window canvas |
| `header_bg` | `#11161F` | `#232830` | `#F8FAFC` | Top toolbar and timeline ruler |
| `panel_bg` | `#141922` | `#272C35` | `#F8FAFC` | Docked panels |
| `card_bg` | `#19202C` | `#2E3440` | `#FFFFFF` | Cards, catalog rows, effect entries |
| `elevated_bg` | `#212A38` | `#38404E` | `#ECF1F7` | Inputs, secondary buttons |
| `field_bg` | `#0D1118` | `#1E232B` | `#F1F5F9` | Numeric chips, timeline rails |
| `border` / `border_subtle` | `#2C3647` / `#202836` | `#465061` / `#363E4C` | `#CBD5E1` / `#E2E8F0` | Structural hairlines |
| `accent` | `#0284C7` | `#0284C7` | `#0369A1` | Primary action fill (Cobalt Cyan) |
| `accent_hover` | `#0EA5E9` | `#0EA5E9` | `#0284C7` | Primary hover accent |
| `focus` | `#38BDF8` | `#5BC8FA` | `#0284C7` | Active nav, selection stroke, focus ring |
| `text` / `text_dim` / `text_faint` | `#ECF1F7` / `#B4BFCF` / `#8896AA` | `#F1F5F9` / `#CBD5E1` / `#9EACBE` | `#0F172A` / `#334155` / `#475569` | Text hierarchy |
| `success` | `#4ADE80` | `#4ADE80` | `#166534` | Ready, Succeeded, audio track indicator |
| `warning` | `#FBBF24` | `#FBBF24` | `#92400E` | Retry needed, warnings, Bypassed, stale |
| `danger` | `#F87171` | `#FCA5A5` | `#991B1B` | Attention, Failed/Cancelled/Interrupted |
| `info` | `#38BDF8` | `#7DD3FC` | `#075985` | Working, Running/Verifying, video track indicator |

Radii are `radius_sm = 6px`, `radius_md = 8px`, header height `header_h = 44px`, and base grid gap `gap = 6px`.

## Typography

- **Primary UI font:** `Vazirmatn` (`Regular`, `Medium`, `Bold`), embedded at compile time from `assets/fonts/`. Supports Latin and Persian/RTL glyphs natively.
- **Numeric / code / timecode font:** `JetBrains Mono` / monospace (tabular numerals) with `Vazirmatn` fallback so Unicode stream or clip titles render cleanly inside monospace readouts.
- **Scale:** Section header `16px Bold`, panel heading `15.5px Bold`, body `13px Regular`, buttons/nav `12.5px Medium`, monospace readouts `11–12px`, pills/eyebrows `10.5–11px Bold`.

## Numeric Bounds & Overflow Prevention

Every number, byte count, duration, stream index, job ID, and timeline ruler readout follows three rules:

1. **Human-unit formatting:** Use `theme::format_bytes` (`B`, `KiB`, `MiB`, `GiB`) and `theme::format_duration_us` (`HH:MM:SS.mmm`), keeping exact raw values in hover tooltips.
2. **Bounded containers:** Render counters and metrics inside fixed-width tabular-numeral chips (`truncate`) and bounded sliders inside Inspector cards so narrow docked panels never overflow.
3. **Disjoint painter clip rects:** All custom canvas drawing (timeline ruler start/end timecodes, track headers, track lane rails, clip preview bars) paints strictly inside `painter.with_clip_rect(...)` so long rationals or narrow windows never bleed across borders.

## Workspace Map

- **Studio Header (`studio_shell.rs`):** Embedded `assets/branding/numera-wiz-256.png` logo (decoded via `png`, with monogram fallback), app title + version pill, workspace pills (`Media Tools`, `Projects & Edit`, `Color & Effects`, `Commands`, `Events`), live status pill, and theme switcher.
- **Media Tools (`media_catalog.rs`, `cleanup.rs`, `cleanup/plan_review.rs`, `job_controls.rs`):**
  - 7 workbench tabs: `Stream Cleanup`, `Probe & Reports`, `Cut & Join`, `Audio & Loudness`, `Encode & Retime`, `Subtitles & Covers`, `Engine & Import`.
  - Left catalog with rounded selectable cards, batch checkbox, and bounded stream/byte chips.
  - Center/right Stream Cleanup form with scrollable horizontally-bounded stream inventory table, Output path card, and Plan Review with semantic action/warning pills.
  - Bottom Jobs panel with alternating row cards, semantic `status_pill` state badges (`Succeeded` = Success, `Failed`/`Cancelled`/`Interrupted` = Danger, `Cancelling` = Warning, `Preparing`/`Running`/`Verifying`/`Publishing` = Info, `Queued`/`Skipped` = Neutral), and bounded progress chips.
- **Projects & Edit (`projects/widgets.rs`, `projects/lanes/rail.rs`, `projects/widgets/effects/`):**
  - Four-pane NLE layout: Bins (left), Multi-track Timeline (center), Inspector (right), Status bar (bottom).
  - Track lanes use a pinned header corner, tick ruler with disjoint left/right timecode clip rects, per-track video (`info`) / audio (`success`) accent stripes, and clipped alternating rails.
  - Picture effects live under `widgets/effects/` (`mod.rs`, `draft_panel.rs`, `actions.rs`, plus effect-specific controls) with selectable cards, `Bypassed` pills, hold-key count chips, and bounded sliders/drag values.

## Accessibility (WCAG 2.2 AA & AccessKit)

- **Contrast:** Primary text vs background exceeds `11:1` in Dark and Light themes and `9:1` in Medium. Secondary text (`text_dim`) and semantic pills exceed `4.5:1` across all three themes. Primary Cobalt Cyan buttons (`#0284C7` / `#0369A1`) pair with crisp white (`#FFFFFF`) text.
- **AccessKit semantics:** Custom-painted controls (`nav_pill`, tool rail tabs, track headers) publish `WidgetInfo::labeled(Role::Button, enabled, label)`. Status pills publish `Role::Label`. Catalog batch checkboxes and all text/numeric form fields bind labels via `.labelled_by(label.id)`.
- **Keyboard & tooltips:** Truncated paths, stream codecs, IDs, and formatted byte/duration chips expose full untruncated values on hover. Standard keyboard shortcuts and Escape/Ctrl+Enter flows remain intact.
