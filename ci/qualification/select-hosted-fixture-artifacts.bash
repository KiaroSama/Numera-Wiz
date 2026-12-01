#!/usr/bin/env bash
# Resolve retained fixture receipts from the exact successful candidate build.
set -euo pipefail
umask 077
export LC_ALL=C

manifest=$1
metadata=$2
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
    local producer=$1 name=$2 job=$3
    [[ "$job" =~ ^[1-9][0-9]{0,19}$ ]]
    gh api -X GET "repos/$GITHUB_REPOSITORY/actions/runs/$run/artifacts" -f name="$name" -f per_page=100 |
        jq -ec --arg name "$name" --arg start "$started" --arg source "$GITHUB_SHA"             --arg run "$run" --arg producer "$producer" --arg job "$job" '
            [.artifacts[] | select(.name == $name and .expired == false and .created_at >= $start
                and (.size_in_bytes > 0 and .size_in_bytes <= 131072)
                and (.digest | test("^sha256:[0-9a-f]{64}$"))
                and .workflow_run.head_sha == $source and .workflow_run.head_branch == "main"
                and (.workflow_run.id | tostring) == $run)]
            | if length == 1 then
                {producer: $producer, job_id: $job, artifact_id: (.[0].id | tostring),
                 artifact_sha256: (.[0].digest | sub("^sha256:"; ""))}
              else error("Missing or ambiguous exact hosted fixture receipt archive") end
        '
}

engine_job=$(select_job media 'Execute actual media preservation regressions' 'Retain hosted media engine assertions')
owner_job=$(select_job browser "Boot real shared UI in the runner's Chrome" 'Retain direct owner fixture assertions')
engine=$(select_fixture media-engine numera-hosted-engine-fixtures "$engine_job")
owner=$(select_fixture direct-owner numera-hosted-owner-fixtures "$owner_job")
engine_id=$(jq -er '.artifact_id' <<< "$engine")
owner_id=$(jq -er '.artifact_id' <<< "$owner")
[[ "$engine_id" =~ ^[1-9][0-9]{0,19}$ && "$owner_id" =~ ^[1-9][0-9]{0,19}$ ]]
test "$engine_id" != "$owner_id"
jq -n --arg source "$GITHUB_SHA" --arg run "$run" --argjson attempt "$attempt" \
    --argjson engine "$engine" --argjson owner "$owner" '
    {schema_version: 1, source_sha: $source, run_id: $run, attempt: $attempt, jobs: [$engine, $owner]}
' > "$metadata"
printf 'rust_ci_run_id=%s\nengine_id=%s\nowner_id=%s\n' "$run" "$engine_id" "$owner_id" >> "$GITHUB_OUTPUT"
