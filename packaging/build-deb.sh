#!/bin/sh
# Build the release binary and package it into dist/<name from deb-name.sh>.
#
# Purpose: Produce the installable package for /opt/e200-toolchain.
# Rationale: dpkg-deb under fakeroot needs no Debian source package; the filename comes from deb-name.sh so the name rule lives in one place.
# Reference: Req: SSS-070, plans/20261223_114633_periscope-egui-lldb-frontend.md
# Reference: Req: SSS-071, plans/20261223_114633_periscope-egui-lldb-frontend.md
set -eu
root=$(cd "$(dirname "$0")/.." && pwd)
cd "$root"

file=$(packaging/deb-name.sh "$root")   # fails without git metadata
stamp_commit=${file#periscope_}
stamp_commit=${stamp_commit%.deb}
crate_version=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)
# Debian Version may not contain "+dirty" after "." freely; keep it valid.
deb_version="${crate_version}~git$(echo "$stamp_commit" | sed 's/\.+dirty$/.dirty/')"
arch=$(dpkg --print-architecture)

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
Maintainer: $(git config user.name) <$(git config user.email)>
Section: devel
Priority: optional
Depends: libc6, libgl1, libx11-6, libxkbcommon0, python3
Description: egui frontend for LLDB on the e200 QEMU board
 Periscope debugs DEVKIT-MPC5744P firmware running in qemu-system-e200,
 using the LLDB SB API and Python bindings from /opt/e200-toolchain.
EOF
mkdir -p dist
fakeroot dpkg-deb --build "$stage" "dist/$file" >/dev/null
echo "dist/$file"
