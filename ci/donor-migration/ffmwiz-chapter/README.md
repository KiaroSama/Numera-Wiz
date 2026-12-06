# FFmWiz chapter remapping migration validation

This hosted unit compares the chapter offset function from pinned FFmWiz
`661a0d240ee29ca7cda496b635ae8c50e43d916b`. The donor function is copied byte for
byte into an adapter that exposes paired interval arrays. The job verifies both
the donor file digest and the adapter's unchanged syntax tree before recording.

The original capture returned 188 mapped chapters and 297 empty outcomes,
with zero exceptions. The corpus covers early and later intact chapters,
crossings, removed gaps, zero-length intervals and the donor's floating-point
edge tolerance. Rust Anything independently compares a fixed-seed fuzz sample
and runs its full unit gate on the hosted runner.

An intact chapter after a removed gap moves earlier. The original drops a
chapter spanning a removed range. The Numera Wiz integration clips the original
chapter to the retained ranges, merges its adjacent pieces on the compressed
clock and preserves exact nanosecond timing. Its independent media fixture
submits the transformed document to the existing chapter import workflow and
checks media packet identity and restoration using the original document.

[Pinned remapping function](https://github.com/KiaroSama/FFmWiz/blob/661a0d240ee29ca7cda496b635ae8c50e43d916b/ffmwiz/support/L00_metadata.py#L223-L237)
[Original chapter policy](https://github.com/KiaroSama/FFmWiz/blob/661a0d240ee29ca7cda496b635ae8c50e43d916b/ffmwiz/support/ext05.py#L270-L316)
