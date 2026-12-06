# MuxCls text migration validation

This hosted job checks the text and language selector unit against standalone
MuxCls `0cf9596f7510f894babf36595efbc827fbbfaf04`. Each of the seven selected
functions has the same Python syntax tree in the FFmWiz copy at
`661a0d240ee29ca7cda496b635ae8c50e43d916b`. Existing dependency notices preserve
both donors' provenance.

The job runs for relevant pull-request and main-branch changes and can be
started manually. The artifact records the exact Numera Wiz commit, MuxCls
commit, fixture input hashes, generated dependency lock and test evidence.
The original Python checkout, PyO3 module and all build outputs live under the
runner's temporary directory. The application and its four native release
packages have no dependency on this workflow or its Python bindings.

The tool scaffolds the bridge, records the original's behavior, compares the
Rust port, measures it, runs a fixed-seed fuzz comparison and enforces the
Rust Anything gate. CPython 3.15.2 is within the supported versions of pinned
PyO3 0.30.1. Rust Anything 5.1.0 uses its built-in held-out gate only for
JavaScript and TypeScript N-API ports. The independently enforced Python fuzz
report requires fresh matched cases, zero mismatches, zero dropped cases and
zero missing exports.

The four application replay cases concern the original donor's startup,
missing and non-video input, and valid file inspection. They confirm the donor
recording. The text gate qualifies this one Rust unit. The full migration needs
separate zero-fallback acceptance journeys across the supported packages.

[Rust Anything source](https://github.com/erkamyaman/rust-anything/tree/94df3269f8edfecb5d06ea3e77aae28592138d0c)
[PyO3 supported versions](https://github.com/PyO3/pyo3/blob/v0.30.1/pyo3-ffi/build.rs)
[Donor source and evidence](../../docs/research-pack/research_v7/muxcls-source-review.md)
