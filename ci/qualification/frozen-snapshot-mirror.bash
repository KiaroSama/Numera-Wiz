#!/usr/bin/env bash
# Preserve or read the exact reviewed Ubuntu snapshot evidence without changing its origin.
set -euo pipefail
umask 077
mode=$1
lock=$2
destination=$3
source_ref=804ec65aba687ee663d56afe8490b1a7f0c910ca
capture_run=44397749268
raw_id=14473290280
report_id=14472234163
raw_bytes=218876324
report_bytes=300787
report_zip_sha=fa17a633b8f3fcbdae87358b70e424060a76e99096316a142517aa8b0cb395b8
raw_zip_sha=$(jq -er --arg source "$source_ref" --argjson run "$capture_run" \
    --argjson raw "$raw_id" --argjson report "$report_id" '
    .source | select(.commit == $source and .run_id == $run
        and .raw_artifact_id == $raw and .report_artifact_id == $report)
    | .raw_archive_sha256 | strings | select(test("^[0-9a-f]{64}$"))
' "$lock")
work=$(mktemp -d "${RUNNER_TEMP:-${TMPDIR:-/tmp}}/numera-frozen-mirror.XXXXXXXX")
trap 'rm -rf -- "$work"' EXIT

retrieve() {
    local label=$1 bytes=$2 id=$3 sha=$4 url
    local command=(curl --disable --fail --silent --show-error --proto '=https'
        --proto-redir '=https' --location --max-redirs 2 --connect-timeout 12 --max-time 180
        --max-filesize "$bytes" --output "$work/$label.zip")
    if [[ "$mode" == mirror ]]; then
        url="$mirror/$label.zip"
        "${command[@]}" -- "$url"
    else
        url="https://api.github.com/repos/KiaroSama/Numera-Wiz/actions/artifacts/$id/zip"
        # curl keeps Authorization on the API host when GitHub redirects the download.
        printf 'header = "Authorization: Bearer %s"\n' "$github_token" |
            "${command[@]}" --config - -- "$url"
    fi
    [[ $(stat -c %s "$work/$label.zip") == "$bytes" ]]
    printf '%s  %s\n' "$sha" "$work/$label.zip" | sha256sum --check --strict --status
}
case "$mode" in
    mirror)
        mirror=${4%/}
        [[ "$mirror" =~ ^https://[a-zA-Z0-9][a-zA-Z0-9.-]*(:443)?(/[a-zA-Z0-9._-]+)*$ ]]
        [[ "$mirror" != *'/../'* && "$mirror" != *'/./'* && "$mirror" != *'/..' && "$mirror" != *'/.' ]]
        ;;
    export)
        [[ $# == 3 ]]
        github_token=$(gh auth token --hostname github.com)
        [[ "$github_token" =~ ^[a-zA-Z0-9_]+$ ]]
        ;;
    *) exit 64 ;;
esac
retrieve linux-toolchain-capture-report "$report_bytes" "$report_id" "$report_zip_sha"
retrieve linux-toolchain-capture-raw "$raw_bytes" "$raw_id" "$raw_zip_sha"
python3 -B - "$work" "$lock" <<'PY'
from hashlib import sha256
import json
from pathlib import Path
import stat
import sys
from zipfile import ZipFile

work, lock_path = map(Path, sys.argv[1:])
lock = json.loads(lock_path.read_bytes())
with ZipFile(work / 'linux-toolchain-capture-report.zip') as archive:
    if len(archive.infolist()) > 64:
        raise ValueError('Unexpected frozen report archive count')
    selected = {}
    for name in ('report.json', 'raw-manifest.json'):
        member, = [entry for entry in archive.infolist() if entry.orig_filename == name]
        if (member.is_dir() or stat.S_IFMT(member.external_attr >> 16) not in (0, stat.S_IFREG)
                or not 0 < member.file_size <= 4 * 1024 * 1024 or member.flag_bits & 1):
            raise ValueError('Unsafe frozen report member')
        with archive.open(member) as stream:
            selected[name] = stream.read(4 * 1024 * 1024 + 1)
        if len(selected[name]) != member.file_size:
            raise ValueError('Frozen report member length differs')
report = json.loads(selected['report.json'])
if (sha256(selected['report.json']).hexdigest() != lock['source']['report_sha256']
        or sha256(selected['raw-manifest.json']).hexdigest() != report['raw_manifest']['sha256']
        or report['source_head'] != lock['source']['commit'] or report['snapshot'] != lock['snapshot']
        or report['base'] != lock['base'] or report['complete_snapshot_lock'] is not True
        or report['unresolved_reasons'] != [] or report['metadata_capture']['complete_snapshot_lock'] is not True
        or report['metadata_capture']['trust']['signer_fingerprints'] != lock['source']['archive_signers']
        or len(report['metadata_capture']['releases']) != 4
        or any(item['signature_verified'] is not True for item in report['metadata_capture']['releases'])
        or len(report['metadata_capture']['indices']) != 16):
    raise ValueError('Frozen report source, digest or verified signer differs')
for name, content in selected.items():
    with (work / name).open('xb') as stream:
        stream.write(content)
PY
if [[ "$mode" == mirror ]]; then
    mkdir -p -- "$destination"
    install -m 0600 -- "$work/report.json" "$work/raw-manifest.json" "$destination/"
else
    mkdir -m 0700 -- "$destination"
    install -m 0600 -- "$work/linux-toolchain-capture-report.zip" "$work/linux-toolchain-capture-raw.zip" "$destination/"
fi
