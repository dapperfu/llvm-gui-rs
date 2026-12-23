#!/bin/sh
# Print the package filename for the git checkout in $1 (default: .):
#   periscope_<YYYYMMDDHHMMSS>.<commit12>[.+dirty].deb
# The time is HEAD's committer date in UTC. Fails without git metadata.
#
# Purpose: One place that names the package, used by build-deb.sh and the tests.
# Reference: Req: SSS-071, plans/20261223_114633_periscope-egui-lldb-frontend.md
set -eu
repo=${1:-.}
name=${PACKAGE_NAME:-periscope}

if ! git -C "$repo" rev-parse --verify -q HEAD >/dev/null 2>&1; then
    echo "deb-name: no git metadata in $repo" >&2
    exit 1
fi

stamp=$(TZ=UTC0 git -C "$repo" log -1 --format=%cd --date=format-local:%Y%m%d%H%M%S HEAD)
commit=$(git -C "$repo" rev-parse HEAD | cut -c1-12)
dirty=
if [ -n "$(git -C "$repo" status --porcelain --ignore-submodules=none)" ]; then
    dirty=.+dirty
fi
echo "${name}_${stamp}.${commit}${dirty}.deb"
