#!/bin/sh
# Regenerate the StrictDoc HTML in reqs/html from the .sdoc sources.
# Run from anywhere; exits non-zero if StrictDoc reports an error.
set -eu
cd "$(dirname "$0")/../reqs"
rm -rf html _cache
log=$(mktemp)
strictdoc export srs sss irs tp --output-dir . >"$log" 2>&1 || { cat "$log"; rm -f "$log"; exit 1; }
if grep -q '^error' "$log"; then cat "$log"; rm -f "$log"; exit 1; fi
rm -rf _cache "$log"
echo "reqs/html regenerated"
