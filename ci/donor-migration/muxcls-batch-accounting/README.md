# MuxCls batch report accounting

The original standalone MuxCls and FFmWiz's embedded MuxCls report unchanged
copies, remuxes, no-audio matches, skips, failures and companion outcomes
separately. Their signed media byte delta sums actual changes for successful
media files only.

The adapter invokes both pinned `process_files` implementations. It writes
bounded source files, runs the native Python byte-copy and companion logic,
and substitutes fixture bytes or a failed process result at the FFmpeg
boundary. It introduces an existing destination after output path planning
to exercise the skip branch. A companion fault is injected at the copy
call so the donor's companion accounting handles it. The paired cases
verify the two donors independently.

The Rust Anything comparison covers outcome accounting. It is not a media
codec, cancellation, or actual copy-speed test. Numera Wiz's byte measurements
and failure boundaries come from its authenticated, verified child jobs.
