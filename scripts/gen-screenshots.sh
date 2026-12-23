#!/bin/sh
# Regenerate docs/screenshots/*.png by running Periscope on a copy of an
# example build folder, stopping at a breakpoint and capturing every tab.
#
# usage: scripts/gen-screenshots.sh [BUILD_FOLDER] [FILE:LINE]
# Needs a display, /opt/e200-toolchain and a free gdb port 1240.
set -eu
root=$(cd "$(dirname "$0")/.." && pwd)
src=${1:-/projects/DEVKIT-MPC5744P-Examples/examples/basics/Hello_World_FreeRTOS}
brk=${2:-src/main.c:160}
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT

cp -r "$src" "$work/$(basename "$src")"
copy="$work/$(basename "$src")"
# The ELF's debug info names the original folder; map it to the copy.
cat > "$copy/.periscope.toml" <<EOF
gdb_port = 1240
watches = ["xTickCount"]

[[path_maps]]
from = "$src"
to = "$copy"
EOF

cd "$root"
cargo build --release
mkdir -p docs/screenshots
timeout 120 target/release/periscope "$copy" --screenshots docs/screenshots --break "$brk"
ls docs/screenshots
