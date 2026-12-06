# Optional exact-main owner plan intake, sourced by the protected release evidence action.

release_plan_context() {
  local work=$1 actor_id=106400900
  [[ "$GITHUB_ACTIONS" == true && "$GITHUB_EVENT_NAME" == workflow_dispatch &&
     "$GITHUB_WORKFLOW_REF" == "$GITHUB_REPOSITORY/.github/workflows/candidate.yml@refs/heads/main" &&
     "$GITHUB_ACTOR_ID" == "$actor_id" && "$GITHUB_REPOSITORY_OWNER_ID" == "$actor_id" &&
     "$GITHUB_SHA" =~ ^[0-9a-f]{40}$ &&
     "$(git -C "$GITHUB_WORKSPACE" rev-parse HEAD)" == "$GITHUB_SHA" ]] ||
    fail 'Release plan intake belongs to the protected candidate workflow.'
  require_owner_main
  [[ "$work" == "$RUNNER_TEMP/numera-release-assembly" && -d "$work" &&
     "$(realpath -e -- "$work")" == "$work" &&
     "$(stat -c '%a:%u' -- "$work")" == "700:$(id -u)" ]] ||
    fail 'Release plan intake requires private runner staging.'
}

release_plan_candidate() {
  local path=$1
  [[ -f "$path" && ! -L "$path" && "$(stat -c '%a:%u' -- "$path")" == "600:$(id -u)" &&
     "$(stat -c '%s' -- "$path")" -le 16384 ]] ||
    fail 'The authenticated original candidate receipt is missing.'
  jq -ces --arg source "$GITHUB_SHA" '
    select(length == 1) | .[0]
    | select(.source_sha == $source
      and (.run_id | strings | test("^[1-9][0-9]{0,19}$"))
      and (.attempt | numbers | select(. > 0 and . < 10000000000 and floor == .))
      and (.job_id | strings | test("^[1-9][0-9]{0,19}$"))
      and (.manifest.id | strings | test("^[1-9][0-9]{0,19}$"))
      and (.manifest.archive_sha256 | strings | test("^[0-9a-f]{64}$") and . != ("0" * 64)))
    | {run_id, attempt, job_id, manifest}
  ' "$path"
}

release_plan_attempt() {
  local run=$1 attempt=$2 suffix=$3
  gh api "repos/$GITHUB_REPOSITORY/actions/runs/$run$suffix" |
    jq -er --arg run "$run" --argjson attempt "$attempt" --arg source "$GITHUB_SHA" --arg repo "$GITHUB_REPOSITORY" '
      select((.id | tostring) == $run and .run_attempt == $attempt
        and .status == "completed" and .conclusion == "success" and .event == "workflow_dispatch"
        and .path == ".github/workflows/owner-plan-preparation.yml" and .head_branch == "main"
        and .head_sha == $source and .repository.full_name == $repo and .head_repository.full_name == $repo
        and .actor.id == 106400900 and .actor.login == "KiaroSama"
        and .triggering_actor.id == 106400900 and .triggering_actor.login == "KiaroSama")
      | .run_started_at | strings | select(test("^[0-9]{4}-[0-9]{2}-[0-9]{2}T[0-9]{2}:[0-9]{2}:[0-9]{2}Z$"))
    '
}

release_plan_started() {
  local run=$1 attempt=$2 latest snapshot
  [[ "$run" =~ ^[1-9][0-9]{0,19}$ && "$attempt" =~ ^[1-9][0-9]{0,9}$ &&
     "$run" != "$GITHUB_RUN_ID" ]] || fail 'The owner plan workflow run or attempt is invalid.'
  latest=$(release_plan_attempt "$run" "$attempt" "") || return 1
  snapshot=$(release_plan_attempt "$run" "$attempt" "/attempts/$attempt") || return 1
  [[ "$latest" == "$snapshot" ]] || fail 'The completed owner plan run and exact attempt disagree.'
  printf '%s\n' "$snapshot"
}

release_plan_job() {
  local run=$1 attempt=$2 started=$3
  gh api "repos/$GITHUB_REPOSITORY/actions/runs/$run/attempts/$attempt/jobs?per_page=100" |
    jq -ec --arg run "$run" --argjson attempt "$attempt" --arg source "$GITHUB_SHA" --arg started "$started" '
      def time:
        strings | select(test("^[0-9]{4}-[0-9]{2}-[0-9]{2}T[0-9]{2}:[0-9]{2}:[0-9]{2}Z$"));
      def success($job):
        [.jobs[] | select(.name == $job and .status == "completed" and .conclusion == "success"
          and (.id | tostring | test("^[1-9][0-9]{0,19}$"))
          and .head_sha == $source and (.run_id | tostring) == $run and .run_attempt == $attempt
          and (.started_at | time) >= $started and (.completed_at | time) >= .started_at
          and (.labels | index("ubuntu-24.04")))]
        | if length == 1 then .[0] else error("missing successful protected owner plan job") end;
      def step($name):
        [.steps[] | select(.name == $name and .status == "completed" and .conclusion == "success"
          and (.number | numbers | select(. > 0 and floor == .))
          and (.started_at | time) >= $started and (.completed_at | time) >= .started_at)]
        | if length == 1 then .[0] else error("missing successful protected owner plan step") end;
      select(.total_count == 2 and (.jobs | length == 2))
      | success("verify-environment") as $guard | success("prepare")
      | select(.id != $guard.id and .started_at >= $guard.completed_at)
      | step("Prepare and validate owner-plan inputs") as $validate
      | step("Retain readiness without conferring qualification") as $ready
      | step("Retain the complete authenticated owner plan") as $plan
      | select(.started_at <= $validate.started_at and $plan.completed_at <= .completed_at
        and $validate.number < $ready.number and $ready.number < $plan.number
        and $validate.completed_at <= $ready.started_at and $ready.completed_at <= $plan.started_at)
    '
}

release_plan_archive() {
  local run=$1 name=$2 limit=$3 started=$4 window=$5 id
  id=$(select_plan_artifact "$run" "$name" "$limit" "$started" "$window") || return 1
  [[ "$id" =~ ^[1-9][0-9]{0,19}$ ]] || fail 'The owner plan artifact ID is invalid.'
  gh api "repos/$GITHUB_REPOSITORY/actions/artifacts/$id" |
    jq -ec --arg id "$id" --arg name "$name" --arg run "$run" --arg source "$GITHUB_SHA" \
      --argjson window "$window" --argjson limit "$limit" '
        select((.id | tostring) == $id and .name == $name and .expired == false
          and (.size_in_bytes | numbers | select(floor == . and . > 0 and . <= $limit))
          and (.created_at | strings | test("^[0-9]{4}-[0-9]{2}-[0-9]{2}T[0-9]{2}:[0-9]{2}:[0-9]{2}Z$"))
          and .created_at >= $window.started_at and .created_at <= $window.completed_at
          and (.workflow_run.id | tostring) == $run and .workflow_run.head_sha == $source
          and .workflow_run.head_branch == "main")
        | {id:$id, bytes:.size_in_bytes,
           archive_sha256:(.digest | strings | select(test("^sha256:[0-9a-f]{64}$") and . != ("sha256:" + ("0" * 64))) | sub("^sha256:"; ""))}
      '
}

release_plan_selection() {
  local candidate=$1 run=$2 attempt=$3
  local started job job_id readiness_window plan_window readiness plan
  [[ "$(jq -er '.run_id' <<< "$candidate")" != "$run" ]] ||
    fail 'The original candidate and owner plan require distinct runs.'
  started=$(release_plan_started "$run" "$attempt") || return 1
  job=$(release_plan_job "$run" "$attempt" "$started") || return 1
  job_id=$(jq -er '.id | tostring' <<< "$job") || return 1
  readiness_window=$(protected_upload_window "$job" 'Retain readiness without conferring qualification') || return 1
  plan_window=$(protected_upload_window "$job" 'Retain the complete authenticated owner plan') || return 1
  readiness=$(release_plan_archive "$run" "numera-owner-plan-readiness-$attempt" 65536 "$started" "$readiness_window") || return 1
  plan=$(release_plan_archive "$run" "numera-owner-qualification-plan-$attempt" 1048576 "$started" "$plan_window") || return 1
  jq -en --argjson readiness "$readiness" --argjson plan "$plan" --argjson candidate "$candidate" '
    [$readiness.id, $plan.id, $candidate.manifest.id] | unique | length == 3
  ' >/dev/null || return 1
  require_owner_main
  local current
  current=$(release_plan_started "$run" "$attempt") || return 1
  [[ "$current" == "$started" ]] ||
    fail 'The protected owner plan changed during selection.'
  jq -ncS --arg source "$GITHUB_SHA" --arg run "$run" --arg started "$started" --argjson attempt "$attempt" \
    --arg job "$job_id" --argjson readiness "$readiness" --argjson plan "$plan" --argjson candidate "$candidate" '
      {source_sha:$source, run_id:$run, attempt:$attempt, started_at:$started, job_id:$job,
       candidate:$candidate, readiness:$readiness, plan:$plan}
  '
}

select_release_owner_plan() (
  local work=$1 candidate selected output
  release_plan_context "$work"
  candidate=$(release_plan_candidate "$work/trusted-release.json")
  selected=$(release_plan_selection "$candidate" "$OWNER_QUALIFICATION_PLAN_RUN_ID" "$OWNER_QUALIFICATION_PLAN_RUN_ATTEMPT")
  output=$(mktemp "$work/.owner-plan-selection.XXXXXXXX")
  trap 'rm -f -- "$output"' EXIT
  printf '%s\n' "$selected" > "$output"
  ln -T -- "$output" "$work/trusted-owner-qualification-plan.json"
  printf 'release_owner_plan_artifact=%s\nrelease_owner_plan_readiness_artifact=%s\n' \
    "$(jq -er '.plan.id' <<< "$selected")" "$(jq -er '.readiness.id' <<< "$selected")" >> "$GITHUB_OUTPUT"
)

stage_release_plan_archive() (
  local folder=$1 member=$2 output=$3 scratch=$4 limit=$5 archive_limit=$6 expected=$7 expected_bytes=$8
  local archive copy entries actual
  [[ -d "$folder" && ! -L "$folder" ]] || fail 'A raw protected plan archive is missing.'
  shopt -s nullglob dotglob
  entries=("$folder"/*)
  [[ "${#entries[@]}" -eq 1 ]] || fail 'Expected exactly one raw archive in each intake role.'
  archive=${entries[0]}
  [[ -f "$archive" && ! -L "$archive" ]] || fail 'Protected plan intake requires a regular archive.'
  copy="$scratch/$member.zip"
  head -c "$((archive_limit + 1))" -- "$archive" > "$copy"
  actual=$(stat -c '%s' -- "$copy")
  [[ "$actual" -gt 0 && "$actual" -le "$archive_limit" &&
     ( "$expected_bytes" == "" || "$expected_bytes" == "$actual" ) &&
     "$expected" =~ ^[0-9a-f]{64}$ && "$(file_sha256 "$copy")" == "$expected" ]] ||
    fail 'A protected plan archive differs from its authenticated byte count or digest.'
  [[ "$(unzip -Z1 "$copy")" == "$member" ]] ||
    fail 'Protected plan archives must contain exactly one fixed root member.'
  unzip -p "$copy" "$member" | head -c "$((limit + 1))" > "$output"
  [[ -s "$output" && "$(stat -c '%s' -- "$output")" -le "$limit" ]] ||
    fail 'A protected plan archive member exceeds its byte limit.'
)

stage_release_owner_plan() (
  local work=$1 receipt candidate selected run attempt started scratch candidate_sha plan_sha
  local readiness_archive_sha plan_archive_sha readiness_bytes plan_bytes
  release_plan_context "$work"
  candidate=$(release_plan_candidate "$work/trusted-release.json")
  receipt="$work/trusted-owner-qualification-plan.json"
  [[ -f "$receipt" && ! -L "$receipt" && "$(stat -c '%a:%u' -- "$receipt")" == "600:$(id -u)" &&
     "$(stat -c '%s' -- "$receipt")" -le 16384 ]] || fail 'The private owner plan selection receipt is missing.'
  selected=$(jq -cesS --argjson candidate "$candidate" --arg source "$GITHUB_SHA" '
    select(length == 1) | .[0] | select(.candidate == $candidate and .source_sha == $source)
  ' "$receipt")
  run=$(jq -er '.run_id' <<< "$selected")
  attempt=$(jq -er '.attempt' <<< "$selected")
  local current
  current=$(release_plan_selection "$candidate" "$run" "$attempt")
  [[ "$current" == "$selected" ]] ||
    fail 'The validated owner plan selection changed before intake.'
  started=$(jq -er '.started_at' <<< "$selected")
  scratch=$(mktemp -d "$work/.owner-plan-intake.XXXXXXXX")
  trap 'rm -rf -- "$scratch"' EXIT

  readiness_archive_sha=$(jq -er '.readiness.archive_sha256' <<< "$selected")
  plan_archive_sha=$(jq -er '.plan.archive_sha256' <<< "$selected")
  readiness_bytes=$(jq -er '.readiness.bytes' <<< "$selected")
  plan_bytes=$(jq -er '.plan.bytes' <<< "$selected")
  stage_release_plan_archive "$work/manifest-archive" candidate-manifest.json "$scratch/candidate-manifest.json" "$scratch" 1048576 1048576 \
    "$(jq -er '.manifest.archive_sha256' <<< "$candidate")" ""
  stage_release_plan_archive "$work/plan-readiness-archive" owner-plan-readiness.json "$scratch/owner-plan-readiness.json" "$scratch" 16384 65536 \
    "$readiness_archive_sha" "$readiness_bytes"
  stage_release_plan_archive "$work/owner-plan-archive" owner-qualification-plan.json "$scratch/owner-qualification-plan.json" "$scratch" 131072 1048576 \
    "$plan_archive_sha" "$plan_bytes"
  candidate_sha=$(file_sha256 "$scratch/candidate-manifest.json")
  plan_sha=$(file_sha256 "$scratch/owner-qualification-plan.json")
  validate_release_owner_plan "$scratch" "$candidate" "$run" "$attempt" "$candidate_sha" "$plan_sha"
  require_owner_main
  current=$(release_plan_started "$run" "$attempt")
  [[ "$current" == "$started" ]] ||
    fail 'The completed owner plan attempt changed during intake.'
  ln -T -- "$scratch/owner-qualification-plan.json" "$work/owner-qualification-plan.json"
  printf 'release_owner_plan_sha256=%s\n' "$plan_sha" >> "$GITHUB_OUTPUT"
)

validate_release_owner_plan() {
  local scratch=$1 candidate=$2 run=$3 attempt=$4 candidate_sha=$5 plan_sha=$6 mandate
  mandate=$(file_sha256 "$GITHUB_WORKSPACE/docs/research-pack/Numera-Wiz-Implementation-Mandate-EN.md")
  jq -es --arg source "$GITHUB_SHA" --argjson candidate "$candidate" --arg run "$run" --argjson attempt "$attempt" \
    --arg manifest_sha "$candidate_sha" --arg plan_sha "$plan_sha" --arg mandate "$mandate" \
    --slurpfile manifest "$scratch/candidate-manifest.json" --slurpfile plan "$scratch/owner-qualification-plan.json" \
    --slurpfile policy "$GITHUB_WORKSPACE/ci/qualification/owner-gpu-cases.json" '
      def digest: strings | test("^[0-9a-f]{64}$") and . != ("0" * 64);
      def axes: {id, required, suite, platform, surface, backend, scope};
      def single: select(length == 1) | .[0] | objects;
      ($manifest | single) as $origin | ($plan | single) as $plan | ($policy | single) as $policy
      | single | select(
        $origin.schema_version == 1 and $origin.source_sha == $source and $origin.signing == "unsigned"
        and $origin.owner_target.platform == "windows-x64" and ($origin.owner_target.application_sha256 | digest)
        and ($origin.owner_target.profile_sha256 | digest)
        and $policy.schema_version == 1 and $policy.scope == "owner_gpu_product_qualification"
        and $policy.mandate_sha256 == $mandate and ($policy.cases | length == 21)
        and $plan.schema_version == 1 and $plan.scope == $policy.scope and $plan.candidate_sha256 == $manifest_sha
        and ($plan.identities | keys == ["application_sha256","device_policy_sha256","fixture_manifest_sha256",
          "harness_sha256","profile_sha256","settings_sha256"] and all(.[]; digest))
        and $plan.identities.application_sha256 == $origin.owner_target.application_sha256
        and $plan.identities.profile_sha256 == $origin.owner_target.profile_sha256
        and ($plan.cases | type == "array" and all(.[]; .input_sha256 | digest))
        and ($plan.cases | map(axes) | sort_by(.id)) == ($policy.cases | map(axes) | sort_by(.id))
        and .schema_version == 1 and .scope == "owner_gpu_product_qualification_preparation"
        and .release_qualified == false and .source_sha == $source and .candidate_sha256 == $manifest_sha
        and .plan_written == true and .prepared_case_count == 21 and .missing_case_ids == []
        and .plan_sha256 == $plan_sha and .candidate_artifact == $candidate
        and .preparation_workflow == {run_id:$run, attempt:$attempt})
    ' "$scratch/owner-plan-readiness.json" >/dev/null
}
