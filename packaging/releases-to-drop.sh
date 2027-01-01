#!/bin/sh
# Read GitHub release JSON on stdin: [{"tagName":"...","publishedAt":"..."}, ...]
# Print the automation tags of PREFIX beyond the newest KEEP (default 2).
#
# Purpose: Choose which Debian or Windows CI releases to delete after a publish.
# Rationale: Each platform keeps its own two newest releases; hand-made tags are left alone.
# Reference: Req: SSS-073, plans/20261231_202833_github-actions-deb-and-windows-exe.md
# Reference: Req: SRS-020, plans/20261231_202833_github-actions-deb-and-windows-exe.md
set -eu
prefix=${1:-}
keep=${2:-2}
if [ -z "$prefix" ]; then
    echo "releases-to-drop: prefix is required" >&2
    exit 1
fi

python3 -c '
import json, sys
prefix, keep = sys.argv[1], int(sys.argv[2])
rows = json.load(sys.stdin)
matched = [r for r in rows if str(r.get("tagName", "")).startswith(prefix)]
matched.sort(key=lambda r: r.get("publishedAt", ""), reverse=True)
for row in matched[keep:]:
    print(row["tagName"])
' "$prefix" "$keep"
