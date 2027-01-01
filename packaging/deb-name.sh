#!/bin/sh
# Print the Debian package filename for the git checkout in $1 (default: .).
#
# Purpose: Keep the existing Debian name command, and take the name from pkg-name.sh.
# Rationale: One implementation owns the Git provenance rule for both platforms.
# Reference: Req: SSS-071, plans/20261231_202833_github-actions-deb-and-windows-exe.md
set -eu
root=$(CDPATH= cd -- "$(dirname "$0")" && pwd)
exec "$root/pkg-name.sh" deb "${1:-.}"
