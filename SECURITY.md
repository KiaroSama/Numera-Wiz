# Security policy

Report security vulnerabilities through GitHub private vulnerability reporting on [KiaroSama/Numera-Wiz](https://github.com/KiaroSama/Numera-Wiz/security) when enabled, or contact the maintainer privately at `Kiaro.Sama.Dev@gmail.com`. Leave exploit details, credentials, local media, and personal paths out of public issues and logs.

## Security model and trust boundaries

- **Local-only HTTP and MCP:** loopback listeners bind to `127.0.0.1` (default port `1578`), validate exact `Host` and `Origin` headers, and require scoped bearer tokens issued to user-only files.
- **Scoped agent authority:** default `agent` profiles permit command discovery only. Media reads, writes, plan submissions, and job actions require explicit owner-configured grants and independent filesystem roots.
- **Protected state:** `--data-dir` requires NTFS (Windows) or ext4 (Linux). Root locks prevent concurrent writers, and `nw-platform::logging` redacts sensitive keys (`bearer`, `token`, `password`, `authorization`, `credential`, `replay_scope`, `idempotency_key`, `headers`, `request`, `response`, `params`, `context`, `error`) to `<redacted>`.
- **Memory and concurrency safety:** the workspace sets `unsafe_code = "deny"` and `clippy::await_holding_lock = "deny"`.
- **Bounded subprocesses:** FFmpeg and ffprobe run as owned child processes with admitted component profiles, finite deadlines, and output verification before publication.

## Scanning and CI gates

- **Secret scanning (`Gitleaks`):** the [Gitleaks workflow](https://github.com/KiaroSama/Numera-Wiz/actions/workflows/gitleaks.yml) runs on every push using the Rust wrapper in [xtask/security-scan](xtask/security-scan). It rejects step-debug logging before bootstrap, builds from a pinned trusted source in fresh private build homes, and invokes Gitleaks `8.30.1`. Outcomes report `CLEAN` or `REVIEWED_PUBLIC_DATA` without publishing secret values, snippets, or raw reports as artifacts.
- **Static analysis and dependency scanning:** contributors and maintainers run `Snyk` (code, dependency, and secret checks) and `Semgrep` during code review and before pushing changes. `CodeQL` runs on GitHub where enabled for the repository.
- **File size and secret hygiene:** source files stay under an 800-line ceiling. Never commit secrets, bearer tokens, signing keys, private emails, or local state directories.

## Verifying downloaded releases

Verify every archive's SHA-256 checksum, detached RSA-3072 signature (`.sig`), Windows Authenticode signature, and GitHub build provenance attestation before running it. Step-by-step commands are in [docs/INSTALL.md#verify-a-release](docs/INSTALL.md#verify-a-release).

## License

Numera Wiz is licensed under [GPL-3.0-or-later](LICENSE).
