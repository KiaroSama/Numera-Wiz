#!/usr/bin/env bash
# Stage authenticated preparation bytes and retain only the validator's accepted outputs.
set -euo pipefail
umask 077
export LC_ALL=C
work=$1
[[ $# == 1 && ${GITHUB_ACTIONS:-} == true && ${GITHUB_REPOSITORY:-} == KiaroSama/Numera-Wiz &&
   ${GITHUB_REF:-} == refs/heads/main && ${GITHUB_EVENT_NAME:-} == workflow_dispatch &&
   ${GITHUB_ACTOR_ID:-} == 106400900 && ${GITHUB_REPOSITORY_OWNER_ID:-} == 106400900 &&
   ${GITHUB_ACTOR:-} == KiaroSama && ${GITHUB_TRIGGERING_ACTOR:-} == KiaroSama &&
   ${GITHUB_WORKFLOW_REF:-} == KiaroSama/Numera-Wiz/.github/workflows/owner-plan-preparation.yml@refs/heads/main &&
   $(git rev-parse HEAD) == "${GITHUB_SHA:-}" ]]
[[ "$work" == "$RUNNER_TEMP/numera-owner-plan" && -d "$work" && ! -L "$work" ]]

checked_preparation() {
    python3 -B - "$@" <<'PY'
from hashlib import file_digest, sha256
import json
import os
from pathlib import Path
import re
import stat
import sys
from zipfile import ZipFile

MIB = 1024 * 1024
CASE_FIELDS = ("id", "required", "suite", "platform", "surface", "backend", "scope")
HARNESS_NOTICES = "owner-harness-notices.txt"
HARNESS_NOTICES_LIMIT = 16 * 1024
ROOT_LIMITS = {
    "candidate-manifest.json": MIB,
    "numera-qualify.exe": 32 * MIB,
    "owner-preflight-manifest.json": 16 * 1024,
    "owner-preflight-policy.json": 16 * 1024,
    "owner-qualification-inputs.json": 16 * 1024,
    "portable-package.json": MIB,
}


def require(condition, message):
    if not condition:
        raise ValueError(message)


def unique(pairs):
    result = dict(pairs)
    require(len(pairs) == len(result), "Repeated preparation JSON key")
    return result


def read_document(path, ceiling):
    require(path.is_file() and not path.is_symlink(), "Expected regular preparation JSON")
    with path.open("rb") as stream:
        data = stream.read(ceiling + 1)
    require(0 < len(data) <= ceiling, "Preparation JSON exceeded its byte bound")
    return json.loads(data, object_pairs_hook=unique)


def digest(value):
    require(isinstance(value, str) and re.fullmatch(r"[0-9a-f]{64}", value) and value != "0" * 64,
            "Invalid preparation SHA-256 identity")
    return value


def bounded_copy(source, destination, declared):
    remaining = declared
    with destination.open("xb") as output:
        while remaining:
            data = source.read(min(remaining, 64 * 1024))
            require(bool(data), "Truncated preparation archive member")
            output.write(data)
            remaining -= len(data)
        require(not source.read(1), "Preparation member exceeds its declaration")


def stage_archive(folder, destination, expected, bundle):
    inputs = list(folder.iterdir())
    require(len(inputs) == 1, "Expected one raw archive for each preparation role")
    with os.fdopen(os.open(inputs[0], os.O_RDONLY | os.O_NOFOLLOW | os.O_NONBLOCK), "rb") as raw:
        metadata = os.fstat(raw.fileno())
        require(stat.S_ISREG(metadata.st_mode) and 0 < metadata.st_size <= (32 * MIB if bundle else MIB),
                "Preparation archive type or byte count is outside its bound")
        require(file_digest(raw, "sha256").hexdigest() == digest(expected), "Preparation archive digest differs")
        raw.seek(0)
        with ZipFile(raw) as archive:
            entries = archive.infolist()
            require(1 <= len(entries) <= (128 if bundle else 1), "Unexpected preparation archive entry count")
            names = set()
            files = []
            total = 0
            for entry in entries:
                name = entry.orig_filename
                require(name == entry.filename and name.casefold() not in names and not entry.flag_bits & 1
                        and not entry.external_attr & 0x400, "Invalid or aliased preparation archive member")
                names.add(name.casefold())
                kind = stat.S_IFMT(entry.external_attr >> 16)
                if bundle and name == "fixtures/":
                    require(kind in (0, stat.S_IFDIR) and entry.file_size == 0, "Invalid fixtures directory member")
                    continue
                if bundle:
                    limit = HARNESS_NOTICES_LIMIT if name == HARNESS_NOTICES else ROOT_LIMITS.get(name)
                    if re.fullmatch(r"fixtures/[a-z0-9][a-z0-9_-]{0,79}[.](mkv|json)", name):
                        limit = MIB
                else:
                    limit = MIB if name == "candidate-manifest.json" else None
                require(limit is not None and kind in (0, stat.S_IFREG) and 0 < entry.file_size <= limit,
                        "Invalid preparation archive path, type or member size")
                total += entry.file_size
                files.append(entry)
            required = set(ROOT_LIMITS) | {"fixtures/decode-fixtures.json"} if bundle else {"candidate-manifest.json"}
            require(required <= {entry.filename for entry in files} and total <= (64 * MIB if bundle else MIB),
                    "Missing required preparation bytes or exceeded archive expansion limit")
            destination.mkdir(mode=0o700)
            if bundle:
                (destination / "fixtures").mkdir(mode=0o700)
            for entry in files:
                with archive.open(entry) as source:
                    bounded_copy(source, destination / entry.filename, entry.file_size)


def file_hash(path):
    with path.open("rb") as stream:
        return file_digest(stream, "sha256").hexdigest()


def verify_harness_notices(bundle, manifest):
    notices = bundle / HARNESS_NOTICES
    if "harness_notices_sha256" not in manifest and not notices.exists():
        return
    require(notices.is_file() and not notices.is_symlink(), "Expected regular owner harness notices")
    source = Path("ci/qualification") / HARNESS_NOTICES
    with source.open("r", encoding="utf-8") as text:
        expected = text.read(HARNESS_NOTICES_LIMIT + 1).replace("\n", "\r\n").encode("utf-8")
    require(0 < len(expected) <= HARNESS_NOTICES_LIMIT
            and file_hash(notices) == sha256(expected).hexdigest() == digest(manifest.get("harness_notices_sha256")),
            "Owner harness notices differ from the bound source")


def stage(work, candidate, protected):
    stage_archive(work / "manifest-archive", work / "candidate", candidate["manifest"]["archive_sha256"], False)
    stage_archive(work / "bundle-archive", work / "bundle", protected["bundle"]["archive_sha256"], True)
    manifest = work / "candidate/candidate-manifest.json"
    candidate_hash = file_hash(manifest)
    require(file_hash(work / "bundle/candidate-manifest.json") == candidate_hash,
            "Original candidate manifest and protected bundle differ")
    bundle_manifest = work / "bundle/owner-preflight-manifest.json"
    verify_harness_notices(work / "bundle", read_document(bundle_manifest, 16 * 1024))
    bundle_manifest_hash = file_hash(bundle_manifest)
    original = read_document(manifest, MIB)
    require(original["schema_version"] == 1 and original["source_sha"] == candidate["source_sha"]
            and original["owner_target"]["platform"] == "windows-x64" and original["signing"] == "unsigned",
            "The candidate manifest does not identify the unsigned Windows x64 package")
    prints = (candidate_hash, bundle_manifest_hash, digest(original["owner_target"]["profile_sha256"]))
    print("\n".join(prints))


def accept(work, candidate, protected):
    result = read_document(work / "validator-readiness.json", 16 * 1024)
    inputs = read_document(work / "bundle/owner-qualification-inputs.json", 16 * 1024)
    preparation = inputs["product_plan_preparation"]
    policy = read_document(Path("ci/qualification/owner-gpu-cases.json"), 64 * 1024)
    canonical = {row["id"]: row for row in policy["cases"]}
    prepared = {row["id"]: digest(row["input_sha256"]) for row in preparation["prepared_cases"]}
    missing = sorted(canonical.keys() - prepared.keys())
    candidate_hash = file_hash(work / "candidate/candidate-manifest.json")
    bundle_manifest_hash = file_hash(work / "bundle/owner-preflight-manifest.json")
    require(candidate_hash == digest(os.environ["CANDIDATE_MANIFEST_SHA256"])
            and bundle_manifest_hash == digest(os.environ["PREFLIGHT_BUNDLE_MANIFEST_SHA256"]),
            "Validated candidate or protected bundle bytes differ from the staged input")
    require(len(canonical) == len(policy["cases"]) == 21
            and len(prepared) == len(preparation["prepared_cases"]) and prepared.keys() <= canonical.keys()
            and result["schema_version"] == 1 and result["scope"] == "owner_gpu_product_qualification_preparation"
            and result["candidate_sha256"] == inputs["candidate_sha256"] == candidate_hash
            and type(result["prepared_case_count"]) is int and result["prepared_case_count"] == len(prepared)
            and result["missing_case_ids"] == missing
            and type(result["plan_written"]) is bool and result["plan_written"] == (not missing),
            "Owner-plan validation output disagrees with authenticated preparation")
    plan = work / "owner-qualification-plan.json"
    if result["plan_written"]:
        current = read_document(plan, 128 * 1024)
        expected = {
            "schema_version": 1, "candidate_sha256": candidate_hash, "scope": policy["scope"],
            "identities": preparation["identities"],
            "cases": [
                {field: row[field] for field in CASE_FIELDS} | {"input_sha256": prepared[row["id"]]}
                for row in policy["cases"]
            ],
        }
        require(current == expected, "The complete owner plan differs from the authenticated case and input identities")
        result["plan_sha256"] = file_hash(plan)
    else:
        require(not plan.exists() and not plan.is_symlink(), "An incomplete validation retained an owner plan")
    result["source_sha"] = candidate["source_sha"]
    result["candidate_artifact"] = {key: candidate[key] for key in ("run_id", "attempt", "job_id", "manifest")}
    protected["bundle"]["manifest_sha256"] = bundle_manifest_hash
    result["owner_bundle"] = protected
    result["preparation_workflow"] = {
        "run_id": os.environ["GITHUB_RUN_ID"], "attempt": int(os.environ["GITHUB_RUN_ATTEMPT"]),
    }
    result["release_qualified"] = False
    with (work / "owner-plan-readiness.json").open("x", encoding="utf-8") as output:
        json.dump(result, output, indent=2)
        output.write("\n")
    print("true" if result["plan_written"] else "false")


mode, location = sys.argv[1:]
work = Path(location)
candidate = read_document(work / "trusted-release.json", 16 * 1024)
protected = read_document(work / "trusted-owner-plan-bundle.json", 16 * 1024)
require(candidate["source_sha"] == protected["source_sha"] == os.environ["GITHUB_SHA"]
        and candidate["run_id"] == os.environ["OWNER_PLAN_CANDIDATE_RUN"]
        and protected["run_id"] == os.environ["OWNER_PLAN_BUNDLE_RUN"]
        and str(protected["attempt"]) == os.environ["OWNER_PLAN_BUNDLE_ATTEMPT"]
        and len({candidate["run_id"], protected["run_id"], os.environ["GITHUB_RUN_ID"]}) == 3
        and candidate["manifest"]["id"] not in (protected["bundle"]["id"], protected["contender"]["id"]),
        "Original candidate and protected bundle origins disagree")
{"stage": stage, "accept": accept}[mode](work, candidate, protected)
PY
}

verified=$(checked_preparation stage "$work")
mapfile -t identity <<< "$verified"
test "${#identity[@]}" -eq 3
export CANDIDATE_MANIFEST_SHA256="${identity[0]}"
export PREFLIGHT_BUNDLE_MANIFEST_SHA256="${identity[1]}"
export CANDIDATE_PROFILE_SHA256="${identity[2]}"
CANDIDATE_RUN_ID=$(jq -er '.run_id' "$work/trusted-release.json")
CANDIDATE_MANIFEST_ARTIFACT_ID=$(jq -er '.manifest.id' "$work/trusted-release.json")
export CANDIDATE_RUN_ID CANDIDATE_MANIFEST_ARTIFACT_ID
export BUNDLE_RUN_ID="$OWNER_PLAN_BUNDLE_RUN" BUNDLE_RUN_ATTEMPT="$OWNER_PLAN_BUNDLE_ATTEMPT"

cargo run --locked -p xtask -- prepare-owner-qualification-plan "$work" > "$work/validator-readiness.json"
plan_written=$(checked_preparation accept "$work")
printf 'plan_written=%s\n' "$plan_written" >> "$GITHUB_OUTPUT"
jq -r '"Prepared owner cases: \(.prepared_case_count)/21. Plan available: \(.plan_written). Physical qualification remains pending."' \
    "$work/owner-plan-readiness.json" >> "$GITHUB_STEP_SUMMARY"
