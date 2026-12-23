# Reference implementations

Numera Wiz uses one Rust application, one local owner and one FFmpeg media
engine. The implementation mandate assigns the first five projects below as
behavioral references. Additional projects inform specific decisions and
libraries provide runtime functionality. Each row names what the current
implementation uses and where the remaining work lives.

| Reference | Used by Numera Wiz | Remaining work |
| --- | --- | --- |
| [FFmWiz](https://github.com/KiaroSama/FFmWiz/tree/661a0d240ee29ca7cda496b635ae8c50e43d916b) | The [settings importer](../../crates/nw-domain/src/config_import.rs) and [CLI workflows](../manuals/CLI.md) cover registered inputs, stream selection, media probes, packet cuts, remux and encoding. The original GPL-3.0 source supplies the acceptance behavior. | Validate every utility family and the unfinished analysis and reporting operations against Annex A. |
| [MuxCls](https://github.com/KiaroSama/MuxCls/tree/0cf9596f7510f894babf36595efbc827fbbfaf04) | The [selector and remux planner](../../crates/nw-domain/src/mux.rs) and [batch runtime](../../crates/nw-service/src/runtime/batches.rs) adapt the standalone MIT and embedded FFmWiz cleanup behavior to shared Rust operations. | Complete the remaining original units, validated destination replacement, media categories and all-interface Annex D journeys. |
| [FilmCraft](https://github.com/storytold/filmcraft/tree/d643a886650bfbf16f24762274054575aa1e8f20) | The [workspace](../../crates/nw-ui/src/projects.rs) and [timeline widgets](../../crates/nw-ui/src/projects/widgets.rs) adapt the pane and interaction model, including Down/Up edit-point navigation on the selected track and [previous/next sequence marker navigation](../manuals/SEQUENCE_MARKER_NAVIGATION.md). The [service](../../crates/nw-service/Cargo.toml) pins `craft-aaf`, `craft-cfb` and `craft-timeline` from the same upstream ecosystem for actual interchange. | Complete the documented shortcuts, editing journeys and interchange acceptance matrix. |
| [EffectCraft](https://github.com/storytold/effectcraft/tree/9db7f3b21700fd821f215782ed1c82afe077880f) | The [versioned clip effects](../../crates/nw-domain/src/projects/effects.rs) and [FFmpeg filters](../../crates/nw-engine/src/media/picture_effects.rs) implement bounded picture operations in the shared timeline. The [capability decisions](../research-pack/handoff/13-annex-b-donor-capability-decisions.md) document the remaining upstream effects and their constraints. | Exercise the admitted effects through the packaged preview and export paths and cover the remaining Annex B cases. |
| [Vidonex](https://github.com/farshidrezaei/vidonex/tree/ae04a3a4e7e455dd3f5f8a954fd2ff0c668fa4c6) | The MIT Go project informed the separation of typed [timeline graph validation](../../crates/nw-domain/src/media/mixed_graph.rs) and [FFmpeg argument lowering](../../crates/nw-engine/src/media/mixed_ffmpeg.rs). Numera uses the graph for mixed picture and sound output. | Qualify the remaining transitions, effect families and mixed-format cases. |
| [FFmpeg](https://github.com/FFmpeg/FFmpeg/tree/n9.0.2) | Actual hosted component builds provide execution and probing. [Native packaging](../../xtask/src/main.rs) builds and qualifies the selected GPL-compatible configurations. | Expand platform profiles and confirm feature and hardware parity. |
| [Numera Video Sub Finder](https://github.com/KiaroSama/Numera-Video-Sub-Finder/tree/4f96ee7fc53c391c9209a7c23d8842a5478598df) | The [Windows ARM64 component](../../xtask/src/windows_component/arm64.rs) reuses the donor's GPL-3.0 native vcpkg approach and exact vcpkg baseline. The [ARM64 manifest](../../components/windows-arm64/vcpkg.json) selects the Wiz FFmpeg profile. The donor provided the pattern for root plugin distribution and four-target release checks. Its WebVTT exporter and independent Unicode and timing checks guide the [captions sidecar format](../manuals/PROJECTS.md#sequence-captions-and-subrip-sidecars). | Complete hosted WebVTT and package evidence for the selected release commit. |

Numera's media inventory offers the three document formats exposed by the
FFmWiz single-file report. The shared owner uses the registered probe to
produce a bounded HTML, text, or JSON document. [FFmWiz single-file reports](https://github.com/KiaroSama/FFmWiz/blob/661a0d240ee29ca7cda496b635ae8c50e43d916b/ffmwiz/modes_mediainfo.py#L394-L446)

## Supporting sources

| Reference | Adaptation |
| --- | --- |
| [ffmpeg-sidecar](https://github.com/nathanbabcock/ffmpeg-sidecar/tree/958985bfd064a671d15f547e768f61ce1610861b) | Bounded subprocess progress inspired the [media executor](../../crates/nw-engine/src/media/execution.rs). Numera controls process ownership and cancellation. |
| [Shotcut](https://github.com/mltframework/shotcut/tree/2b943b01b5b5ed0754a94b5f26ba0581b17d4035) | Proxy ownership and filter descriptor models inform the design. Complete proxy cache and filter qualification remain open. |
| [Av1an](https://github.com/rust-av/Av1an/tree/50f9ea6b6867288c1c287ec9a6787ec708fb8fb2) | Immutable segment descriptions and independently verified recovery are useful for admitted segmented jobs. General chunk recovery remains open. |
| [LosslessCut](https://github.com/mifi/lossless-cut/tree/9a38272d36b249df2ffcdb65b4b4d42101953735) | The [packet-copy cut guide](../manuals/CLI.md#cut-by-original-packet-boundaries) exposes actual packet boundaries and the limits of stream copy. |
| [egui and eframe](https://github.com/emilk/egui) | The shared native and browser UI uses the eframe dependency pinned in [Cargo.toml](../../Cargo.toml). |
| [Official Rust MCP SDK](https://github.com/modelcontextprotocol/rust-sdk) | The pinned `rmcp` dependency supplies actual stdio and Streamable HTTP transports. [MCP manual](../manuals/MCP.md) |

Add Edit follows FilmCraft's selection-first playhead cut. Numera resolves
the selected clips and one explicit focused fallback in the committed
sequence, then splits complete link groups in one project edit.
[FilmCraft Add Edit](https://github.com/storytold/filmcraft/blob/d643a886650bfbf16f24762274054575aa1e8f20/crates/engine/src/commands.rs#L2056-L2069) · [FilmCraft razor](https://github.com/storytold/filmcraft/blob/d643a886650bfbf16f24762274054575aa1e8f20/crates/edit/src/lib.rs#L308-L340)

FilmCraft exposes Delete Track and an empty-track selection in Delete Tracks.
Numera's `tracks.remove` accepts one identified empty track with explicit
content and routing policies. The project retains the edit for Undo and Redo.
[FilmCraft Delete Track](https://github.com/storytold/filmcraft/blob/d643a886650bfbf16f24762274054575aa1e8f20/crates/engine/src/commands.rs#L2174-L2182) · [FilmCraft empty-track selection](https://github.com/storytold/filmcraft/blob/d643a886650bfbf16f24762274054575aa1e8f20/crates/engine/src/sequence_tools.rs#L771-L837)

Sequence marker navigation follows FilmCraft's strict earlier/later search by
marker start. Numera resolves the destination from the committed sequence index
and exposes it to the shared editor and registry clients. [FilmCraft next marker](https://github.com/storytold/filmcraft/blob/d643a886650bfbf16f24762274054575aa1e8f20/crates/engine/src/commands.rs#L2412) · [FilmCraft previous marker](https://github.com/storytold/filmcraft/blob/d643a886650bfbf16f24762274054575aa1e8f20/crates/engine/src/commands.rs#L2423)

FilmCraft's Join Through Edits informed the shared editor's atomic multi-cut
operation. Numera requires exact continuation, equal clip attributes and complete
linked-track pairs. It retains the surviving clip's identity and rejects cuts
that would change transition dependencies. [FilmCraft join command](https://github.com/storytold/filmcraft/blob/d643a886650bfbf16f24762274054575aa1e8f20/crates/engine/src/sequence_tools.rs#L338-L373) · [FilmCraft track edit](https://github.com/storytold/filmcraft/blob/d643a886650bfbf16f24762274054575aa1e8f20/crates/edit/src/through.rs#L58-L101)

Make Subsequence follows FilmCraft's range intersection and rebase behavior.
The shared owner copies the selected tracks and complete current link groups with
fresh IDs while retaining source bindings. [FilmCraft sequence extraction](https://github.com/storytold/filmcraft/blob/d643a886650bfbf16f24762274054575aa1e8f20/crates/engine/src/sequence_tools.rs#L393-L487) · [FilmCraft interval trim](https://github.com/storytold/filmcraft/blob/d643a886650bfbf16f24762274054575aa1e8f20/crates/edit/src/through.rs#L131-L154)

Match Frame follows FilmCraft's playhead-to-source navigation on explicitly
selected eligible video clips. The owner resolves the original physical stream
and an observed exact PTS before the shared editor opens its frame. [FilmCraft Match Frame](https://github.com/storytold/filmcraft/blob/d643a886650bfbf16f24762274054575aa1e8f20/crates/engine/src/commands.rs#L2269-L2278)

## Verified donor cases

Rust Anything ran the pinned original definitions against the Rust ports and
compared the case results. Application integration has separate hosted media
and interface checks.

| Recorded behavior | Matching cases | Hosted evidence |
| --- | ---: | --- |
| FFmWiz cut intervals | 526 of 526 | [Gate archive](https://github.com/KiaroSama/Numera-Wiz/actions/runs/46544238524/artifacts/15438626044) |
| FFmWiz folder container profiles | 306 of 306 | [Gate archive](https://github.com/KiaroSama/Numera-Wiz/actions/runs/46542311967/artifacts/15436094209) |
| FFmWiz configured audio selection | 475 of 475 | [Gate and artifacts](https://github.com/KiaroSama/Numera-Wiz/actions/runs/46549040164) |
| FFmWiz sparse audio classification | 469 of 469 | [Gate and artifacts](https://github.com/KiaroSama/Numera-Wiz/actions/runs/46549040117) |
| FFmWiz compatible track addition | 548 of 548 | [Gate and artifacts](https://github.com/KiaroSama/Numera-Wiz/actions/runs/46549040194) |
| FFmWiz chapter timing remapping | 485 of 485 | [Gate archive](https://github.com/KiaroSama/Numera-Wiz/actions/runs/46544238552/artifacts/15438690496) |
| MuxCls text and track selectors | 1,493 of 1,493 | [Gate archive](https://github.com/KiaroSama/Numera-Wiz/actions/runs/46544238674/artifacts/15438311253) |
| MuxCls folder intake accounting | 346 of 346 | [Gate archive](https://github.com/KiaroSama/Numera-Wiz/actions/runs/46542311807/artifacts/15437017152) |
| MuxCls batch result accounting | 367 of 367 | [Gate and artifacts](https://github.com/KiaroSama/Numera-Wiz/actions/runs/46549040020) |

On 2026-11-30 the FFmWiz and MuxCls default branches had advanced to
`b4968cafb3dc` and `1269bd717124`. Both changes concern Gitleaks. Vidonex
remained at the mandate's source commit. FilmCraft and EffectCraft were at
`431d5df1b1d0` and `3e98b2377c86`. Their recent commits concern nightly
startup and CI. The upstream licence and attribution terms for dependencies
are recorded in [third-party notices](../../THIRD-PARTY-NOTICES.md). The
[completion ledger](../development/completion.json) tracks runtime evidence.
