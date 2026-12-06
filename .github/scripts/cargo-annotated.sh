#!/usr/bin/env bash
# Run a cargo command; on failure, re-emit key output lines as
# GitHub workflow annotations so they are visible through the
# check-runs API (full logs may not be reachable everywhere).
set -uo pipefail
log="$(mktemp)"
"$@" 2>&1 | tee "$log"
status=${PIPESTATUS[0]}
if [ "$status" -ne 0 ]; then
  sed -i 's/\x1b\[[0-9;]*m//g' "$log" 2>/dev/null || true
  esc() { printf '%s' "$1" | sed 's/%/%25/g; s/\r/%0D/g'; }
  {
    grep -E "^error(\[|:)" "$log" | head -n 15
    grep -E "^  --> " "$log" | head -n 15
    grep -E "FAILED|failures:$|panicked at" "$log" | head -n 10
    head -n 5 "$log"
  } | while IFS= read -r line; do
    echo "::error title=log::$(esc "$line")"
  done
  exit "$status"
fi
