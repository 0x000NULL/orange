# Compatibility

Every test program and title, with its result. Titles arrive once they have been added to RomM
`dc` (empty on 2026-10-18); M2 needs them.

## Our programs (`tests/roms`)

| Program | Images | Result | Since |
|---|---|---|---|
| hello | `.gdi`, `.cue`, `.chd` | boots through the HLE boot (IP.BIN's bootstrap, then 1ST_READ.BIN), prints over the SCIF, beats the mailbox's heartbeat; no unimplemented instruction, no failed syscall | M0 |
| cputest | `.gdi`, `.cue`, `.chd` | PASS, 29 checks: integer (division, 64-bit multiply, SHAD, SWAP.W), FPU (FDIV single and double, FSQRT, FTRC saturation, FIPR, FTRV, the pair-move order), exceptions (TRAPA, address error, FPU disable), the MMU (a mapping, a TLB-miss refill through LDTLB), store queues, OC RAM, a TMU0 interrupt (INTEVT 400h), a DMAC transfer; `tests/cputest.rs` is the gate | M1 |
| bench | `.gdi`, `.cue`, `.chd` | runs forever (FTRV transforms, integer checksum, copies), beating the heartbeat: the speed program (PROGRESS "Speed") | M1 |

## Titles

| Title | Images | Result |
|---|---|---|
| Sonic Adventure | | not on RomM yet |
| Marvel vs. Capcom 2 | | not on RomM yet |
| Crazy Taxi | | not on RomM yet |
| Sega Rally 2 | | not on RomM yet |
| Resident Evil Code: Veronica | | not on RomM yet |
| Soulcalibur | | not on RomM yet |
