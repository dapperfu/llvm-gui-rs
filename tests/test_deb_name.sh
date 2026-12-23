#!/bin/sh
# Tests for packaging/deb-name.sh in a scratch git repository.
#
# Purpose: Check the clean and dirty names and the failure without git.
# Reference: Req: TP-020, plans/20261223_114633_periscope-egui-lldb-frontend.md
set -eu
here=$(cd "$(dirname "$0")/.." && pwd)
namer="$here/packaging/deb-name.sh"
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT
fail=0

check() { # description expected actual
    if [ "$2" = "$3" ]; then echo "ok   $1"; else echo "FAIL $1: expected '$2', got '$3'"; fail=1; fi
}

repo="$tmp/repo"
git init -q "$repo"
git -C "$repo" -c user.name=t -c user.email=t@t commit -q --allow-empty -m init \
    --date="2026-12-08T10:00:00+05:00"
# Committer date fixed in a non-UTC zone: the name must use UTC.
GIT_COMMITTER_DATE="2026-12-08T23:30:45-02:00" git -C "$repo" -c user.name=t -c user.email=t@t \
    commit -q --amend --allow-empty -m init
commit=$(git -C "$repo" rev-parse HEAD | cut -c1-12)

check "clean tree" "periscope_20261209013045.$commit.deb" "$("$namer" "$repo")"

echo x > "$repo/untracked"
check "untracked file is dirty" "periscope_20261209013045.$commit.+dirty.deb" "$("$namer" "$repo")"
git -C "$repo" add untracked
check "staged file is dirty" "periscope_20261209013045.$commit.+dirty.deb" "$("$namer" "$repo")"

case $commit in *[!0-9a-f]*) check "commit is lowercase hex" yes no ;; *) check "commit is lowercase hex" yes yes ;; esac
check "commit has 12 digits" 12 "${#commit}"

mkdir "$tmp/nogit"
if "$namer" "$tmp/nogit" >/dev/null 2>&1; then
    check "fails without git" failure success
else
    check "fails without git" failure failure
fi

exit $fail
