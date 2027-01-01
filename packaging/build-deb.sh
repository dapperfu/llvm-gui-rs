#!/bin/sh
# Build the release binary and package it into dist/<name from deb-name.sh>.
#
# Purpose: Produce the installable package for /opt/e200-toolchain.
# Rationale: dpkg-deb under fakeroot needs no Debian source package; the filename comes from deb-name.sh so the name rule lives in one place.
# Reference: Req: SSS-070, plans/20261231_202833_github-actions-deb-and-windows-exe.md
# Reference: Req: SSS-071, plans/20261231_202833_github-actions-deb-and-windows-exe.md
# Reference: Req: SSS-074, plans/20261231_202833_github-actions-deb-and-windows-exe.md
set -eu
root=$(cd "$(dirname "$0")/.." && pwd)
cd "$root"

file=$(packaging/deb-name.sh "$root")   # fails without git metadata
# Provenance after ~git: YYYYMMDD.commit[.dirty]
prov=${file#*~git}
prov=${prov%.deb}
crate_version=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)
deb_version="${crate_version}~git${prov}"
arch=$(dpkg --print-architecture)
maint_name=$(git config user.name || true)
maint_email=$(git config user.email || true)
[ -n "$maint_name" ] || maint_name=Periscope
[ -n "$maint_email" ] || maint_email=periscope@localhost

cargo build --release
stage=$(mktemp -d)
trap 'rm -rf "$stage"' EXIT
install -Dm755 target/release/periscope "$stage/opt/e200-toolchain/bin/periscope"
install -Dm644 packaging/periscope.desktop "$stage/opt/e200-toolchain/share/applications/periscope.desktop"
install -Dm644 packaging/periscope.desktop "$stage/usr/share/applications/periscope.desktop"
mkdir -p "$stage/DEBIAN"
cat > "$stage/DEBIAN/control" <<EOF
Package: periscope
Version: $deb_version
Architecture: $arch
Maintainer: $maint_name <$maint_email>
Section: devel
Priority: optional
Depends: libc6, libgl1, libx11-6, libxkbcommon0, python3
Description: egui frontend for LLDB on the e200-rs board model
 Periscope debugs DEVKIT-MPC5744P firmware running in the linked e200-rs
 simulator, using the LLDB SB API and Python bindings from /opt/e200-toolchain.
 QEMU remains an optional target.
EOF
mkdir -p dist
fakeroot dpkg-deb --build "$stage" "dist/$file" >/dev/null
echo "dist/$file"
