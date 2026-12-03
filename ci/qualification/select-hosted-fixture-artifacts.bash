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

run=$(jq -er --arg source "$GITHUB_SHA" '
    select(.schema_version == 1 and .source_sha == $source)
    | .rust_ci_run_id | strings | select(test("^[1-9][0-9]{0,19}$"))
' "$manifest")
attempt=$(jq -er '.rust_ci_attempt | numbers | select(. >= 1 and . == floor)' "$manifest")
[[ "$attempt" =~ ^[1-9][0-9]{0,9}$ ]]
run_meta=$(gh api "repos/$GITHUB_REPOSITORY/actions/runs/$run")
jq -e --arg sha "$GITHUB_SHA" --arg repo "$GITHUB_REPOSITORY" --arg run "$run" --arg source "$GITHUB_SHA" --argjson attempt "$attempt" '
    .status == "completed" and .conclusion == "success" and .event == "push"
    and .head_branch == "main" and .head_sha == $sha and .path == ".github/workflows/ci.yml"
    and (.id | tostring) == $run and .run_attempt == $attempt
    and .repository.full_name == $repo and .head_repository.full_name == $repo
' <<< "$run_meta" >/dev/null
started=$(gh api "repos/$GITHUB_REPOSITORY/actions/runs/$run/attempts/$attempt" --jq '.run_started_at')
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

select_fixture() {
    local producer=$1 name=$2 job=$3 limit=${4:-131072} from=${5:-$started} until=${6:-}
    [[ "$job" =~ ^[1-9][0-9]{0,19}$ ]]
    gh api -X GET "repos/$GITHUB_REPOSITORY/actions/runs/$run/artifacts" -f name="$name" -f per_page=100 |
        jq -ec --arg name "$name" --arg start "$from" --arg until "$until" --arg source "$GITHUB_SHA" \
            --arg run "$run" --arg producer "$producer" --arg job "$job" --argjson limit "$limit" '
            [.artifacts[] | select(.name == $name and .expired == false and .created_at >= $start
                and ($until == "" or .created_at <= $until)
                and (.size_in_bytes > 0 and .size_in_bytes <= $limit)
                and (.digest | test("^sha256:[0-9a-f]{64}$"))
                and .workflow_run.head_sha == $source and .workflow_run.head_branch == "main"
                and (.workflow_run.id | tostring) == $run)]
            | if length == 1 then
                {producer: $producer, job_id: $job, artifact_id: (.[0].id | tostring),
                 artifact_sha256: (.[0].digest | sub("^sha256:"; ""))}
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
        engine_job=$(select_job media 'Execute actual media preservation regressions' 'Retain hosted media engine assertions')
        owner_job=$(select_job browser "Boot real shared UI in the runner's Chrome" 'Retain direct owner fixture assertions')
        first=$(select_fixture media-engine numera-hosted-engine-fixtures "$engine_job")
        second=$(select_fixture direct-owner numera-hosted-owner-fixtures "$owner_job")
        first_output=engine_id
        second_output=owner_id
        ;;
    track-lanes)
        browser_job=$(select_job browser "Boot real shared UI in the runner's Chrome" 'Retain Chrome track lane results')
        native_job=$(select_job native-ui 'Exercise the native journey on the packaged executable' 'Retain packaged native track lane results')
        first=$(select_fixture browser-gui numera-track-lanes-browser "$browser_job" 8388608)
        second=$(select_fixture native-gui numera-track-lanes-native "$native_job" 8388608)
        first_output=browser_id
        second_output=native_id
        ;;
    match-frame)
        browser_upload='Retain Chrome Forward Match Frame proof'
        wasm_upload='Save immutable web namespace and provenance'
        browser_job=$(select_job browser "Boot real shared UI in the runner's Chrome" "$browser_upload")
        wasm_job=$(select_job web 'Build same-source shared browser application' "$wasm_upload")
        test "$browser_job" != "$wasm_job"
        browser_window=$(upload_interval "$browser_job" "$browser_upload")
        wasm_window=$(upload_interval "$wasm_job" "$wasm_upload")
        read -r browser_started browser_finished <<< "$browser_window"
        read -r wasm_started wasm_finished <<< "$wasm_window"
        first=$(select_fixture browser-match-frame "numera-browser-forward-match-frame-$attempt" "$browser_job" \
            1048576 "$browser_started" "$browser_finished")
        second=$(select_fixture embedded-web embedded-web "$wasm_job" 8388608 "$wasm_started" "$wasm_finished")
        first_output=browser_id
        second_output=wasm_id
        ;;
    artifact-http)
        upload='Retain actual owner diagnostics'
        job=$(select_job artifact-http \
            'Exercise actual larger-than-memory HTTP publication, cancellation and revocation' "$upload")
        upload_window=$(jq -er --arg job "$job" --arg upload "$upload" --arg start "$started" '
            .jobs[] | select((.id | tostring) == $job and (.labels | index("ubuntu-24.04")))
            | .steps[] | select(.name == $upload and .started_at >= $start and .completed_at >= .started_at)
            | [.started_at, .completed_at] | @tsv
        ' <<< "$jobs")
        read -r upload_started upload_finished <<< "$upload_window"
        [[ "$upload_started" =~ ^[0-9]{4}-[0-9]{2}-[0-9]{2}T && "$upload_finished" =~ ^[0-9]{4}-[0-9]{2}-[0-9]{2}T ]]
        receipt=$(select_fixture artifact-http artifact-http-evidence-linux "$job" 2097152 \
            "$upload_started" "$upload_finished")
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
