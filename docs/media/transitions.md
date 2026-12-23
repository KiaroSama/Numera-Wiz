# Video and Audio Transitions

Numera Wiz lowers all **91** canonical transition capabilities in `crates/nw-domain/src/effect_catalog/transitions.rs` to FFmpeg `9.1` filter graphs via `crates/nw-engine/src/effect_lowering/transitions.rs` and `audio_effects.rs`.

## Video transitions (`xfade` families)

Every composed video transition targets FFmpeg's `xfade` filter with bounded `duration_sec` (`0.05..=10.0`, default `0.5`) and `offset_sec` (`0.0..=86_400.0`, default `0.0`). Representative mappings:

| Family | Capability prefix / examples | FFmpeg `xfade` modes |
| --- | --- | --- |
| Dissolves | `nw.transition.dissolve.{cross,perceptual,additive,non_additive,alpha_burn,blur,luma}` | `fade`, `dissolve`, `fadeblack`, `hblur`, `fadegrays` |
| Dips | `nw.transition.dip.{black,white,color}` | `fadeblack`, `fadewhite`, `fadefast` |
| Flow | `nw.transition.flow.morph` | `smoothleft` |
| Wipes | `nw.transition.wipe.{linear,barn_doors,blinds,checker,clock,corner_box,gradient,iris,neon,panels,plateau,stretch_edge}` | `wipeleft`, `horzopen`, `hlslice`, `pixelize`, `radial`, `rectcrop`, `distance`, `circleopen`, `diagtr`, `hrslice`, `wipetl`, `squeezeh` |
| Motion | `nw.transition.motion.{slide,band_slide,push,roll,film_roll,split,spring,tween,stretch,whip,zoom_cross,camera_style,cube_style,flip_style}` | `slideleft`, `slideright`, `slideup`, `slidedown`, `vertopen`, `smoothright`, `squeezev`, `smoothup`, `zoomin`, `coverleft`, `revealleft`, `diagtl` |
| Blur | `nw.transition.blur.{angular,aperture,directional,zoom}` | `radial`, `circleclose`, `hblur`, `zoomin` |
| Cards, pages & cells | `nw.transition.cards.{slices,louver,frame_parts}` | `vuslice`, `hlslice`, `rectcrop` |

When an exact donor transition style lacks a 1:1 FFmpeg preset, lowering selects the nearest deterministic `xfade` mode and records the approximation in `LoweredEffect.notes`.

## Audio transitions (`acrossfade` and `fade`)

Audio crossfades lower through `crates/nw-engine/src/effect_lowering/audio_effects.rs` with bounded `duration_sec` (`0.05..=10.0`, default `0.5`):

| Capability ID | Curve | FFmpeg filter |
| --- | --- | --- |
| `nw.audio.transition.equal_power` | Quarter-sine equal power | `acrossfade=d=<d>:c1=qsin:c2=qsin` |
| `nw.audio.transition.linear` | Linear triangle | `acrossfade=d=<d>:c1=tri:c2=tri` |
| `nw.audio.transition.shaped` | Exponential curve | `acrossfade=d=<d>:c1=exp:c2=exp` |

Single-clip fade-ins and fade-outs use FFmpeg `fade` (video) and `afade` (audio) anchored to exact `Rational` timeline boundaries.

## Dip-to-black timeline transitions

Timeline dip-to-black transitions split cleanly into outgoing fade-to-black and incoming fade-from-black segments (or `xfade=transition=fadeblack` where clips overlap). Clip bounds stay pinned to `Rational` frame grids so the midpoint hits black on the expected frame without off-by-one drift.

## Handles, durations, and validation

- Overlapping transitions require sufficient media handles on both incoming and outgoing clips; insufficient handles reject planning with a validation error rather than clamping silently.
- Non-finite (`NaN`, `inf`) or out-of-range durations fail `validate_params` before lowering.
- Matching pixel format, resolution, frame rate, and sample rate are normalized ahead of `xfade` / `acrossfade` so FFmpeg does not fail mid-render on mismatched pads.

## Verification scope

- Unit tests in `crates/nw-engine/src/effect_lowering/tests.rs` verify that all 91 transition entries lower cleanly to single-line, balanced filter expressions with no control characters.
- Real media FFmpeg execution tests for transitions belong in Cloud CI (`ci.yml`) and are tracked separately from local unit tests.
