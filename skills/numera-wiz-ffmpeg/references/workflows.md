# Native Numera Wiz Workflow Mapping

Map common `kajisho5/ffmpeg-skill` tasks to Pure Rust `Numera-Wiz-cli` / MCP
operations (identical to the Desktop GUI and Web Studio surfaces; see
[ADR-0001](../../../docs/adr/0001-surface-parity-gui-web-cli-mcp.md)). **Zero
Python runtime is used.** Always run `commands.list` and `commands.schema` on
the active binary/profile first: if a command is absent or returns
`CAPABILITY_UNAVAILABLE`, stop and report that exact gap instead of shelling out
to raw `ffmpeg` or `ffprobe`.

Every mutating workflow follows:

```text
media.probe -> assets.register -> plan command -> plans.inspect (review argv) -> jobs.submit -> jobs.inspect / artifacts.manifest -> artifacts save
```

| Workflow | Native `Numera-Wiz-cli` / MCP operation(s) | Notes & verification |
| --- | --- | --- |
| **Cut (keyframe / copy)** | `media.cut`, `media.split_plan` | Lossless packet copy snaps to original keyframes; verify resulting start/end timestamps with `media.probe` and `media.analyze.stream`. |
| **Smartcut (frame-accurate cut)** | `media.cut` + `media.encode` / timeline `clips.trim` + `clips.split` | Check live `media.cut` schema for accurate-cut support. When re-encoding only the boundary or full span, verify output duration and `media.analyze.reference` (PSNR/SSIM) where applicable. |
| **Join / append segments** | `media.join` (or `streams.add` for tracks) | Compatible Matroska segments can join without re-encoding. Review codec, time-base, and channel-layout warnings in `plans.inspect`. |
| **Reframe (16:9, 9:16, 1:1, crop/pad)** | `media.encode` (or NLE project sequence aspect + `timeline.render_mixed`) | Reframe *before* burning captions. Check live `media.encode` schema for scale/crop/pad parameters; verify output dimensions with `media.probe` and `media.preview_frame`. |
| **Speedramp / retime & reverse** | `media.retime` | Supports registered short FFV1 speed and direction changes; check active `media.retime` schema for supported codecs/ranges and whether variable speed ramps are available. |
| **Loudness / LUFS** | `media.analyze.loudness`, `media.analyze.volume`, `audio.normalize`, `audio.mix_peak_normalize.plan` | Measure integrated LUFS and true peak first (e.g. `-14 LUFS / -1.0 TP` video, `-16 LUFS / -1.0 TP` podcast). Re-measure output after `audio.normalize` to confirm it did not clip. |
| **Silence detection & removal** | `media.analyze.volume` / `media.analyze.loudness` + `audio.edit` / `media.cut` | Check live registry for automated silence detection before promising one-shot removal; otherwise plan explicit sample/time ranges in `audio.edit` or `media.cut` from measured dB regions. |
| **Captions & burn-in** | `subtitles.burn`, `captions.export_vtt` | Burn embedded or registered SubRip captions with explicit SDR preservation or HDR tone mapping. Export committed sequence captions as UTF-8 WebVTT and verify `document_sha256`. |
| **Cover art** | `cover.add`, `cover.replace`, `cover.remove`, `cover.extract` | Register media and separate PNG/JPEG image. Check container qualification (MP4 without existing cover for `cover.add`; Matroska/MP4 stream index for `replace`/`remove`). |
| **Contact sheets / frame review** | `media.preview_frame`, `timeline.preview_frame`, `previews.observe` | Decode targeted RGBA frames (e.g. 160x90) or source/timeline stills and verify digest. Check live registry if a tiled PNG contact-sheet command (e.g. `timeline.thumbnail`) is advertised. |
| **HDR-to-SDR** | `subtitles.burn` (HDR tone-map option), `media.encode` | Inspect probe color primaries, transfer, and matrix first. Select explicit tone mapping rather than letting an SDR encode flatten HDR/Dolby Vision footage. |
| **Stream cleanup (MuxCls)** | `streams.clean.resolve`, `streams.clean.report`, `streams.clean`, `streams.clean.batch_plan`, `streams.clean.folder_batch_plan`, `metadata.patch`, `disposition.patch`, `chapters.*` | Preserve exact original stream indices (`0` is valid), independent audio/subtitle ordering, attachments, chapters, tags, and dispositions. Review every dropped/retained row before `jobs.submit`. |
| **FFmWiz config import** | `config.import.ffmwiz`, `jobs.plan` | Import existing FFmWiz configuration text with field diagnostics, review the compiled plan, and submit via `jobs.submit`. |
| **Batch & folder processing** | `assets.register_folder`, `assets.folder_inspect`, `streams.clean.folder_batch_plan`, `streams.extract.folder_batch_plan`, `media.encode_folder_plan`, `batches.plan_inspect`, `batches.submit` | Inspect immutable snapshot completeness, probe failures, and excluded companions before submitting. Partial batch failure returns exit status `9` and must never be reported as full success. |

## Verification checklist (post-execution)

- Job state is terminal and published via `jobs.inspect` (never trust exit code `0` alone).
- `artifacts.manifest` returns a verified SHA-256 digest matching the saved file.
- `media.probe` on the output matches expected container, codec, dimensions, frame rate, duration, stream layout, and tags.
- `media.analyze.loudness` confirms target LUFS and true-peak ceiling on normalized deliverables.
- `media.preview_frame` (when vision is available) inspects picture output after crops, burns, grades, or retimes; otherwise report explicitly that pixels were not visually inspected.
- Originals remain untouched and unmodified.

## Report format

Keep reports concise, numeric, and grounded in returned tool JSON:

```text
Done: <output> — <duration>, <WxH>, <fps>, <video codec>, <audio codec>, <LUFS>
Workflow: <command_1> -> <command_2> -> verified
Plan/Job/Artifact: <plan_id> / <job_id> / <artifact_id> (<sha256 prefix>)
Check: <passed checks or explicit missing capability>
Notes: <warnings, keyframe snap, VFR->CFR, or uninspected pixels>
```
