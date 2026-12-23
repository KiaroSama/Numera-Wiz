# FFmWiz configured audio track selection

At FFmWiz source revision `661a0d240ee29ca7cda496b635ae8c50e43d916b`, `apply_config_audio_options` in `ext11.py` sends `d`, `e`, `de`, and `ed` to `auto_select_audio_tracks` in `ext10.py`. The latter calls `detect_duplicate_audio` from `ext09.py`, which accepts an existing `audio_duplicate_report`, and `duplicate_tracks_to_drop` in `L00_misc.py`. With duplicate evidence, the first original audio ordinal survives in each connected group.

The adapter invokes unmodified definitions of the last selector and group helper and supplies cached detector facts. The GitHub Actions gate compares Python and Rust selector results against the declared input records and a separate seeded fuzz pass. The gate checks the SHA-256 of all four original files and matches the function ASTs in the adapter before collecting the Python results.

The first Numera Wiz integration applies selector mode `d` to packet-copy imports. Native decoded comparison and source timing provide the detector facts. FFmWiz's sparse detector for `e` and `de` still needs its own migration before configured packet-copy imports can use those modes.
