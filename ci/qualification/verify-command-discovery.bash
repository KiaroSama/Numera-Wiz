#!/usr/bin/env bash
# Compare only static discovery. Runtime availability carries per-profile authority.
set -euo pipefail
umask 077

root=$1
output=$2
attempt=${NW_DISCOVERY_PRODUCER_ATTEMPT:-$GITHUB_RUN_ATTEMPT}
machine_attempt=${NW_DISCOVERY_MACHINE_ATTEMPT-$attempt}
browser_attempt=${NW_DISCOVERY_BROWSER_ATTEMPT-$attempt}
native_attempt=${NW_DISCOVERY_NATIVE_ATTEMPT-$attempt}
[[ "$NW_SOURCE_SHA" =~ ^[0-9a-f]{40}$ ]]
[[ "$GITHUB_RUN_ID" =~ ^[1-9][0-9]{0,19}$ && "$GITHUB_RUN_ATTEMPT" =~ ^[1-9][0-9]{0,9}$ ]]
for expected in "$machine_attempt" "$browser_attempt" "$native_attempt"; do
  [[ "$expected" =~ ^[1-9][0-9]{0,9}$ ]]
  (( expected <= GITHUB_RUN_ATTEMPT ))
done
test "$(git rev-parse HEAD)" = "$NW_SOURCE_SHA"

machine="$root/numera-discovery-machine-$machine_attempt/mcp-discovery-receipt.json"
browser="$root/numera-discovery-browser-$browser_attempt/commands-discovery.json"
native="$root/numera-discovery-native-$native_attempt/commands-discovery.json"
for receipt in "$machine" "$browser" "$native"; do
  test -f "$receipt" && test ! -L "$receipt"
  bytes=$(stat -c '%s' -- "$receipt")
  test "$bytes" -gt 0 && test "$bytes" -le 16384
done

mkdir -p "$output"
comparison=$(mktemp "$output/.command-discovery.XXXXXX")
trap 'rm -f -- "$comparison"' EXIT
jq -es --arg source "$NW_SOURCE_SHA" --arg run "$GITHUB_RUN_ID" \
    --arg comparison_attempt "$GITHUB_RUN_ATTEMPT" \
    --arg machine_attempt "$machine_attempt" --arg browser_attempt "$browser_attempt" --arg native_attempt "$native_attempt" '
  def hash: type == "string" and test("^[a-f0-9]{64}$") and . != ("0" * 64);
  def axes: {registry_fingerprint, catalog_command_count, static_catalog_sha256, schema_sample_id, schema_sample_sha256};
  def identified($attempt):
    .schema_version == 1 and (.run_id|tostring) == $run and (.attempt|tostring) == $attempt;
  def gui($surface; $attempt):
    identified($attempt) and .identity.source == $source and .identity.surface == $surface
    and .scope == "real_commands_workspace_discovery" and .qualifies_all_operations == false
    and (.authorization.sha256 | hash) and (.catalog_request_id | type == "string" and length > 0)
    and (.schema_request_id | type == "string" and length > 0) and .catalog_request_id != .schema_request_id;
  select(length == 3) | . as [$machine, $browser, $native] |
  select(($machine | identified($machine_attempt) and .source_sha == $source and .scope == "scoped_cli_and_mcp_discovery"
          and .target == "x86_64-unknown-linux-gnu" and .profile == "agent"
          and .qualifies_tool_execution == false and (.authorization_sha256 | hash)
          and (.application_sha256 | hash) and (.schema_sample_id == "projects.inspect"))
         and ($browser | gui("browser-gui"; $browser_attempt) and .identity.profile == "browser"
          and (.identity.wasm.sha256 | hash) and .authorization.policy_revision != "0")
         and ($native | gui("native-gui"; $native_attempt) and .identity.portable == true
          and (.identity.executable.sha256 | hash) and .authorization.policy_revision == "0")) |
  ($machine | axes | .schema_sample_sha256 = $machine.cli.schema_sample_sha256) as $canonical |
  select(($canonical.registry_fingerprint | hash) and ($canonical.static_catalog_sha256 | hash)
     and ($canonical.schema_sample_sha256 | hash)
     and ($canonical.catalog_command_count | type == "number" and isfinite and . > 0 and . == floor)
     and ($browser | axes) == $canonical and ($native | axes) == $canonical
     and $machine.stdio.schema_sample_sha256 == $canonical.schema_sample_sha256
     and $machine.streamable_http.schema_sample_sha256 == $canonical.schema_sample_sha256
     and ($machine.stdio.all_tool_contracts_sha256 | hash)
     and $machine.stdio.all_tool_contracts_sha256 == $machine.streamable_http.all_tool_contracts_sha256
     and ($machine.canonical_tool_inputs.schema_sha256 | hash)
     and $machine.canonical_tool_inputs.command_count == $canonical.catalog_command_count) |
  ($machine_attempt == $browser_attempt and $machine_attempt == $native_attempt) as $one_attempt |
  {schema_version:1, source_sha:$source, run_id:$run,
   attempt:(if $one_attempt then $machine_attempt else $comparison_attempt end), canonical_discovery:$canonical,
   canonical_tool_inputs:$machine.canonical_tool_inputs,
   surfaces:["cli", "stdio-mcp", "http-mcp", "browser-gui", "native-gui"],
   runtime_authorization:{agent:$machine.authorization_sha256, browser:$browser.authorization.sha256, native:$native.authorization.sha256},
   qualifies_all_operations:false}
  + (if $one_attempt then
       {}
     else
       {producer_attempts:{machine:$machine_attempt,browser:$browser_attempt,native:$native_attempt}}
     end)
' "$machine" "$browser" "$native" > "$comparison"
mv -fT -- "$comparison" "$output/command-discovery.json"
