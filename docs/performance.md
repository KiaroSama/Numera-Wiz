# Performance and measurements

## Packaged Linux x64 CPU export

The same instrumented workload ran once with each authenticated package in a
fresh Ubuntu 24.04 x64 ext4 guest using QEMU TCG, two emulated cores and
3,072 MiB of memory. It exercised startup, media registration, reviewed
submission, export, artifact delivery and independent FFprobe verification.
Both runs used the same input, FFmpeg and FFprobe executable bytes, and
component package lock. The complete component archives differed. Each run
produced the same 3,053-byte video with SHA-256
`d6f014f89a76c1bde57568205ea83e9b451630c07ec0892c56fda770ea8e7ac5`.
[Package run 411c554](https://github.com/KiaroSama/Numera-Wiz/actions/runs/47481056703) ·
[Package run de19c079](https://github.com/KiaroSama/Numera-Wiz/actions/runs/47488522540)

| Observation | `411c554` artifact 15916753301 | `de19c079` artifact 15919249167 |
| --- | ---: | ---: |
| Wall time, seconds | 92.513 | 90.309 |
| Sampled peak RSS, KiB | 299,372 | 299,312 |
| Executable bytes | 315,289,872 | 401,219,264 |
| Owner launches | 3 | 1 |
| First owner attachment, seconds | 22.277 | 26.649 |
| Full CLI identity reads | 8 | 8 |
| Time in full CLI identity reads, seconds | 35.142 | 45.624 |

The earlier owner exited between successful operations and subsequent commands
launched it again. One owner served the corresponding review and save requests
in the later run. The trace ends during the workload. Measuring idle expiry
after the final command requires a separate observation. The wall and sampled
RSS values compare complete builds in a shared emulated environment.

Each independent CLI process and newly launched owner verifies its executable
identity. An authorized stdio bridge retains one verified client for multiple
typed requests under its chosen profile.
[Stdio setup](manuals/MCP.md)

## Native reference targets

| Workload | Target | Measured endpoint |
| --- | --- | --- |
| Idle application and owner | At most 150 MiB | Steady process-tree RSS or Windows working set after initialization settles |
| Ordinary 720p preview | At most 750 MiB | Peak process-tree RSS or Windows working set across application, media and helpers |
| Warm desktop startup | At most 2 seconds | First usable editor frame and ready command service |
| Cached or proxy seek | p95 at most 300 ms | Requested seek to the matching displayed frame |
| Cancellation | Acknowledged within 250 ms | Accepted cancel to acknowledgement, with child closure timed separately |

Record exact package and component hashes, fixture and expected output
identities, OS, CPU, memory, storage, and browser or display configuration.
Record the video driver and device when measuring GPU work. Capture cold
first extraction and warm startup separately. Sample steady idle for at least
60 seconds once initialization and all jobs have settled. Count the entire
owned process tree. Report browser, device memory and scratch usage separately.

Native Linux and Windows reference measurements for these targets remain
pending. They cover longer bins and timelines, cached seek, normal preview,
the two startup states and active cancellation.
[Revision 7 resource and performance requirements](research-pack/Numera-Wiz-Implementation-Mandate-EN.md#repeatable-lightweightperformance-measurements)

## Fast Anything command-catalog optimization (local Windows measurement)

A fresh Fast Anything v3 scan (`my0plwp6-5b1078293b`) measured the full
559-command, 481-effect `numera-wiz` `parity_tests` workload across 7 runs on
Windows x64 (unoptimized test build), followed by `plan --focus
crates/nw-domain/src/commands/catalog.rs` (`strategy: algorithm`).

Replacing linear `O(n)` scans in `descriptor`, `is_registered`, and
`ACTIVE_COMMANDS.contains` with `OnceLock`-cached `HashMap`/`HashSet` lookups
and exposing a zero-clone `active_registry_slice()` for `commands.list`
(`crates/nw-domain/src/commands/catalog.rs`, `crates/nw-service/src/lib.rs`)
reduced the 7-run median wall time from **0.7018101 s** to **0.4769682 s**
(`my0pwdxm-73f7dcba95`, **-32.0%**, **1.47x speedup**).

| Measurement | Session | Runs | Wall time, seconds |
| --- | --- | ---: | ---: |
| Before (linear scans + full descriptor clone) | `my0plwp6-5b1078293b` | 7 | 0.7018101 |
| After (`OnceLock` `HashMap`/`HashSet` + `active_registry_slice`) | `my0pwdxm-73f7dcba95` | 7 | 0.4769682 |
