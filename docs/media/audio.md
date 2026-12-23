# Audio Pipeline and Mixing

Numera Wiz routes all audio editing, mixing, loudness matching, ducking, duplicate detection, remixing, and narration through FFmpeg `9.1` subprocesses. Audio DSP always executes on CPU for deterministic floating-point behavior and broad portability.

## Audio mixer DAG

Mixer state and graph lowering live in `crates/nw-domain/src/mandate/audio_captions/` and `crates/nw-engine/src/mandate_media/audio_mix.rs`:

- **Buses and tracks:** Each track feeds its assigned output bus or master bus. Graph pad labels pass `validate_label`, allowing only ASCII alphanumeric characters, `_`, and `-`.
- **Sends:** `SendSpec` defines `target_bus_id`, finite bounded `gain_db`, and `pre_fader` routing. Pre-fader sends tap before track fader gain; post-fader sends follow track automation and mute state.
- **Automation and keyframes:** Volume and pan automation compile to time-bounded FFmpeg expressions derived from exact `Rational` keyframe positions.
- **Filter escaping:** `escape_filter_value` rejects control characters and newlines and escapes `\`, `'`, `:`, `,`, `;`, `[`, and `]` before embedding text or file paths in filter arguments.

## Profiles and ducking (`sidechaincompress`)

Dialogue/music mixes use named audio profiles that wire the dialogue stem as the sidechain key into FFmpeg's `sidechaincompress`:

- Threshold, ratio, attack, release, and makeup gain are validated as finite bounded values before emitting the graph.
- When no dialogue stem is present, ducking is skipped explicitly rather than injecting a silent dummy branch.

## Two-pass linear PCM loudness normalization (`loudnorm`)

Loudness normalization uses FFmpeg's two-pass `loudnorm` workflow over linear PCM intermediates:

1. **Measurement pass:** Runs `loudnorm=print_format=json:I=<target>:TP=<tp>:LRA=<lra>` (default `I=-16:TP=-1.5:LRA=11`) and parses measured integrated loudness, true peak, loudness range, threshold, and offset.
2. **Application pass:** Applies linear mode with the measured parameters when headroom permits, avoiding dynamic pumping artifacts.

Single-pass `loudnorm` is reserved for quick metering (`nw.audio.analysis.loudness_meter`) and preview paths where measurement latency matters more than exact linear gain.

## Edit, retime, and reverse

- **Gain and polarity:** `volume=<dB>dB`, mute (`volume=0`), and polarity inversion (`volume=-1`).
- **Pan and channel matrix:** `pan=stereo|...` for balance, left-to-both, right-to-both, swap stereo, and custom channel routing.
- **Stereo width and spatialization:** `stereotools=slev=<width>`, `earwax` binaural shaping, and `haas` delay panning.
- **Reverse:** `areverse` operates on bounded clip segments to avoid exhausting memory on long sources.
- **Cleanup:** `adeclick`, `deesser`, `bandreject`/`equalizer` (DeHummer), and `afftdn`/`anlmdn` (DeNoise). `nw.audio.cleanup.dereverb` stays explicitly unsupported (see [effects.md](effects.md)).

## Track duplicate comparison (`streamhash`)

Audio-track duplicate checks decode or copy tracks through FFmpeg's `streamhash` muxer and compare SHA-256 digests parsed by `crates/nw-engine/src/streamhash.rs`. Both legacy format v1 and FFmpeg 9.1 format v2 outputs are supported; empty-stream digests and mismatched counts fail closed.

## Music remix (`acrossfade`)

Music remix and loop stitching join trimmed musical segments with `acrossfade` using equal-power (`qsin`), linear (`tri`), or exponential (`exp`) curves and bounded crossfade durations (`0.05..=10.0` seconds).

## Narration (`flite`)

Offline text-to-speech narration lowers through FFmpeg's optional `flite` audio source filter when the active FFmpeg build advertises it. Narration text passes strict control-character rejection and filter-option escaping. If `flite` is absent from the probed component build, the command reports `unavailable` with an explicit diagnostic instead of substituting an undocumented external service.
