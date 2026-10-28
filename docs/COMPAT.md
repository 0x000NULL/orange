# Compatibility

Every test program and title, with its result. The discs are in `ORANGE_ROMS`
(all CHD, sha1s in its MANIFEST) since 2026-10-18. SA2 replaces
SA1 (2026-10-18; SA1 not in RomM).

## Our programs (`tests/roms`)

| Program | Images | Result | Since |
|---|---|---|---|
| hello | `.gdi`, `.cue`, `.chd` | boots through the HLE boot (IP.BIN's bootstrap, then 1ST_READ.BIN), prints over the SCIF, beats the mailbox's heartbeat; no unimplemented instruction, no failed syscall | M0 |
| cputest | `.gdi`, `.cue`, `.chd` | PASS, 29 checks: integer (division, 64-bit multiply, SHAD, SWAP.W), FPU (FDIV single and double, FSQRT, FTRC saturation, FIPR, FTRV, the pair-move order), exceptions (TRAPA, address error, FPU disable), the MMU (a mapping, a TLB-miss refill through LDTLB), store queues, OC RAM, a TMU0 interrupt (INTEVT 400h), a DMAC transfer; `tests/cputest.rs` is the gate | M1 |
| *open: ADPCM* | - | **Formats 2-3 (4-bit, "half a byte a sample") sound silent** (option 2, decided 2026-10-21): no allowed source describes the decode (step table, adaptation, clamp, loop). A pre-registered patent search (CLEAN-ROOM) is under way; titles play their PCM channels only until it settles | M5 |
| aicatest | `.gdi` (`.cue`, `.chd` built, not run) | M5's gate: drives the AICA channel model from the SH-4 (the ARM held) and plays five tones (PCM16 441 Hz and 882 Hz centred, PCM8 441 Hz to each side, PCM16 661.5 Hz), each timed by the loop-wrap bit, checking the position stays in the loop; `orange-test/tests/aicatest.rs` measures each tone's pitch, side and order (no hash). **Tests the model against its own hypotheses, not hardware.** FLAC listened to 2026-10-21 | M5 |
| fbtest | `.gdi`, `.cue`, `.chd` | the apps' golden (v1.9, `m7-ffi`): a fixed 640 x 480 RGB565 picture written straight into the frame buffer and shown through FB_R_CTRL/SIZE/SOF1, no TA (eight colour bars over a red/green ramp on a blue checkerboard; contact sheet reviewed 2026-10-21); through `create_disc`, 60 frames: FNV-1a 64 `96b700b772edb565`, the same from every container; `orange-ffi/tests/abi.rs` | M7 |
| (the clock) | - | `fb_orange_set_rtc` is accepted and stored but **not visible to the machine**: no allowed source yet gives the Dreamcast's real-time clock (CLEAN-ROOM, the clock look, 2026-10-21); titles that read the date get whatever our model returns | M4 |
| (the VMU) | - | `card_*` holds each controller's VMU image (formatted blank, 131072 bytes), but **titles do not see a card yet**: the Maple memory function's replies (media information, function data, the write sequence) have no allowed source, so saving to a VMU does not work (docs/ffi-v1.9.md) | M4 |
| bench | `.gdi`, `.cue`, `.chd` | runs forever (FTRV transforms, integer checksum, copies), beating the heartbeat: the speed program (PROGRESS "Speed") | M1 |

## Titles

At 900 fields (the nightly's probes, `scripts/title-probes.txt`, measured 2026-10-19 at c399a0b;
renders = STARTRENDER writes, ch2 = channel-2 DMA starts (005F6808h writes), GD = GD 17 reads).
Every title's licence screen renders.

| Title | Images | Result | renders / ch2 / GD |
|---|---|---|---|
| Sonic Adventure 2 (USA) | `.chd` (RomM 30015) | past its GD start-up (CHECK_COMMAND's bytes transferred) and its sound driver's tick (the AICA's timer and FIQ); renders at 900 fields (title screen under review); **sound: its first 40 s (2400 fields) pinned as an interim audio golden** (`titles.rs`, 2026-10-28) after a listening pass, "the sound is fine" (recognisable, pitch right, loops OK; PCM channels only, no envelope, ADPCM silent) | 763 / 3057 / 66 |
| Marvel vs. Capcom 2 (USA) | `.chd` (RomM 29934) | reads its filesystem, then fails its flash check (-8, PROGRESS) and loops on an address error at 8C19247Ch | 0 / 1 / 26 |
| Crazy Taxi (USA) | `.chd` (RomM 29854) | renders each frame since kind-5 sprite globals open their list (2026-10-20); textures on codes 0, 1, 2 (VQ) and 6. **Sound:** with no input its driver keys nothing on in 2400 fields (silent). With Start held over f1000-1010 it keys on PCM channels from f1618 and plays from about 27 s to 40 s (`_listen/orange/crazy-taxi-f9b780c-start1000-unverified.wav`, rendered 2026-10-28) | 674 / 2548 / 113 |
| Sega Rally 2 (USA) | `.chd` (RomM 30002) | **Windows CE title: boot unsupported.** Boot file 0WINCEOS.BIN; its first words at the load address don't run as code (0000h at AC010002h is no instruction), so the WinCE boot path differs from our HLE load. No allowed source covers it (the WinCE SDK is off-limits); every WinCE title is this one class, not a separate bug (PROGRESS 2026-10-20) | 0 / 0 / 0 |
| Resident Evil - Code: Veronica (USA) | 2 x `.chd` + `.m3u` (RomM 29988) | (through the `.m3u`) gets past its sound-driver and DMA waits and renders geometry: a centred block of white quads (its textured list-2 quads, 512x512 texture code 5, drawn without textures yet) | 397 / 1626 / 25 |
| Soulcalibur (USA) | `.chd` (RomM 30018) | renders since kind-5 sprite globals open their list (its watchdog was waiting on list 0's end); since the G2 channel-0 end raises bit 15, its title screen (f280) leads into a title/attract loop (2026-10-20); textures on codes 3 and 5. **Sound: silent (known issue, 2026-10-28).** With no input its driver never keys a channel on in 4800 fields (all 64 written 8000h once, at f282). With Start held over f1000-1010 it keys on 35 channels from f1051, **every one format 2 or 3 (ADPCM)**, which stays silent while ADPCM is an open item (above); bus writes only, 4800 fields | 745 / 2334 / 28 |
| *spare* Power Stone 2 (USA) | `.chd` (RomM 29972) | reads its filesystem; no TA traffic yet | 0 / 1 / 12 |
| *spare* Shenmue (USA) disc 1 | `.chd` (RomM 30007) | textured globals (512x512 code 8, 128x128 code 10) whose textures nothing writes yet; one render | 1 / 111 / 193 |

Added 2026-10-21 for the code census; not exit titles. Measured
at c2421c3: 3000 fields, Start at 600-610 and 1200-1210 (renders at field 3000).

| Title | Images | Result | renders |
|---|---|---|---|
| Dead or Alive 2 (USA) | `.chd` (RomM 29860) | no render by field 3000 with that input | 0 |
| Virtua Tennis (USA) | `.chd` (RomM 30074) | no render by field 3000 with that input | 0 |
| Virtua Fighter 3tb (USA) | `.chd` (RomM 30072) | renders; textures on code 2 (VQ) | 487 |
| Space Channel 5 (USA) | `.chd` (RomM 30021) | renders; textures on codes 1, 2 and 3 (its code 3 with bit 26) | 1443 |
| Phantasy Star Online Ver. 2 (USA) | `.chd` (RomM 29968) | renders; textures on code 1 | 286 |
| Ready 2 Rumble Boxing (USA) | `.chd` (RomM 29983) | renders; textures on code 2 (one 256x256) | 2855 |
| MSR - Metropolis Street Racer (USA) | `.chd` (RomM 29928) | renders; textures on code 2 (one 256x256) | 15 |
| Rez (Europe) | `.chd` (RomM 29991) | no render by field 3000 with that input | 0 |
| Tony Hawk's Pro Skater 2 (USA) | `.chd` (RomM 30060) | renders, untextured only | 5 |
