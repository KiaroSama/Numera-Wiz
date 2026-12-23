# Timeline and Metadata Interchange

Numera Wiz supports seven interchange formats through shared pure-Rust domain contracts (`crates/nw-domain/src/interchange/`) exposed identically across Desktop GUI, Web WASM, `Numera-Wiz-cli`, and MCP.

## Supported formats

| Format | Commands | Module | Byte / item limits |
| --- | --- | --- | --- |
| CMX 3600 EDL | `interchange.edl.import`, `interchange.edl.export` | `import.rs` | `16 KiB` (`MAX_DOCUMENT_BYTES`), `HH:MM:SS:FF` non-drop timecode |
| OpenTimelineIO (OTIO) | `interchange.otio.import`, `interchange.otio.export` | `otio.rs` | `96 KiB` (`MAX_OTIO_BYTES`), exact integer bound `2^53 - 1` |
| Final Cut Pro 7 XML | `interchange.fcp7.import`, `interchange.fcp7.export` | `fcp7.rs` | `96 KiB` (`MAX_OTIO_BYTES`), XML depth `<= 24`, nodes `<= 4096` |
| Final Cut Pro XML (FCPXML) | `interchange.fcpxml.import`, `interchange.fcpxml.export` | `fcpxml.rs` | `96 KiB` (`MAX_OTIO_BYTES`), XML depth `<= 24`, nodes `<= 4096` |
| AAF | `interchange.aaf.import`, `interchange.aaf.export` | `craft-aaf` / runtime catalog | Bounded project edit limits |
| OMF | `interchange.omf.import`, `interchange.omf.export` | `craft-audio` / runtime catalog | Bounded project edit limits |
| Avid Log Exchange (ALE) | `interchange.ale.export` | `ale.rs` | `96 KiB` (`MAX_BYTES`), max `64` assets (`MAX_ASSETS`) |

Exported filenames for inline downloads (`crates/nw-domain/src/download/inline.rs`) default to `timeline.edl`, `timeline.otio`, `timeline.xml`, `timeline.fcpxml`, `timeline.aaf`, `timeline.omf`, and `media.ale`.

## `craft-libs` crates

The workspace lockfile (`Cargo.lock`) includes seven `craft-*` crates (`0.1.0`) for timeline, audio, XML, compound file, and media primitives:

- `craft-aaf`
- `craft-audio`
- `craft-cfb`
- `craft-media`
- `craft-time`
- `craft-timeline`
- `craft-xml`

First-party domain parsers use `quick-xml = "=0.42.0"` with strict nesting and node caps (`MAX_DEPTH = 24`, `MAX_NODES = 4096` in `crates/nw-domain/src/interchange/xml.rs`) to guard against XML bomb inputs.

## Conversion limits

- **Atomic cut cap:** Cut imports derive `MAX_CUTS = (MAX_CHANGES - 2) / 2` so the entire imported track fits inside one atomic revision alongside track and root counters.
- **Timecode bounds:** EDL import accepts non-drop `HH:MM:SS:FF` with `hours < 24`, `minutes < 60`, `seconds < 60`, and `frames < frames_per_second`. Fractional rates convert to exact `Rational` values.
- **OTIO numeric precision:** Integer frame values and denominators above `(1 << 53) - 1` are rejected to avoid IEEE-754 rounding drift across external Python/JSON consumers.
- **Scope:** Interchange carries cuts, clip placements, reel/source bindings, and supported metadata. Complex vendor-specific effects, simulation state, and unsupported Annex B semantics (see [media/effects.md](media/effects.md)) do not round-trip silently.
- **ALE scope:** `interchange.ale.export` covers metadata exchange for up to 64 assets per document; ALE import is not part of the active command set.

## Import and export workflow

1. **Export:** Run the matching `interchange.<format>.export` command against an existing sequence or project asset list. Inspect or download the bounded payload.
2. **Import:** Supply the target `sequence_id`, `track_id`, `frames_per_second`, document text, and explicit `reels` or `sources` mapping so imported cuts bind to known project assets.
3. **Verify:** Check the returned `expected_revision` update and inspect `sequences.inspect` before rendering or exporting.
