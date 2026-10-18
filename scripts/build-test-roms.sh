#!/usr/bin/env bash
# Builds Orange's own test programs (tests/roms, MIT) into tests/roms/bin and writes its MANIFEST.
# Run it after any change under tests/roms (or mkdisc.rs) and commit the result (CI does not build
# them).
#
# 1. scripts/rom-compile.sh in the pinned toolchain container (scripts/rom-toolchain-pin.txt: the
#    Debian image by digest, its packages from snapshot.debian.org at a fixed date) -> ELF files;
# 2. orange-mkdisc (ours) packs each program as a GD-ROM image set: <name>.gdi and <name>.cue over
#    track01.bin, track02.raw, track03.bin;
# 3. chdman (the mame-tools binary, in the same container; running it is not reading its source)
#    makes <name>.chd from the .gdi.
# Same sources + same pin = byte-identical outputs.
#
# Needs Docker.
# Works from Git Bash on Windows.
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
PIN="$ROOT/scripts/rom-toolchain-pin.txt"
IMAGE="$(awk '$1 == "image" { print $2 }' "$PIN")"
SNAPSHOT="$(awk '$1 == "snapshot" { print $2 }' "$PIN")"
PACKAGES="$(awk '$1 == "packages" { $1 = ""; print }' "$PIN")"

MOUNT="$ROOT"
if command -v cygpath >/dev/null 2>&1; then
    MOUNT="$(cygpath -w "$ROOT")"
fi

in_container() {
    local inner="echo 'deb [check-valid-until=no] http://snapshot.debian.org/archive/debian/$SNAPSHOT bookworm main' > /etc/apt/sources.list \
 && rm -f /etc/apt/sources.list.d/debian.sources \
 && apt-get -qq -o Acquire::Retries=5 update \
 && DEBIAN_FRONTEND=noninteractive apt-get -qq -o Acquire::Retries=5 install -y --no-install-recommends $PACKAGES >/dev/null \
 && $1"
    MSYS_NO_PATHCONV=1 docker run --rm -v "$MOUNT:/src" "$IMAGE" sh -c "$inner"
}

in_container "sh /src/scripts/rom-compile.sh"

cd "$ROOT"
ROMS="tests/roms"
BIN="$ROMS/bin"
rm -rf "$BIN"
mkdir -p "$BIN"
# ORANGE_MKDISC runs orange-mkdisc another way (for a host without Rust: a cargo container with
# the repo at its working directory). Paths are relative to the repo root.
read -r -a MKDISC <<< "${ORANGE_MKDISC:-cargo run --quiet --release -p orange-test --bin orange-mkdisc --}"
names=()
for elf in "$ROMS"/build/*.elf; do
    name="$(basename "$elf" .elf)"
    names+=("$name")
    "${MKDISC[@]}" "$elf" "$BIN/$name" "$name"
done
chd_cmds=""
for name in "${names[@]}"; do
    chd_cmds="$chd_cmds && chdman createcd -f -i /src/tests/roms/bin/$name/$name.gdi -o /src/tests/roms/bin/$name/$name.chd >/dev/null"
done
# The containers run as root: hand the outputs back to the caller (a no-op under Docker Desktop).
in_container "true $chd_cmds && (chdman 2>&1 | head -1 > /src/tests/roms/build/chdman.txt) && chown -R $(id -u):$(id -g) /src/tests/roms"
compiler="$(cat "$ROMS/build/compiler.txt")"
chdman="$(cat "$ROMS/build/chdman.txt")"
rm -rf "$ROMS/build"

# MANIFEST: the toolchain, then the SHA-1 of every source that builds the programs, then of each
# output. own_programs_are_current (orange-test) fails when a source changes without a rebuild.
(
    cd "$ROOT"
    echo "# tests/roms: sources, then outputs (scripts/build-test-roms.sh)"
    echo "# image $IMAGE"
    echo "# snapshot $SNAPSHOT"
    echo "# compiler $compiler"
    echo "# chdman $chdman"
    find tests/roms -type f ! -path 'tests/roms/bin/*' | LC_ALL=C sort | xargs sha1sum
    find scripts/rom-compile.sh scripts/rom-toolchain-pin.txt scripts/build-test-roms.sh orange-test/src/mkdisc.rs -type f | LC_ALL=C sort | xargs sha1sum
    find tests/roms/bin -type f ! -name MANIFEST | LC_ALL=C sort | xargs sha1sum
) > "$BIN/MANIFEST"
echo "tests/roms/bin:"
cat "$BIN/MANIFEST"
