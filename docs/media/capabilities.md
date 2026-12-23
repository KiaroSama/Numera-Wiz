# Runtime, Build, and Device Capabilities

Numera Wiz tracks capability status truthfully per host, component build, and device. A feature that compiles is never assumed available at runtime until probed against the active FFmpeg binary and hardware.

## Capability states

| State | Meaning |
| --- | --- |
| `unknown` | Not yet probed for the current FFmpeg fingerprint or host device |
| `unavailable` | Absent from the bundled/configured FFmpeg build, OS, or driver stack |
| `exercised` | Successfully executed and verified for the current fingerprint and objective |
| `failed` | Probed or attempted stage returned an error; exact diagnostic preserved |

Capability queries (`doctor`, `gpu.status`, `effects.catalog.list`) return current state without fabricating availability for unprobed hardware.

## NVENC missing-driver detection

Before planning an NVIDIA hardware encode (`h264_nvenc`, `hevc_nvenc`, `av1_nvenc`), the probe checks both:

1. Whether the active FFmpeg binary advertises the encoder.
2. Whether a live hardware probe can initialize the CUDA/NVENC driver without failing on missing `libnvidia-encode` / `nvEncodeAPI` libraries or unsupported driver API versions.

If initialization fails, the encoder reports `unavailable` or `failed` with the redacted error reason, and `auto` policy falls back cleanly to CPU encoding. Strict NVIDIA plans refuse execution instead of silently substituting software encoding.

## FFmpeg 9.1 component fingerprinting

Bundled portable archives include FFmpeg and `ffprobe` `9.1` (`n9.1-56-ge31618adba`, `autobuild-2026-12-23-12-40`) inside `components/`. At startup the engine computes a component fingerprint covering:

- Executable paths and SHA-256 digests (`ffmpeg`, `ffprobe`)
- Build version banner and configured features
- Advertised muxers, demuxers, decoders, encoders, filters, and hardware accelerations

Cached probe snapshots are keyed by this fingerprint so replacing a binary invalidates stale capability records automatically.

## Cache clearing

Maintenance commands clear only the exact Numera Wiz component/probe cache namespace (`A:F14-C` behavior documented in [release-evidence.md](../development/release-evidence.md)). Unrelated user files in adjacent directories are preserved. Clearing caches forces a fresh component probe on the next command without deleting projects, `redb` job history, or published outputs.

## GPU acceleration report schema

`gpu.status` and `gpu.configure` (`crates/nw-domain/src/gpu_accel.rs`) share one typed schema across GUI, Web WASM, `Numera-Wiz-cli`, and MCP:

- **Backends (`GpuBackend`):** `auto`, `cuda`, `vulkan`, `amf`, `qsv`, `vaapi`, `d3d11va`, `cpu_fallback`.
- **Preference order for `auto`:** `cuda` -> `vulkan` -> `amf` -> `qsv` -> `vaapi` -> `d3d11va` -> `cpu_fallback`.
- **Policy controls (`GpuPolicy`):** `mode` (`GpuTuningMode`), `preferred_backend`, `filter_offload`, `zero_copy`, and `extra_hw_frames` (clamped to `4..=64`, default `16`).
- **Benchmark contract (`gpu.benchmark`):** encodes a bounded `lavfi testsrc2` synthetic source (default `60` frames, `30` s timeout per run, `16 KiB` stdout/stderr cap) for `h264`, `hevc`, or `av1`, comparing CPU vs. hardware throughput (`fps`) and recording exact `fallback_reason` values when a backend is skipped.

See [gpu-qualification.md](../gpu-qualification.md) for the hardware qualification protocol and receipt schema.
