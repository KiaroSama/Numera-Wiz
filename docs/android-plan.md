# Future Android Architecture Plan

> **Current status:** Planning boundary only. Numera Wiz `v1.1.0` ships **no Android binary, APK, or Android CI build**. Supported `v1.1.0` targets are 64-bit Windows and Linux plus the standalone Web WASM bundle.

## Goal

When Android support is prioritized in a future milestone, reuse the existing pure-Rust domain and service contracts without duplicating media rules, command schemas, or project formats.

## Reusable workspace layers

| Layer | Reuse strategy on Android |
| --- | --- |
| `crates/nw-domain` | Directly reusable (pure Rust, no OS or subprocess I/O): `ACTIVE_COMMANDS`, 481-entry effect catalog, `Rational` time, interchange contracts, schemas, validation |
| `crates/nw-store` | Reusable once storage path and filesystem lock behavior are verified on Android app-private storage |
| `crates/nw-engine` | Contract-reusable (`LoweredEffect`, plan hashing, `streamhash` parsing); subprocess execution must adapt to Android sandboxing |
| `crates/nw-platform` | Needs a dedicated Android adapter for app-private directories, background limits, and safe process/IPC handling |
| `crates/nw-ui` | Can evaluate `egui`/`eframe` touch ergonomics or a thin native Kotlin shell talking to the same owner command protocol |

## Open engineering constraints

1. **FFmpeg execution:** Android restricts arbitrary executable spawning inside app data directories on modern API levels. Packaging FFmpeg requires either NDK-built shared libraries (`jniLibs`) with proper GPL-3.0-or-later compliance or a companion local/remote owner engine.
2. **Hardware acceleration:** Mobile video offload targets `MediaCodec` (`mediacodec` in FFmpeg) and Vulkan rather than desktop `NVENC`/`QSV`/`D3D11VA`.
3. **Thermal and battery budgets:** Long multi-pass encodes, `minterpolate`, and large `nlmeans` buffers must enforce stricter memory and foreground-service limits.
4. **Storage permissions:** Access to user media requires Android Scoped Storage / Storage Access Framework (SAF) document URIs mapped cleanly through path admission.
5. **Surface parity:** Any future Android client must keep command identity and plan verification aligned with Desktop GUI, Web WASM, `Numera-Wiz-cli`, and MCP.

## Entry criteria before starting Android work

- Desktop `v1.0.0` CI, release matrix, and owner GPU qualification closed cleanly.
- Dedicated Spec Kit proposal defining exact minimum Android API level, ABI set (`arm64-v8a`), signing custody, and GPL-3.0-or-later binary/source distribution plan.
- Explicit CI runner plan for building and testing Android artifacts without relying on ad-hoc local builds.
