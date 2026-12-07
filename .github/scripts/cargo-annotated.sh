#!/usr/bin/env bash
# Run a command (usually cargo); on failure, re-emit key output
# lines as GitHub workflow annotations so they are visible through
# the check-runs API (full logs may not be reachable everywhere).
set -uo pipefail
log="$(mktemp)"
"$@" 2>&1 | tee "$log"
status=${PIPESTATUS[0]}
if [ "$status" -ne 0 ]; then
  sed -i 's/\x1b\[[0-9;]*m//g' "$log" 2>/dev/null || true
  esc() { printf '%s' "$1" | sed 's/%/%25/g; s/\r/%0D/g'; }
  {
    grep -E "^(error(\[|:)|Error)" "$log" | head -n 12
    grep -E "^[[:space:]]*-->" "$log" | head -n 12
    grep -E "FAILED|failures:$|panicked at" "$log" | head -n 6
    grep -E "^(FAILURE|What went wrong|Could not|Execution failed|> Task .*FAILED)" "$log" | head -n 10
    grep -A 3 -E "\.java:[0-9]+: error" "$log" | head -n 60
    tail -n 40 "$log"
  } | while IFS= read -r line; do
    echo "::error title=log::$(esc "$line")"
  done
  exit "$status"
fi
