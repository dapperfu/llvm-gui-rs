#!/bin/sh
# Build periscope.exe with MSYS2 UCRT64 and pack it into dist/<name from pkg-name.sh>.
#
# Purpose: Produce the Windows installer from a Git checkout.
# Rationale: Every compiler, git and NSIS binary comes from C:\msys64, so the build does not depend on Visual Studio or rustup.
# Assumptions: The caller is an MSYS2 UCRT64 shell, or has that environment on PATH.
# Constraints: Fails if C:\msys64 or a required package is missing. Does not fall back to another toolchain.
# Reference: Req: SSS-071, plans/20261231_202833_github-actions-deb-and-windows-exe.md
# Reference: Req: SSS-072, plans/20261231_202833_github-actions-deb-and-windows-exe.md
# Reference: Req: SRS-019, plans/20261231_202833_github-actions-deb-and-windows-exe.md
set -eu

root=$(CDPATH= cd -- "$(dirname "$0")/.." && pwd)
cd "$root"

msys=${MSYS2_ROOT:-/c/msys64}
if [ ! -d "$msys" ]; then
    echo "build-win: MSYS2 is not installed at C:\\msys64" >&2
    exit 1
fi

need() {
    if ! command -v "$1" >/dev/null 2>&1; then
        echo "build-win: $1 not found. Install MSYS2 UCRT64 packages:" >&2
        echo "  pacman -S --needed git mingw-w64-ucrt-x86_64-gcc mingw-w64-ucrt-x86_64-rust mingw-w64-ucrt-x86_64-nsis mingw-w64-ucrt-x86_64-binutils" >&2
        exit 1
    fi
    found=$(command -v "$1")
    win=$(cygpath -w "$found" 2>/dev/null || printf '%s' "$found")
    case $win in
        [Cc]:\\msys64\\*|[Cc]:/msys64/*) ;;
        *)
            echo "build-win: $1 is $found, not under C:\\msys64" >&2
            exit 1
            ;;
    esac
}

need git
need gcc
need cargo
need rustc
need makensis
need objdump
echo "build-win: rustc $(rustc --version) cargo $(cargo --version) gcc $(gcc -dumpmachine)"

file=$(packaging/pkg-name.sh exe "$root")
crate_version=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)

cargo build --release
stage="$root/dist/win-stage"
rm -rf "$stage"
mkdir -p "$stage" "$root/dist"
cp target/release/periscope.exe "$stage/periscope.exe"

# Only DLLs of Windows itself: another computer may not have MSYS2 runtimes.
if objdump -p "$stage/periscope.exe" | grep -iE 'DLL Name: (libgcc|libstdc|libwinpthread|msys-|cyg)'; then
    echo "build-win: periscope.exe depends on an MSYS2 runtime DLL" >&2
    exit 1
fi

TMP=${TMP:-$(cygpath -w /tmp 2>/dev/null || echo /tmp)}
TEMP=$TMP
export TMP TEMP

makensis -V2 -WX \
    "-DVERSION=$crate_version" \
    "-DBIN_DIR=$(cygpath -w "$stage")" \
    "-DROOT=$(cygpath -w "$root")" \
    "-DOUT=$(cygpath -w "$root/dist/$file")" \
    "$(cygpath -w "$root/packaging/periscope.nsi")"
echo "dist/$file"
