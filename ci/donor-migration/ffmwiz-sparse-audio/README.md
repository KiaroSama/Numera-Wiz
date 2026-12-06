# FFmWiz sparse audio classification gate

FFmWiz excludes empty and near-empty tracks before comparing duplicate candidates. For configured `e` and `de` selection, it also removes marked sparse tracks before applying its final-survivor fallback. The original `classify_sparse_audio_tracks` and its constants come from FFmWiz revision `661a0d240ee29ca7cda496b635ae8c50e43d916b`. This gate verifies their source hashes and ASTs.

The adapter supplies effective size, duration and rounded bitrate observations to the unchanged donor classifier. The original classifier distinguishes ordinary, empty and near-empty tracks. The cases cover unknown observations, the 4 KiB and 64 KiB boundaries, a qualifying peer's size, ten seconds, 12 kbps, and rounding near a half byte.

The gate compares the classifier on declared observations and separate seeded fuzz cases. It does not collect media facts. Applying this policy to real media still requires the owner to supply authenticated packet sizes and the corresponding qualified duration and bitrate observations.
