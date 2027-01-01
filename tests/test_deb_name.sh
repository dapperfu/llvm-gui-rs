#!/bin/sh
# Tests for packaging/pkg-name.sh in a scratch git repository.
#
# Purpose: Check the packaging-rule filenames for .deb and .exe, tag selection, and the failure without git.
# Reference: Req: TP-020, plans/20261231_202833_github-actions-deb-and-windows-exe.md
# Reference: Req: SSS-071, plans/20261231_202833_github-actions-deb-and-windows-exe.md
set -eu
here=$(cd "$(dirname "$0")/.." && pwd)
namer="$here/packaging/pkg-name.sh"
deb_namer="$here/packaging/deb-name.sh"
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

check "untagged clean deb" "periscope~git20261209.$commit.deb" "$("$namer" deb "$repo")"
check "untagged clean exe" "periscope~git20261209.$commit.exe" "$("$namer" exe "$repo")"
check "deb wrapper matches" "periscope~git20261209.$commit.deb" "$("$deb_namer" "$repo")"
check "same stem" "periscope~git20261209.$commit" "$("$namer" deb "$repo" | sed 's/\.deb$//')"
check "exe stem matches deb" "$("$namer" deb "$repo" | sed 's/\.deb$//')" "$("$namer" exe "$repo" | sed 's/\.exe$//')"

echo x > "$repo/untracked"
check "untracked file is dirty deb" "periscope~git20261209.$commit.dirty.deb" "$("$namer" deb "$repo")"
check "untracked file is dirty exe" "periscope~git20261209.$commit.dirty.exe" "$("$namer" exe "$repo")"
git -C "$repo" add untracked
check "staged file is dirty" "periscope~git20261209.$commit.dirty.deb" "$("$namer" deb "$repo")"
rm -f "$repo/untracked"
git -C "$repo" reset -q HEAD -- untracked 2>/dev/null || true
git -C "$repo" checkout -q -- . 2>/dev/null || true
# Drop the index entry left by the staged file.
git -C "$repo" rm -q --cached untracked 2>/dev/null || true

# Parent commit tagged; HEAD stays untagged: the ancestor tag must not be used.
parent=$(git -C "$repo" rev-parse HEAD)
git -C "$repo" tag v0.0.1 "$parent"
echo y > "$repo/next"
git -C "$repo" add next
GIT_COMMITTER_DATE="2026-12-10T01:02:03Z" git -C "$repo" -c user.name=t -c user.email=t@t \
    commit -q -m next
commit=$(git -C "$repo" rev-parse HEAD | cut -c1-12)
check "ancestor tag is not used" "periscope~git20261210.$commit.deb" "$("$namer" deb "$repo")"

git -C "$repo" tag v1.0.0
check "tagged clean deb" "periscope-v1.0.0~git20261210.$commit.deb" "$("$namer" deb "$repo")"
check "tagged clean exe" "periscope-v1.0.0~git20261210.$commit.exe" "$("$namer" exe "$repo")"
echo z > "$repo/dirty"
check "tagged dirty deb" "periscope-v1.0.0~git20261210.$commit.dirty.deb" "$("$namer" deb "$repo")"
check "tagged dirty exe" "periscope-v1.0.0~git20261210.$commit.dirty.exe" "$("$namer" exe "$repo")"
rm -f "$repo/dirty"

git -C "$repo" tag v1.0.1
if "$namer" deb "$repo" >/dev/null 2>&1; then
    check "several tags fail" failure success
else
    check "several tags fail" failure failure
fi
check "PACKAGE_TAG selects one" "periscope-v1.0.0~git20261210.$commit.deb" \
    "$(PACKAGE_TAG=v1.0.0 "$namer" deb "$repo")"

git -C "$repo" tag -d v1.0.1 >/dev/null
git -C "$repo" tag ci-deb-20261210-"$commit"
git -C "$repo" tag ci-win-20261210-"$commit"
check "automation tags ignored" "periscope-v1.0.0~git20261210.$commit.deb" "$("$namer" deb "$repo")"

case $commit in *[!0-9a-f]*) check "commit is lowercase hex" yes no ;; *) check "commit is lowercase hex" yes yes ;; esac
check "commit has 12 digits" 12 "${#commit}"

mkdir "$tmp/nogit"
if "$namer" deb "$tmp/nogit" >/dev/null 2>&1; then
    check "fails without git" failure success
else
    check "fails without git" failure failure
fi

exit $fail
