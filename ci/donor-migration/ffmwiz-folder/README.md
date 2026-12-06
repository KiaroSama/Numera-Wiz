# FFmWiz folder container migration validation

This hosted unit compares a per-file output format decision with
`prepare_folder_job_answers` from FFmWiz
`661a0d240ee29ca7cda496b635ae8c50e43d916b`. The original adapter supplies
controlled folder member facts. CI checks the donor file digest and verifies
that the adapter uses the donor's exact syntax tree for this decision.

The original recording covered 306 cases without errors. It includes a mixed
folder, uppercase extensions, non-ASCII names, paths without suffixes, and
fixed format selection. The hosted build and gate exercise the Rust port and
save a separate fixed-seed fuzz comparison. The adapter and PyO3 module run
only in the hosted migration job.

Numera Wiz's native policy admits MP4 and Matroska based on the registered file
suffix and probed container family. A registered folder with other formats needs
an explicit output container. Audio-only folder registration, individual loudness
measurement, and recovered scheduling remain separate F04 work.

[Pinned donor function](https://github.com/KiaroSama/FFmWiz/blob/661a0d240ee29ca7cda496b635ae8c50e43d916b/ffmwiz/support/ext11.py#L83-L153)
