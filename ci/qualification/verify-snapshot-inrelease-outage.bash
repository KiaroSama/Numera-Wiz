#!/usr/bin/env bash
set -euo pipefail

snapshot=$1
stdout=$2
stderr=$3

LC_ALL=C awk -v snapshot="$snapshot" '
  FILENAME == ARGV[1] && pending != "" {
    if ($0 !~ /^  502  Bad Gateway( \[IP: [0-9A-Fa-f:.]+ 443\])?$/) bad = 1
    failures[pending] = $0
    pending = ""
    next
  }
  FILENAME == ARGV[1] {
    if (!read_lists && $1 ~ /^Err:[1-9][0-9]*$/ && $2 == snapshot &&
        $3 ~ /^noble(-updates|-security|-backports)?$/ &&
        $0 == ($1 " " snapshot " " $3 " InRelease")) {
      pending = snapshot "/dists/" $3 "/InRelease"
      if (++number[$1] != 1 || pending in failures) bad = 1
      next
    }
    if (!read_lists && length(failures) == 4 && $0 == "Reading package lists...") {
      read_lists = 1
      next
    }
    bad = 1
    next
  }
  $0 == "E: Some index files failed to download. They have been ignored, or old ones used instead." {
    if (++footer != 1 || errors != 4) bad = 1
    next
  }
  {
    path = $5
    if (footer || !(path in failures) || ++reported[path] != 1 ||
        $0 != ("E: Failed to fetch " path failures[path])) bad = 1
    errors++
  }
  END {
    exit !(!bad && pending == "" && length(failures) == 4 && read_lists == 1 && errors == 4 && footer == 1)
  }
' "$stdout" "$stderr"
