# Effects Catalog and FFmpeg Lowering

Numera Wiz indexes all **481** canonical donor capabilities from Annex B in `crates/nw-domain/src/effect_catalog/` and lowers every admitted media effect to FFmpeg `9.1` filter chains in `crates/nw-engine/src/effect_lowering/`. No proprietary shader runtime or separate donor DSP engine is embedded.

## Catalog breakdown

| Metric | Count | Notes |
| --- | --- | --- |
| Total canonical capabilities | **481** | Sorted deterministically by `capability_id` with O(1) lookup |
| Admitted (runnable) | **461** | Lowerable to FFmpeg 9.1 or recorded as project parameters |
| Native | **74** | Direct single-filter FFmpeg mapping |
| Composed | **348** | Multi-filter FFmpeg chain |
| Component | **28** | Requires optional bundled/configured FFmpeg filter component |
| Application | **11** | Project-level parameter record; emits no media filter |
| Documented unsupported | **20** | Explicitly refused with `CAPABILITY_UNAVAILABLE` and honest alternative hint |
| GPU-capable | **234** | Video-domain capabilities eligible for hardware offload |

Breakdown by domain:

| Domain | Count | Source module |
| --- | --- | --- |
| `video` | 306 | `video_color_light.rs` (75), `video_blur_key_mask.rs` (61), `video_geometry_warp.rs` (73), `video_generate_other.rs` (97) |
| `transition` | 91 | `transitions.rs` |
| `audio` | 65 | `audio_and_clip.rs` |
| `project_parameter` | 11 | `audio_and_clip.rs` |
| `clip` | 6 | `audio_and_clip.rs` |
| `graphic` | 2 | `audio_and_clip.rs` |

Catalog discovery and planning run through four shared commands across GUI, Web WASM, `Numera-Wiz-cli`, and MCP:

- `effects.catalog.list` (bounded pagination: default 50, max 100 items)
- `effects.catalog.inspect`
- `effects.catalog.plan`
- `effects.catalog.apply`

## Lowering families

| Family | Module (`crates/nw-engine/src/effect_lowering/`) | Example FFmpeg 9.1 targets |
| --- | --- | --- |
| Audio & clip audio | `audio_effects.rs` | `volume`, `pan`, `stereotools`, `haas`, `acrossfade`, `loudnorm`, `afftdn`, `adeclick`, `deesser`, `areverse` |
| Video & audio transitions | `transitions.rs` | `xfade` family (`fade`, `dissolve`, `wipeleft`, `circleopen`, `slideleft`, `zoomin`, `radial`, `pixelize`, etc.) |
| Color & light | `video_color.rs` | `eq`, `colorbalance`, `curves`, `lut3d`, `hue`, `colortemperature`, `levels` |
| Blur, key, matte & mask | `video_blur_key_mask.rs` | `gblur`, `boxblur`, `unsharp`, `hqdn3d`, `nlmeans`, `bilateral`, `chromakey`, `alphamerge`, `maskedmerge` |
| Geometry, warp, VR & time | `video_geometry_warp.rs` | `scale`, `crop`, `pad`, `transpose`, `perspective`, `v360`, `vidstabtransform`, `minterpolate` |
| Generate, stylize & text | `video_stylize_generate.rs` | `drawbox`, `drawtext`, `drawvg`, `gradients`, `noise`, `sobel`, `vignette` |

## Parameter safety and bounds

`validate_params` (`crates/nw-domain/src/effect_catalog/mod.rs`) enforces strict limits before lowering:

- At most **32** parameters per effect invocation (`MAX_PARAMS`).
- Key length between **1** and **64** characters (`MAX_PARAM_KEY_LEN`), restricted to ASCII alphanumeric plus `_`, `.`, and `-`.
- Every value must be finite (`!NaN`, `!inf`) with absolute value at most `1_000_000.0` (`MAX_PARAM_ABS_VALUE`).
- Lowering clamps width and height to `16..=16_384`, strips `\n`, `\r`, and `\0`, and estimates peak working-set memory (`estimated_mem_mib`) to guard against runaway frame buffers.

The Wire Removal capability (`nw.video.restore.wire_remove`) bounds its `delogo` rectangle to the frame interior, leaving one surrounding pixel on every side for interpolation and at least two pixels in each rectangle dimension. Valid interior rectangles are unchanged; the outermost frame pixels cannot be reconstructed by this filter.

## GPU offload vs. CPU fallback

`crates/nw-engine/src/effect_lowering/gpu_routing.rs` routes video filter chains according to the caller's `GpuPolicy`:

- **Audio DSP** always runs on CPU (`gpu_accelerated: false`, explicit reason).
- **Hardware filter backends:** `CUDA` (`scale_cuda`, `pad_cuda`, `transpose_cuda`, `bwdif_cuda`, `yadif_cuda`, `overlay_cuda`, `colorspace_cuda`, `thumbnail_cuda`, `bilateral_cuda`), `Vulkan` (`scale_vulkan`, `gblur_vulkan`, `nlmeans_vulkan`, `overlay_vulkan`, `libplacebo`, etc.), `QSV`, `VAAPI`, and `AMF`/`D3D11VA` OpenCL bridges.
- **Zero-copy mode:** keeps frames resident in VRAM when `policy.zero_copy` is enabled and the filter chain stays on the selected backend.
- **Honest fallback:** if `mode` is `cpu_only`, `filter_offload` is disabled, or no hardware equivalent exists for a filter, the lowered effect keeps the valid CPU chain and records the exact `fallback_reason`.

## Documented unsupported effects (20)

All 20 entries in `DOCUMENTED_UNAVAILABLE_EFFECTS` (`crates/nw-domain/src/projects/effects/documented_unavailable.rs`) are non-runnable (`runnable: false`, `gpu_capable: false`). Planning or applying them returns `CAPABILITY_UNAVAILABLE` with the boundary note below.

| Capability ID | Label | Why unsupported / separate alternative |
| --- | --- | --- |
| `nw.audio.cleanup.dereverb` | DeReverb | Late-reverberation suppression using a delayed spectral model has no admitted FFmpeg route. |
| `nw.video.matte.cryptomatte_select` | Cryptomatte | Requires manifest decoding, raw float-bit object hashes, and ranked coverage. Alternative: `nw.video.matte.apply` with a supplied matte. |
| `nw.video.restore.automatic_shake_deblur` | Camera-Shake Deblur | Requires automatic neighboring-patch alignment. Alternative: `nw.video.restore.psf_deblur` (`deconvolve`) with a known kernel; `blurdetect` identifies blur. |
| `nw.video.deform.puppet_solver` | Puppet | Requires alpha triangulation, pins, and ARAP solving. Alternative: `nw.video.warp.mesh` applies explicit 2D deformed vertices. |
| `nw.video.restore.rolling_shutter_auto` | Rolling Shutter Repair | Requires time-varying row-motion estimation. Alternative: `nw.video.warp.row_transform` accepts supplied row-transform coefficients. |
| `nw.video.matte.object_auto` | Object Matte | Requires promptable MobileSAM/graph-cut segmentation and tracking. Alternative: `nw.video.matte.apply` imports a final matte. |
| `nw.video.matte.rotobrush_auto` | Roto Brush & Refine Edge | Requires stroke-driven graph-cut segmentation and freeze cache. Alternatives: manual vector matte plus refinement, or imported matte. |
| `nw.video.analysis.camera_solve` | 3D Camera Tracker | Requires automatic feature tracking and bundle/camera solve. Separate ops render imported tracks with `drawvg` or apply supplied lens coefficients. |
| `nw.video.simulation.ball_action` | CC Ball Action | Requires depth-sorted 3D projected balls with source-driven twist. Alternative: `nw.video.stylize.ball_mosaic`. |
| `nw.video.simulation.surface_hair` | CC Hair | Requires density-driven strand generation and Kajiya-Kay shading. Alternative: separate vector-stroke drawing. |
| `nw.video.simulation.liquid_blobs` | CC Mr. Mercury | Requires liquid particle physics simulation. Alternative: `nw.video.generate.metaball_template` (analytic keyed blobs). |
| `nw.video.simulation.particles_2d` | CC Particle Systems II | Requires full birth/lifetime/physics particle simulation. Alternative: `nw.video.generate.confetti_template`. |
| `nw.video.simulation.particles_3d` | CC Particle World | Requires 3D producers, forces, camera projection, and depth sorting. Alternative: flat 2D graphic templates. |
| `nw.video.simulation.pixel_fragments` | CC Pixel Polly | Requires seeded 3D force/gravity/spin fragments with occlusion. Alternative: `nw.video.transition.tile_explode`. |
| `nw.video.simulation.pixel_scatter` | CC Scatterize | Requires forward pixel splatting and additive accumulation. Alternative: `nw.video.stylize.scatter` (inverse displacement/block shuffle). |
| `nw.video.simulation.card_dance` | Card Dance | Requires image-driven per-card 3D transforms and scene lighting. Alternative: `nw.video.transition.tile_transform`. |
| `nw.video.simulation.foam` | Foam | Requires stateful bubble repulsion, stickiness, and popping. Alternative: `nw.video.generate.bubbles`. |
| `nw.video.simulation.particle_playground` | Particle Playground | Requires persistent/ephemeral property maps, collisions, and exploders. Alternative: finite vector templates. |
| `nw.video.simulation.shatter` | Shatter | Requires fracture maps, extruded sides, and 3D physics. Alternative: `nw.video.transition.tile_explode`. |
| `nw.video.simulation.wave_solver` | Wave World | Requires stateful PDE height/velocity wave simulation. Alternative: `nw.video.generate.water_texture` (`perlin` or analytic rings). |
