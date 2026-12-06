#!/usr/bin/env bash
# Run a cargo command; on failure, re-emit the error lines as GitHub
# workflow annotations so they are visible through the check-runs API
# (full logs may not be reachable from every environment).
set -uo pipefail
log="$(mktemp)"
"$@" 2>&1 | tee "$log"
status=${PIPESTATUS[0]}
if [ "$status" -ne 0 ]; then
  esc() { printf '%s' "$1" | sed 's/%/%25/g; s/\r/%0D/g'; }
  {
    grep -E "^(error|warning: unused)" "$log" | head -n 20
    grep -E "FAILED|failures:$|panicked at" "$log" | head -n 20
  } | while IFS= read -r line; do
    echo "::error title=cargo::$(esc "$line")"
  done
  exit "$status"
fi
