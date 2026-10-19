# Compatibility

Every test program and title, with its result. The discs are in `ORANGE_ROMS`
(all CHD, sha1s in its MANIFEST) since 2026-10-18. SA2 replaces
SA1 (2026-10-18; SA1 not in RomM).

## Our programs (`tests/roms`)

| Program | Images | Result | Since |
|---|---|---|---|
| hello | `.gdi`, `.cue`, `.chd` | boots through the HLE boot (IP.BIN's bootstrap, then 1ST_READ.BIN), prints over the SCIF, beats the mailbox's heartbeat; no unimplemented instruction, no failed syscall | M0 |
| cputest | `.gdi`, `.cue`, `.chd` | PASS, 29 checks: integer (division, 64-bit multiply, SHAD, SWAP.W), FPU (FDIV single and double, FSQRT, FTRC saturation, FIPR, FTRV, the pair-move order), exceptions (TRAPA, address error, FPU disable), the MMU (a mapping, a TLB-miss refill through LDTLB), store queues, OC RAM, a TMU0 interrupt (INTEVT 400h), a DMAC transfer; `tests/cputest.rs` is the gate | M1 |
| bench | `.gdi`, `.cue`, `.chd` | runs forever (FTRV transforms, integer checksum, copies), beating the heartbeat: the speed program (PROGRESS "Speed") | M1 |

## Titles

| Title | Images | Result |
|---|---|---|
| Sonic Adventure 2 (USA) | `.chd` (RomM 30015) | licence screen renders; at 900 fields reads its filesystem through GD 17 (and sends GD 19) |
| Marvel vs. Capcom 2 (USA) | `.chd` (RomM 29934) | licence screen renders; reads its filesystem, then an address error at 8C19247Ch |
| Crazy Taxi (USA) | `.chd` (RomM 29854) | licence screen renders; at 900 fields its main loop runs with a level-6 interrupt each field |
| Sega Rally 2 (USA) | `.chd` (RomM 30002) | licence screen renders; boot file 0WINCEOS.BIN; an illegal instruction at AC010002h right after the entry |
| Resident Evil - Code: Veronica (USA) | 2 x `.chd` + `.m3u` (RomM 29988) | (through the `.m3u`) licence screen renders; at 900 fields runs and makes its first TA write |
| Soulcalibur (USA) | `.chd` (RomM 30018) | licence screen renders; at 900 fields its main loop runs with a level-6 interrupt each field; no TA data yet |
| *spare* Power Stone 2 (USA) | `.chd` (RomM 29972) | not run yet |
| *spare* Shenmue (USA) disc 1 | `.chd` (RomM 30007) | not run yet |
