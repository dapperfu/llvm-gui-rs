#!/bin/sh
# Tests for packaging/releases-to-drop.sh.
#
# Purpose: Keep the newest two automation releases of one prefix and leave other tags alone.
# Reference: Req: SSS-073, plans/20261231_202833_github-actions-deb-and-windows-exe.md
set -eu
here=$(cd "$(dirname "$0")/.." && pwd)
drop="$here/packaging/releases-to-drop.sh"
fail=0

json='[
  {"tagName":"ci-deb-20261231-aaaaaaaaaaaa","publishedAt":"2026-12-31T10:00:00Z"},
  {"tagName":"ci-deb-20261230-bbbbbbbbbbbb","publishedAt":"2026-12-30T10:00:00Z"},
  {"tagName":"ci-deb-20261229-cccccccccccc","publishedAt":"2026-12-29T10:00:00Z"},
  {"tagName":"ci-win-20261231-aaaaaaaaaaaa","publishedAt":"2026-12-31T11:00:00Z"},
  {"tagName":"v1.0.0","publishedAt":"2026-12-28T10:00:00Z"}
]'

got=$(printf '%s' "$json" | "$drop" ci-deb- 2)
expect='ci-deb-20261229-cccccccccccc'
if [ "$got" = "$expect" ]; then echo "ok   drops the third Debian release"; else echo "FAIL debian drop: '$got'"; fail=1; fi

got=$(printf '%s' "$json" | "$drop" ci-win- 2)
if [ -z "$got" ]; then echo "ok   one Windows release is kept"; else echo "FAIL windows drop: '$got'"; fail=1; fi

got=$(printf '%s' "$json" | "$drop" ci-deb- 2 | grep -c v1.0.0 || true)
if [ "$got" = 0 ]; then echo "ok   hand-made tag is kept"; else echo "FAIL hand-made tag listed"; fail=1; fi

exit $fail
