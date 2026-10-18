#!/bin/sh
# Compiles Orange's own test programs (tests/roms, MIT) to ELF files in tests/roms/build. Runs inside
# the toolchain container (scripts/build-test-roms.sh starts it): Debian's gcc-sh4-linux-gnu,
# freestanding, with our own crt0, linker script and runtime; no SDK, no KallistiOS (CLEAN-ROOM).
# The repo is mounted at /src, so no host path can reach the output.
set -eu

CC=sh4-linux-gnu-gcc
# -m4 -ml: the SH-4, little-endian (the Dreamcast's). -fno-pic -no-pie: absolute code at 8C010000h.
# -g0 and --build-id=none: nothing in the output depends on the build machine or the time.
CFLAGS="-m4 -ml -fno-pic -O2 -std=c11 -Wall -Werror -ffreestanding -fno-builtin -fno-asynchronous-unwind-tables -fno-ident -g0"
LDFLAGS="-nostdlib -static -no-pie -Wl,--build-id=none -Wl,-z,norelro -Wl,--no-warn-rwx-segments"

cd /src/tests/roms
rm -rf build
mkdir -p build

for dir in */; do
    name="${dir%/}"
    case "$name" in common|bin|build) continue ;; esac
    srcs="$(ls "$name"/*.c "$name"/*.S 2>/dev/null | LC_ALL=C sort)"
    $CC $CFLAGS $LDFLAGS -I common -T common/dc.ld common/crt0.S common/ort.c $srcs -lgcc -o "build/$name.elf"
done
$CC --version | head -1 > build/compiler.txt
ls -l build
