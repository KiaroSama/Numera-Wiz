# Contributing

Thanks for helping improve Numera Wiz. First-party code is licensed under [GPL-3.0-or-later](LICENSE); preserve [NOTICE](NOTICE) when adapting or referencing third-party behavior.

## Language and structure rules

- **Pure Rust + FFmpeg:** keep first-party executable logic in Rust (`1.100.1`, edition `2024`, pinned in [rust-toolchain.toml](rust-toolchain.toml)) and media processing in FFmpeg/ffprobe.
- **Permanent four-surface parity:** Desktop GUI, Web WASM, `Numera-Wiz-cli` (dedicated agent CLI), and MCP must stay 100% synchronized. Every feature added, changed, or removed on one surface must ship on all four surfaces in the same change, backed by `ACTIVE_COMMANDS` and `apps/numera-wiz/src/parity_tests.rs`. See [ADR-0001](docs/adr/0001-surface-parity-gui-web-cli-mcp.md).
- **Binary names:** keep `Numera-Wiz` (`Numera-Wiz.exe`) for Desktop GUI + embedded Web WASM + CLI + MCP and `Numera-Wiz-cli` (`Numera-Wiz-cli.exe`) for headless CLI + MCP.
- **800-line ceiling:** keep every source file at or under 800 lines. Split cohesive modules instead of growing oversized files.
- **Safety lints:** respect workspace-wide `unsafe_code = "deny"` and `clippy::await_holding_lock = "deny"`.
- **Logging:** emit UTC RFC 3339 diagnostics to stderr (keeping stdout clean for JSON/MCP) and avoid logging secrets, tokens, or personal paths.
- **Identity:** use `Kiaro.Sama.Dev@gmail.com` for owner commits; never commit private email addresses, credentials, signing keys, local state directories, or donor program sources.

## Local checks before pushing

Run fast targeted checks locally and clean up temporary test artifacts afterward:

```sh
cargo fmt --all --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test -p <changed-crate>
```

Before pushing, run BOTH **`Snyk`** (code, dependency, and secret checks) AND **`Semgrep`**, and resolve every valid finding. Never commit scan output or secrets.

Check retained research hashes, tracked source languages, and `ci/test-inventory.json` with:

```sh
cargo run -p xtask -- verify-research
```

## CI and release gates

- Full test suites, coverage measurement, cross-target builds (`windows-x64`, `windows-arm64`, `linux-x64`, `linux-arm64`), surface parity checks (`parity_tests.rs`), and WASM bundling run in GitHub Actions (`ci.yml` and `gitleaks.yml`).
- Release promotion, signing, and qualification run through explicit `workflow_dispatch` workflows. Do not edit baselines or golden files to hide a failure.
- Keep pull requests focused on one logical change, update matching docs and tests in the same commit, and delete merged feature branches locally and remotely.
- Wait for exact-SHA CI checks and `Gitleaks` secret scanning to pass before merging.

## Documentation style

Write concise, direct English without hype or filler. Keep internal links pointing to real files and anchors, and never claim unverified test results or placeholder coverage figures.
