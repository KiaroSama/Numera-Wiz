# Maintenance Guide

This guide covers routine upgrades, FFmpeg refreshes, `redb` store migrations, cache cleanup, and repository hygiene for Numera Wiz.

## Dependency updates

- Review crates in small coherent batches and update `Cargo.lock` explicitly.
- Keep pinned versions (`redb = "=5.0.1"`, `rmcp = "=3.11.0"`, `eframe = "=0.38.1"`, `quick-xml = "=0.42.0"`) synchronized with their protocol and persistence tests.
- Major upgrades to `redb`, `rmcp`, `axum`, or `eframe` require reviewing breaking changes and running the full Cloud CI suite plus `Snyk` SCA and `Semgrep` scans before merging.
- Keep `rust-toolchain.toml` pinned to one active toolchain (`1.100.1`).

## FFmpeg upgrade checklist

Whenever updating the pinned FFmpeg bundle in `.github/workflows/release.yml`:

1. Update all four platform archive URLs (`windows-x64`, `windows-arm64`, `linux-x64`, `linux-arm64`) and their exact SHA-256 checksums together.
2. Keep the build GPL-compatible with `LICENSE` (GPL-3.0-or-later).
3. Verify `crates/nw-engine/src/streamhash.rs` parses the new build's `streamhash` output (v1 and v2 headers, non-empty SHA-256 digests).
4. Verify SVT-AV1 and lossless `FFV1` (`+bitexact`) encoder flags, options, and reproducible tag output.
5. Check `Skip Samples` side-data handling for Opus/AAC trim and duration verification.
6. Re-probe hardware acceleration filters (`*_cuda`, `*_vulkan`, `*_qsv`, `*_vaapi`, `*_opencl`, `libplacebo`) and confirm missing-driver detection still reports `unavailable` cleanly.
7. Confirm all 461 runnable entries in `crates/nw-domain/src/effect_catalog/` lower to valid filter names accepted by the new FFmpeg build.
8. Update [media/ffmpeg-plans.md](media/ffmpeg-plans.md), [media/capabilities.md](media/capabilities.md), and [release.md](release.md).
9. Re-run `R17` owner RTX 4070 Ti qualification before marking hardware claims passed on the new build.

## `redb` generation migration and restore

1. Before changing table layouts in `crates/nw-store`, add a new generation handler in `crates/nw-store/src/migrations.rs` and `generations.rs`.
2. Verify prior-generation databases open cleanly, migrate atomically inside one write transaction, and keep unrecognized metadata intact.
3. Confirm atomic mandate JSON files (`mandate-app-state.json`, `mandate-audio-state.json`, `mandate-visual-state.json`) remain compatible or migrate cleanly via temp-file swap.
4. Test restore and rollback paths (`crates/nw-store/src/restorations.rs`) so damaged or rejected upgrades can recover without losing user projects.

## Cache pruning

- Application-side cache clearing removes only the Numera Wiz component probe cache namespace; unrelated files in sibling directories stay untouched.
- During local development, prefer targeted cleanup (`cargo clean -p <pkg> --dry-run` before removing) rather than wiping shared package registries or compiler caches.
- Delete temporary staging outputs after verifying test runs.

## Branch and artifact hygiene

- Merge completed work to `main` and immediately delete merged side/feature/fix branches both locally (`git branch -d <branch>`) and remotely (`git push origin --delete <branch>`).
- Never commit secrets, `.ai/`, `graphify-out/`, `/bin/`, or `.cargo/`.
- Keep `Gitleaks` green on every push and verify `Semgrep` + `Snyk` report zero unfixed valid findings before pushing.
- Check live README badges (`CI`, `coverage`, `Gitleaks`) after release or CI workflow changes.
