#!/usr/bin/env bash
# Run a command (usually cargo or gradle); on failure, re-emit key
# output lines as GitHub workflow annotations so they are visible
# through the check-runs API (which caps annotations to 10 per step).
set -uo pipefail
log="$(mktemp)"
"$@" 2>&1 | tee "$log"
status=${PIPESTATUS[0]}
if [ "$status" -ne 0 ]; then
  sed -i 's/\x1b\[[0-9;]*m//g' "$log" 2>/dev/null || true
  python3 - "$log" <<'PYEOF'
import re, sys
text = open(sys.argv[1], errors="replace").read().splitlines()
items = []
for i, line in enumerate(text):
    if re.match(r"^(error(\[|:)|Error)", line):
        ctx = [line]
        for j in range(i + 1, min(len(text), i + 12)):
            if re.match(r"^\s*(-->|= note:|ld\.lld:|clang)", text[j]):
                ctx.append(text[j].strip())
        items.append(" | ".join(ctx))
    elif re.search(r"\.java:[0-9]+: error", line):
        ctx = [line]
        for j in range(i + 1, min(len(text), i + 4)):
            ctx.append(text[j])
        items.append(" | ".join(ctx))
    elif re.search(r"(panicked at|FAILED|test result: FAILED)", line):
        ctx = [line]
        for j in range(i + 1, min(len(text), i + 4)):
            ctx.append(text[j].strip())
        items.append(" | ".join(ctx))
    elif re.match(r"^(FAILURE|What went wrong|Could not|Execution failed|> Task .*FAILED)", line):
        items.append(line)
if not items:
    items = text[-30:]
# Pack up to 6 items per annotation so 10 annotations cover 60 errors
chunk_size = 6
for k in range(0, min(len(items), 54), chunk_size):
    chunk = " ;; ".join(items[k:k + chunk_size])
    chunk = chunk.replace("%", "%25").replace("\r", "").replace("\n", " ")
    print(f"::error title=log::{chunk}")
PYEOF
  exit "$status"
fi
