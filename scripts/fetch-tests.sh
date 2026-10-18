#!/bin/sh
# Fetches and builds the pinned test suites (scripts/tests-pin.txt) into TESTS_DIR, which becomes
# ORANGE_TESTS_DIR. Today: Berkeley TestFloat 3e (BSD-3-Clause) on SoftFloat 3e, built with the host
# C compiler; testfloat_gen writes the FPU vectors orange-test/tests/testfloat.rs checks.
# (Mango's script, house code, with the SH-4's operations and modes.)
#
# Linux (CI runs it natively: needs curl, unzip, make, gcc). On Windows run
# scripts/fetch-tests-docker.sh, which runs this in a container.
#
# usage: scripts/fetch-tests.sh [TESTS_DIR]
set -eu

ROOT="$(cd "$(dirname "$0")/.." && pwd)"
DIR="${1:-${ORANGE_TESTS_DIR:-$ROOT/tools/tests}}"
mkdir -p "$DIR"
DIR="$(cd "$DIR" && pwd)"
PIN="$ROOT/scripts/tests-pin.txt"
STAMP="$DIR/testfloat/STAMP"
WANT="$(cat "$PIN" "$0" | sha256sum | cut -d' ' -f1)"
if [ -f "$STAMP" ] && [ "$(cat "$STAMP")" = "$WANT" ]; then
    echo "testfloat: vectors current ($DIR/testfloat)"
    exit 0
fi

SRC="$DIR/src"
mkdir -p "$SRC"
fetch() {
    name="$1"
    line="$(awk -v n="$name" '$1 == n' "$PIN")"
    url="$(echo "$line" | awk '{ print $2 }')"
    sum="$(echo "$line" | awk '{ print $3 }')"
    file="$SRC/$(basename "$url")"
    if [ ! -f "$file" ] || [ "$(sha256sum "$file" | cut -d' ' -f1)" != "$sum" ]; then
        curl -fsSL --retry 5 -o "$file.part" "$url"
        mv "$file.part" "$file"
    fi
    got="$(sha256sum "$file" | cut -d' ' -f1)"
    if [ "$got" != "$sum" ]; then
        echo "$name: sha256 $got, pinned $sum" >&2
        exit 1
    fi
    echo "$file"
}
SF_ZIP="$(fetch softfloat)"
TF_ZIP="$(fetch testfloat)"

WORK="$DIR/testfloat-build"
rm -rf "$WORK"
mkdir -p "$WORK"
(cd "$WORK" && unzip -q "$SF_ZIP" && unzip -q "$TF_ZIP")
make -s -C "$WORK/SoftFloat-3e/build/Linux-x86_64-GCC" -j4 >/dev/null
make -s -C "$WORK/TestFloat-3e/build/Linux-x86_64-GCC" -j4 testfloat_gen >/dev/null
GEN="$WORK/TestFloat-3e/build/Linux-x86_64-GCC/testfloat_gen"

OUT="$DIR/testfloat/vectors"
rm -rf "$DIR/testfloat"
mkdir -p "$OUT"

# The SH-4's two rounding modes (FPSCR.RM: RN, RZ), tininess after rounding (manual 6.7.1), level 1.
# f32_mulAdd (FMAC) generates 6.1M cases a mode at level 1; every 15th is kept (deterministic, spread
# over the whole set). FTRC is f32/f64_to_i32 in minMag; FLOAT is i32_to_f32 (and _f64).
for mode in near_even minMag; do
    for op in f32_add f32_sub f32_mul f32_div f32_sqrt f64_add f64_sub f64_mul f64_div f64_sqrt f64_to_f32 i32_to_f32; do
        "$GEN" -tininessafter "-r$mode" "$op" > "$OUT/$op-$mode.txt"
    done
    "$GEN" -tininessafter "-r$mode" f32_mulAdd | awk 'NR % 15 == 1' > "$OUT/f32_mulAdd-$mode.txt"
done
for op in f32_to_i32 f64_to_i32; do
    "$GEN" -rminMag "$op" > "$OUT/$op-minMag.txt"
done
for op in f32_to_f64 i32_to_f64 f32_eq f32_lt f64_eq f64_lt; do
    "$GEN" "$op" > "$OUT/$op.txt"
done
rm -rf "$WORK"
echo "$WANT" > "$STAMP"
du -sh "$OUT"
ls "$OUT" | wc -l
