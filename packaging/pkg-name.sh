#!/bin/sh
# Print the package filename for EXT (deb or exe) in the git checkout $2 (default: .):
#   periscope[-tag]~gitYYYYMMDD.commit[.dirty].EXT
#
# Purpose: One name rule for the Debian package and the Windows installer.
# Rationale: Both platforms share the stem and the Git provenance suffix; only the extension differs.
# Assumptions: HEAD exists and Git can read tags that point at that commit.
# Constraints: Automation tags ci-deb-* and ci-win-* are ignored. Several remaining tags fail until PACKAGE_TAG is set.
# Reference: Req: SSS-071, plans/20261231_202833_github-actions-deb-and-windows-exe.md
# Reference: Req: SRS-012, plans/20261231_202833_github-actions-deb-and-windows-exe.md
# Reference: Req: SRS-019, plans/20261231_202833_github-actions-deb-and-windows-exe.md
set -eu

ext=${1:-}
repo=${2:-.}
name=${PACKAGE_NAME:-periscope}

case $ext in
    deb|exe) ;;
    *)
        echo "pkg-name: extension must be deb or exe" >&2
        exit 1
        ;;
esac

forbidden='[<>:"/\\|?*]'
if printf '%s' "$name" | grep -q "$forbidden"; then
    echo "pkg-name: name '$name' has a character Windows forbids in filenames" >&2
    exit 1
fi

if ! git -C "$repo" rev-parse --verify -q HEAD >/dev/null 2>&1; then
    echo "pkg-name: no git metadata in $repo" >&2
    exit 1
fi

commit=$(git -C "$repo" rev-parse HEAD | cut -c1-12 | tr 'A-F' 'a-f')
case $commit in
    *[!0-9a-f]* | '')
        echo "pkg-name: commit id is not 12 lowercase hex digits" >&2
        exit 1
        ;;
esac
if [ "${#commit}" -ne 12 ]; then
    echo "pkg-name: commit id is not 12 lowercase hex digits" >&2
    exit 1
fi

stamp=$(TZ=UTC0 git -C "$repo" log -1 --format=%cd --date=format-local:%Y%m%d HEAD)

# Tags on this exact commit, minus the names this workflow creates for itself.
tags=
nl='
'
for t in $(git -C "$repo" tag --points-at HEAD); do
    case $t in
        ci-deb-*|ci-win-*) continue ;;
    esac
    if printf '%s' "$t" | grep -q "$forbidden"; then
        echo "pkg-name: tag '$t' has a character Windows forbids in filenames" >&2
        exit 1
    fi
    tags=${tags}${tags:+$nl}$t
done

tag=
if [ -n "${PACKAGE_TAG:-}" ]; then
    if ! git -C "$repo" tag --points-at HEAD | grep -Fxq "$PACKAGE_TAG"; then
        echo "pkg-name: PACKAGE_TAG $PACKAGE_TAG does not point at HEAD" >&2
        exit 1
    fi
    case $PACKAGE_TAG in
        ci-deb-*|ci-win-*)
            echo "pkg-name: PACKAGE_TAG $PACKAGE_TAG is an automation tag" >&2
            exit 1
            ;;
    esac
    tag=$PACKAGE_TAG
else
    count=$(printf '%s' "$tags" | grep -c . || true)
    if [ "$count" -gt 1 ]; then
        echo "pkg-name: several tags point at HEAD; set PACKAGE_TAG" >&2
        printf '%s\n' "$tags" >&2
        exit 1
    fi
    if [ "$count" -eq 1 ]; then
        tag=$tags
    fi
fi

dirty=
if [ -n "$(git -C "$repo" status --porcelain --ignore-submodules=none)" ]; then
    dirty=.dirty
fi

if [ -n "$tag" ]; then
    echo "${name}-${tag}~git${stamp}.${commit}${dirty}.${ext}"
else
    echo "${name}~git${stamp}.${commit}${dirty}.${ext}"
fi
