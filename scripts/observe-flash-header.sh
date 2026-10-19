#!/usr/bin/env bash
# Observes the flash partition header MvC2 checks, one byte per run (2026-10-19:
# each byte is the compare's operand seen at runtime; nothing is read from the title's data).
#
# MvC2 compares 12 bytes at the start of the partition FLASHROM INFO gives it (08000h in our
# layout) with its expected bytes, byte by byte, at 8C18B0B8h (`cmp/eq r2,r3`: r2 = the expected
# byte, sign-extended; r3 = the flash byte) and stops at the first mismatch. Run k patches the k
# bytes already observed into the flash (run-only, `--flash-write`) and reads r2 at the k-th
# compare. Prints the 12 bytes as hex.
#
# Usage: scripts/observe-flash-header.sh <MvC2 disc> [orange-test binary]   (FRAMES=300 default)
# Title runs: one at a time.
set -euo pipefail
disc=${1:?usage: observe-flash-header.sh <disc> [orange-test]}
bin=${2:-target/release/orange-test}
frames=${FRAMES:-300}
compare_pc=8C18B0B8
offset=8000
known=""
for k in $(seq 0 11); do
    args=("$disc" --frames "$frames" --regs-at "$compare_pc")
    [ -n "$known" ] && args+=(--flash-write "$offset=$known")
    # the first call's compares, in order: line k is byte k
    line=$("$bin" "${args[@]}" 2>/dev/null | grep "^regs-at $compare_pc:" | sed -n "$((k + 1))p" || true)
    if [ -z "$line" ]; then
        echo "run $k: no compare $k seen (the bytes so far: ${known:-none})" >&2
        exit 1
    fi
    # fields: "regs-at", "PC:", then R0..R15; R2 is the 5th field, R3 the 6th
    r2=$(echo "$line" | awk '{print $5}')
    r3=$(echo "$line" | awk '{print $6}')
    byte=${r2:6:2}
    echo "run $k: expected ${byte} (R2 ${r2}), flash ${r3:6:2}" >&2
    known+=$byte
done
echo "$known"
