# Published artifact transfer

The implemented output artifact is `job-{job_id}` for the current single-output
cleanup job. This is a lookup name, not authority. `artifacts.list` uses the same
bounded, principal/policy-bound inventory snapshot kernel as job summaries.
`artifacts.manifest` and `artifacts.read_chunk` independently require their current
command permission and the producing job's Read action. General export-directory
read grants are not required and are not inferred from the job permission.

Publication retains its original hard-link proof inside the journaled private
job workspace. Recovery retains that proof after acknowledgement as well. Reads
require a successful job, matching committed publication facts, matching owned
workspace and the same physical object at the public and proof paths. A replaced
public file is ARTIFACT_CHANGED, including a replacement with identical content.
A versioned publication byte purpose distinguishes retained proofs from earlier
development journals. Older jobs whose proof was already removed remain unavailable for
byte retrieval; their historical success facts are not rewritten or fabricated.

Every byte transfer first scans the held object, verifies the complete published SHA-256
and length and builds a temporary disk index of 128 KiB block digests. A returned
block must match the index before any of its requested bytes are returned. Reads
also recheck held physical identity, path identity, length/mtime and current job/
command policy. The index is not a substitute for the initial whole-file digest.
This also protects bytes captured during a later in-place change; new data does
not become the old artifact just because its path or length matches.

The initial scan and transfer have a finite 120 second reader deadline. The
256 GiB admitted file ceiling bounds the index to 64 MiB of temporary disk. Two
shared transfer slots bound live indexes to 128 MiB of disk. Reads allocate a
128 KiB block and at most 128 KiB of requested bytes, with one read in flight per
HTTP stream and no whole-file RAM/WASM/base64 accumulation. Cancellation and
normal drop remove the temporary index. Crash-orphan index reconciliation and
complete publication-proof/history retention/GC remain required work. The retained
hard link pins the original inode if the user removes the exported name; this
must be included in that retention accounting. No automatic history eviction is
introduced by this change.

The manifest resource is `numera://artifact/{artifact_id}/manifest` and has
application/json contents, limited to 64 KiB. Its media MIME is separately
application/octet-stream until a qualified media-specific type is established.
No native path or credential appears in the manifest. The same canonical query
backs CLI, shared native/browser Output details and both MCP transports. MCP
advertises resources without subscription/list-change promises. Explicit resource
listing uses authorization-filtered, paginated artifact summaries; resource reads
revalidate current authority and current publication bytes. Two manifest
verifications can run independently of the two byte-transfer slots. The
manifest checks the complete published digest without building a range index.

`artifacts.read_chunk` requires artifact_id, expected_sha256, canonical decimal
string offset and length from 1 through 131072. It returns offset, actual_length,
total_size, sha256, data_base64 and eof. Only a final chunk is short; offset exactly
at EOF returns an empty final chunk. Beyond EOF, overflow, stale digest, unknown
params and unbounded lengths fail. Its full result remains under the ordinary
256 KiB serialized command limit. This is explicit bounded inspection/client-
controlled transfer, not an automatic conversation dump.

When a listener is enabled, `/api/v1/artifacts/{artifact_id}/bytes` uses its existing
bearer-header authentication and current principal. The relative route in a
manifest neither starts a listener nor supplies credentials. It accepts a single
HTTP bytes range (inclusive, open-ended or suffix) and a strong digest ETag in
If-Match. Multiple/repeated ranges, invalid preconditions and query parameters are
rejected. Responses use no-store, nosniff and safe attachment delivery. Every
block is reauthorized before delivery; credential revocation, object/command
revocation, listener draining, timeout and cancellation stop later body frames.
Already delivered bytes cannot be revoked. No redirects or query bearer URLs
are introduced. The existing HTTP 130 second total request bound still applies.

Hosted run [40059650873](https://github.com/KiaroSama/Numera-Wiz/actions/runs/40059650873)
passed cross-platform assertions for physical replacement, mutation, exact
cross-block/final/EOF ranges, bounds, wrong digest, cancellation, capacity,
restart, write-only-export purpose and job revocation. Its real owner fixture
exercised CLI, both MCP versions/transports, manifest resources and authenticated
full/range HTTP bytes from actual produced artifacts. The isolated Linux reader
transferred 268435473 bytes with VmHWM 3556 KiB under a 128 MiB process ceiling.

The actual CI-built Linux headless owner also transferred a valid 268633400-byte
Matroska output, created with pinned FFmpeg and published by a reviewed byte-copy
job. Its complete HTTP response was incrementally hashed; owner VmHWM was 34388
KiB under a selected 128 MiB ceiling. Job Read withdrawal and separate bearer
revocation stopped subsequent body delivery before EOF and denied fresh requests.
Client disconnect removed the temporary index. The protected root/epoch matched
the observed owner PID; no untrusted PID was used as authority. Exact source,
executable, component, plan and artifact identities are retained in
[evidence/artifact-http-ci51.json](evidence/artifact-http-ci51.json). CI retains
protected first-party JSONL diagnostics, never credentials or full media bytes.

This is not complete B7-J03 observation, other-platform, packaged download or
aggregate R20 qualification. Native Save As, browser streamed Save As,
observations, retained snapshot/revision purposes, crash-orphan reconciliation
and complete artifact retention/export management remain required work.
