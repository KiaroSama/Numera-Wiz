#!/usr/bin/env bash
# Resolve retained fixture receipts from the exact successful candidate build.
set -euo pipefail
umask 077
export LC_ALL=C

manifest=$1
metadata=$2
scope=${3:-fixtures}
test "$GITHUB_REPOSITORY" = KiaroSama/Numera-Wiz
test "$GITHUB_REF" = refs/heads/main
[[ "$GITHUB_SHA" =~ ^[0-9a-f]{40}$ ]]
test "$(git rev-parse HEAD)" = "$GITHUB_SHA"

if [[ "$scope" == capability-cache ]]; then
    candidate=$(jq -er --arg producer "$CANDIDATE_RUN_ID" '
        select(.scope == "protected_partial_package_intake" and .release_qualified == false
            and .producer.run_id == $producer and .producer.manifest.member_sha256 == .candidate_sha256)
        | .candidate_sha256 | strings | select(test("^[0-9a-f]{64}$") and . != ("0" * 64))
    ' "$manifest")
fi

run=$(jq -er --arg source "$GITHUB_SHA" '
    select(.schema_version == 1 and .source_sha == $source)
    | .rust_ci_run_id | strings | select(test("^[1-9][0-9]{0,19}$"))
' "$manifest")
attempt=$(jq -er '.rust_ci_attempt | numbers | select(. >= 1 and . == floor)' "$manifest")
[[ "$attempt" =~ ^[1-9][0-9]{0,9}$ ]]
run_meta=$(gh api "repos/$GITHUB_REPOSITORY/actions/runs/$run/attempts/$attempt")
started=$(jq -er --arg sha "$GITHUB_SHA" --arg repo "$GITHUB_REPOSITORY" --arg run "$run" --argjson attempt "$attempt" '
    select(.status == "completed" and .conclusion == "success" and .event == "push"
        and .head_branch == "main" and .head_sha == $sha and .path == ".github/workflows/ci.yml"
        and (.id | tostring) == $run and .run_attempt == $attempt
        and .repository.full_name == $repo and .head_repository.full_name == $repo)
    | .run_started_at | strings
' <<< "$run_meta")
[[ "$started" =~ ^[0-9]{4}-[0-9]{2}-[0-9]{2}T ]]
jobs=$(gh api "repos/$GITHUB_REPOSITORY/actions/runs/$run/attempts/$attempt/jobs?per_page=100")

select_job() {
    local job_name=$1 test_step=$2 upload_step=$3
    jq -er --arg name "$job_name" --arg test "$test_step" --arg upload "$upload_step" \
        --arg run "$run" --arg source "$GITHUB_SHA" --argjson attempt "$attempt" '
        [.jobs[] | select(.name == $name and .status == "completed" and .conclusion == "success"
            and (.run_id | tostring) == $run and .run_attempt == $attempt and .head_sha == $source
            and ([.steps[] | select(.name == $test and .status == "completed" and .conclusion == "success")] | length) == 1
            and ([.steps[] | select(.name == $upload and .status == "completed" and .conclusion == "success")] | length) == 1)]
        | if length == 1 then .[0].id | tostring else error("Missing successful fixture job or assertion step") end
    ' <<< "$jobs"
}

fixture_archive_name() {
    local name=$1
    if [[ "$attempt" == 1 ]]; then
        printf '%s' "$name"
    else
        printf '%s-%s' "$name" "$attempt"
    fi
}

select_fixture() {
    local producer=$1 name=$2 job=$3 upload=$4 limit=${5:-131072}
    local window from until
    [[ "$job" =~ ^[1-9][0-9]{0,19}$ ]]
    window=$(upload_interval "$job" "$upload")
    read -r from until <<< "$window"
    gh api -X GET "repos/$GITHUB_REPOSITORY/actions/runs/$run/artifacts" -f name="$name" -f per_page=100 |
        jq -ec --arg name "$name" --arg start "$from" --arg until "$until" --arg source "$GITHUB_SHA" \
            --arg run "$run" --arg producer "$producer" --arg job "$job" --argjson limit "$limit" '
            [.artifacts[] | select(.name == $name and .created_at >= $start
                and .created_at <= $until
                and (.size_in_bytes > 0 and .size_in_bytes <= $limit)
                and (.digest | test("^sha256:[0-9a-f]{64}$"))
                and .workflow_run.head_sha == $source and .workflow_run.head_branch == "main"
                and (.workflow_run.id | tostring) == $run)]
            | map(select(.expired == false)) as $retained
            | if ($retained | length) == 1 then
                {producer: $producer, job_id: $job, artifact_id: ($retained[0].id | tostring),
                 artifact_sha256: ($retained[0].digest | sub("^sha256:"; ""))}
              elif ($retained | length) == 0 and any(.[]; .expired == true) then
                error("The exact hosted fixture archive \($name) expired. Assemble a fresh candidate from a complete successful main CI attempt with retained artifacts.")
              else error("Missing or ambiguous exact hosted fixture receipt archive") end
        '
}

upload_interval() {
    local job=$1 upload=$2
    jq -er --arg job "$job" --arg upload "$upload" --arg start "$started" '
        [.jobs[] | select((.id | tostring) == $job and (.labels | index("ubuntu-24.04")))
            | .steps[] | select(.name == $upload and .started_at >= $start and .completed_at >= .started_at)
            | [.started_at, .completed_at]
            | select(all(.[]; test("^[0-9]{4}-[0-9]{2}-[0-9]{2}T")))]
        | if length == 1 then .[0] | @tsv else error("Missing or ambiguous fixture upload interval") end
    ' <<< "$jobs"
}

case "$scope" in
    fixtures)
        engine_upload='Retain hosted media engine assertions'
        owner_upload='Retain direct owner fixture assertions'
        engine_job=$(select_job media 'Execute actual media preservation regressions' "$engine_upload")
        owner_job=$(select_job browser "Boot real shared UI in the runner's Chrome" "$owner_upload")
        first=$(select_fixture media-engine "$(fixture_archive_name numera-hosted-engine-fixtures)" "$engine_job" "$engine_upload")
        second=$(select_fixture direct-owner "$(fixture_archive_name numera-hosted-owner-fixtures)" "$owner_job" "$owner_upload")
        first_output=engine_id
        second_output=owner_id
        ;;
    track-lanes)
        browser_upload='Retain Chrome track lane results'
        native_upload='Retain packaged native track lane results'
        browser_job=$(select_job browser "Boot real shared UI in the runner's Chrome" "$browser_upload")
        native_job=$(select_job native-ui 'Exercise the native journey on the packaged executable' "$native_upload")
        first=$(select_fixture browser-gui "$(fixture_archive_name numera-track-lanes-browser)" "$browser_job" "$browser_upload" 8388608)
        second=$(select_fixture native-gui "$(fixture_archive_name numera-track-lanes-native)" "$native_job" "$native_upload" 8388608)
        first_output=browser_id
        second_output=native_id
        ;;
    annex-c-subsequence)
        machine_test='Exercise actual typed CLI and official SDK transport media parity'
        machine_upload='Retain actual owner diagnostics'
        browser_test="Boot real shared UI in the runner's Chrome"
        browser_upload='Retain actual browser evidence'
        native_test='Exercise the native journey on the packaged executable'
        native_upload='Retain packaged native window and execution evidence'
        wasm_test='Build same-source shared browser application'
        wasm_upload='Save immutable web namespace and provenance'
        machine_job=$(select_job owner-transports "$machine_test" "$machine_upload")
        browser_job=$(select_job browser "$browser_test" "$browser_upload")
        native_job=$(select_job native-ui "$native_test" "$native_upload")
        wasm_job=$(select_job web "$wasm_test" "$wasm_upload")
        utc_second='^[0-9]{4}-[0-9]{2}-[0-9]{2}T[0-9]{2}:[0-9]{2}:[0-9]{2}Z$'
        for role in machine browser native wasm; do
            job_var="${role}_job"
            test_var="${role}_test"
            upload_var="${role}_upload"
            test_span=$(upload_interval "${!job_var}" "${!test_var}") || exit 1
            upload_span=$(upload_interval "${!job_var}" "${!upload_var}") || exit 1
            IFS=$'\t' read -r test_start test_end <<< "$test_span"
            IFS=$'\t' read -r upload_start upload_end <<< "$upload_span"
            for timestamp in "$test_start" "$test_end" "$upload_start" "$upload_end"; do
                [[ "$timestamp" =~ $utc_second ]]
                canonical=$(date -u --date "$timestamp" +%Y-%m-%dT%H:%M:%SZ 2>/dev/null) || exit 1
                [[ "$timestamp" == "$canonical" ]]
            done
            [[ "$test_end" < "$upload_start" || "$test_end" == "$upload_start" ]]
        done
        machine=$(select_fixture machine "$(fixture_archive_name owner-media-evidence-linux)" \
            "$machine_job" "$machine_upload" 2097152)
        browser=$(select_fixture browser "$(fixture_archive_name browser-boot-evidence-linux-chrome)" \
            "$browser_job" "$browser_upload" 25165824)
        native=$(select_fixture native "$(fixture_archive_name native-portable-ui-evidence-linux-x64)" \
            "$native_job" "$native_upload" 25165824)
        wasm=$(select_fixture wasm "$(fixture_archive_name embedded-web)" \
            "$wasm_job" "$wasm_upload" 8388608)
        receipts=$(jq -cen --argjson machine "$machine" --argjson browser "$browser" \
            --argjson native "$native" --argjson wasm "$wasm" '
            [$machine, $browser, $native, $wasm]
            | select((map(.job_id) | unique | length) == 4
                and (map(.artifact_id) | unique | length) == 4)
        ')
        jq -en --arg source "$GITHUB_SHA" --arg run "$run" --argjson attempt "$attempt" \
            --argjson jobs "$receipts" '
            {schema_version: 1, source_sha: $source, run_id: $run, attempt: $attempt, jobs: $jobs}
        ' > "$metadata"
        printf 'rust_ci_run_id=%s\n' "$run" >> "$GITHUB_OUTPUT"
        jq -r '.[] | "\(.producer)_id=\(.artifact_id)"' <<< "$receipts" >> "$GITHUB_OUTPUT"
        exit 0
        ;;
    match-frame)
        browser_upload='Retain Chrome Forward Match Frame proof'
        wasm_upload='Save immutable web namespace and provenance'
        browser_job=$(select_job browser "Boot real shared UI in the runner's Chrome" "$browser_upload")
        wasm_job=$(select_job web 'Build same-source shared browser application' "$wasm_upload")
        test "$browser_job" != "$wasm_job"
        first=$(select_fixture browser-match-frame "numera-browser-forward-match-frame-$attempt" \
            "$browser_job" "$browser_upload" 1048576)
        second=$(select_fixture embedded-web "$(fixture_archive_name embedded-web)" "$wasm_job" "$wasm_upload" 8388608)
        first_output=browser_id
        second_output=wasm_id
        ;;
    capability-cache)
        tested='Exercise actual typed CLI and official SDK transport media parity'
        upload='Retain actual owner diagnostics'
        job=$(select_job owner-transports "$tested" "$upload")
        read -r _ test_end <<< "$(upload_interval "$job" "$tested")"
        read -r upload_start _ <<< "$(upload_interval "$job" "$upload")"
        [[ -n "$test_end" && -n "$upload_start" && ( "$test_end" < "$upload_start" || "$test_end" == "$upload_start" ) ]]
        receipt=$(select_fixture owner-capability-cache "$(fixture_archive_name owner-media-evidence-linux)" "$job" "$upload" 2097152)
        artifact=$(jq -er '.artifact_id | select(test("^[1-9][0-9]{0,19}$"))' <<< "$receipt")
        jq -n --arg source "$GITHUB_SHA" --arg candidate "$candidate" --arg run "$run" --argjson attempt "$attempt" \
            --arg tested "$tested" --arg upload "$upload" --argjson receipt "$receipt" '
            {schema_version:1, source_sha:$source, candidate_sha256:$candidate, run_id:$run, attempt:$attempt,
             producer:($receipt + {assertion_step:$tested, upload_step:$upload})}
        ' > "$metadata"
        printf 'rust_ci_run_id=%s\ncapability_cache_id=%s\n' "$run" "$artifact" >> "$GITHUB_OUTPUT"
        exit 0
        ;;
    command-discovery)
        machine_upload='Retain the Linux x64 CLI and MCP command discovery receipt'
        browser_upload='Retain the paired Chrome Commands workspace receipt'
        native_upload='Retain the packaged Linux Commands workspace receipt'
        comparison_upload='Retain the exact-head workflow inventory'
        machine_job=$(select_job 'checks (ubuntu-24.04)' 'Compile and run ordinary regressions' "$machine_upload")
        browser_job=$(select_job browser "Boot real shared UI in the runner's Chrome" "$browser_upload")
        native_job=$(select_job native-ui 'Exercise the native journey on the packaged executable' "$native_upload")
        comparison_job=$(select_job artifact-http 'Compare live command discovery across five surfaces' "$comparison_upload")
        machine=$(select_fixture machine "numera-discovery-machine-$attempt" "$machine_job" "$machine_upload" 65536)
        browser=$(select_fixture browser "numera-discovery-browser-$attempt" "$browser_job" "$browser_upload" 65536)
        native=$(select_fixture native "numera-discovery-native-$attempt" "$native_job" "$native_upload" 65536)
        comparison=$(select_fixture comparison "exact-head-workflow-evidence-$attempt" "$comparison_job" "$comparison_upload" 65536)
        artifact=$(jq -er '.artifact_id | select(test("^[1-9][0-9]{0,19}$"))' <<< "$comparison")
        jq -en --arg source "$GITHUB_SHA" --arg run "$run" --argjson attempt "$attempt" \
            --argjson machine "$machine" --argjson browser "$browser" --argjson native "$native" \
            --argjson comparison "$comparison" '
            [$machine, $browser, $native, $comparison] as $jobs
            | select(($jobs | map(.artifact_id) | unique | length) == 4
                and ($jobs | map(.job_id) | unique | length) == 4)
            | {schema_version: 1, source_sha: $source, run_id: $run, attempt: $attempt, jobs: $jobs}
        ' > "$metadata"
        printf 'rust_ci_run_id=%s\ndiscovery_id=%s\n' "$run" "$artifact" >> "$GITHUB_OUTPUT"
        exit 0
        ;;
    artifact-http)
        upload='Retain actual owner diagnostics'
        job=$(select_job artifact-http \
            'Exercise actual larger-than-memory HTTP publication, cancellation and revocation' "$upload")
        receipt=$(select_fixture artifact-http "artifact-http-evidence-linux-$attempt" "$job" "$upload" 2097152)
        artifact=$(jq -er '.artifact_id | select(test("^[1-9][0-9]{0,19}$"))' <<< "$receipt")
        jq -n --arg source "$GITHUB_SHA" --arg run "$run" --argjson attempt "$attempt" \
            --argjson receipt "$receipt" '
            {schema_version: 1, source_sha: $source, run_id: $run, attempt: $attempt, jobs: [$receipt]}
        ' > "$metadata"
        printf 'rust_ci_run_id=%s\nartifact_http_id=%s\n' "$run" "$artifact" >> "$GITHUB_OUTPUT"
        exit 0
        ;;
    *) exit 1 ;;
esac
first_id=$(jq -er '.artifact_id' <<< "$first")
second_id=$(jq -er '.artifact_id' <<< "$second")
[[ "$first_id" =~ ^[1-9][0-9]{0,19}$ && "$second_id" =~ ^[1-9][0-9]{0,19}$ ]]
test "$first_id" != "$second_id"
jq -n --arg source "$GITHUB_SHA" --arg run "$run" --argjson attempt "$attempt" \
    --argjson first "$first" --argjson second "$second" '
    {schema_version: 1, source_sha: $source, run_id: $run, attempt: $attempt, jobs: [$first, $second]}
' > "$metadata"
printf 'rust_ci_run_id=%s\n%s=%s\n%s=%s\n' \
    "$run" "$first_output" "$first_id" "$second_output" "$second_id" >> "$GITHUB_OUTPUT"
