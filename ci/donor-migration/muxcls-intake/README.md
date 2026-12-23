# MuxCls continued folder intake gate

The gate runs in GitHub Actions for changes to its inputs or the batch planner.
You can also dispatch `muxcls-intake-gate.yml` on the review branch. Its evidence
artifact records the exact Numera Wiz commit, both donor commits, the recorded
cases and the Rust Anything reports.

The adapter drives the original folder processing loops in [standalone MuxCls][muxcls]
and [the FFmWiz edition][ffmwiz] with up to eight probe failures and eight
candidate files per call. Each fixture uses an owned temporary directory and
exercises an unchanged copy, a missing audio match, or a candidate without video.
The recording compares totals, failed and successful candidates, audio skips,
size change and files produced. One mixed case checks that a successful copy
still produces one file when another candidate fails its probe.

The workflow requires enough recorded cases from both donor versions and checks
the Rust port against those recordings and a fixed-seed fuzz run. The gate
covers the donor accounting function. Numera Wiz's persisted batch and replay
behavior are covered by its separate integration tests.

[muxcls]: https://github.com/KiaroSama/MuxCls/blob/0cf9596f7510f894babf36595efbc827fbbfaf04/muxcls/processing.py
[ffmwiz]: https://github.com/KiaroSama/FFmWiz/blob/661a0d240ee29ca7cda496b635ae8c50e43d916b/ffmwiz/muxcleanup/processing.py
