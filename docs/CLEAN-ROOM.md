# Clean-room record

Orange is written from public documentation, testing and house code. This file lists every
source used, every third-party crate and tool with its licence, the house code copied in, every
exposure, and the queue of documents whose provenance is unresolved (listed, never read). The
ground rules are in `CONTRIBUTING.md`.

## Rules

- **Patents** assigned to Sega, VideoLogic/Imagination, NEC and Yamaha on the Dreamcast hardware:
  allowed, body text and figures only, no SDK-derived appendices, found through USPTO or Google
  Patents and never through emulator wikis. Each one used is listed below with its number. US/EP
  patents assigned to Yamaha or Sega on an ADPCM decoder in a Yamaha sound-generator LSI of the
  AICA's family are allowed under the same rules (patent office sites only, assignee checked
  first, each logged here).
- **Observing titles.** What a title does at runtime may be traced: registers it polls, values it
  waits for, bus traffic, DMA, and PCs as locations (where execution is or returns to, loops,
  counts, the PC that made a data access). Stepping PCs and registers to reconstruct what
  individual instructions do (compares, tests, addressing modes, branch conditions) is not
  allowed (since 2026-10-28), and a title's instructions are never decoded or printed (since
  2026-10-21). Syscall arguments at our own HLE stubs are a trap boundary and may be logged.
  Nothing is ever copied from a disc: no code, no tables, no data.
- **The AICA.** Its register protocol was determined by testing and by inspection of how games'
  sound drivers use the chip; nothing from any game was copied.
- **Marcus Comstedt's pages** (mc.pp.se/dc): allowed per page, reading only, for hardware and
  protocol behaviour (registers, the memory map, wire and packet layouts, the IP.BIN/1ST_READ
  layout, syscall entry and parameter conventions). His example code, libraries, newlib port, IP
  creator and scrambler sources are never used or read. Each page is recorded below with its URL,
  last-modified date and the facts taken; pages modified after 2004 are flagged. Any SDK-shaped
  content (Sega API or symbol names, text that reads like a Sega manual) is a stop. Where a page
  conflicts with the Hitachi manuals, a patent or observed behaviour, the latter win and the
  conflict is logged here. `gdrom.html` is not used for any new fact: by its own account its
  content comes mainly from Sega material.
- **Off-limits:** every Dreamcast or Naomi emulator (Flycast/Reicast, Redream, lxdream, Demul,
  nullDC, Makaron, Chankast, ...) with their wikis, blogs and issues; emulation-based AICA/SCSP
  players and their docs; the Katana SDK, the Dreamcast WinCE SDK, Sega's hardware manuals
  (Dreamcast, Saturn, the SCSP manual) and anything derived from them; dreamcast.wiki; Neill
  Corlett's AICA/SCSP notes; KallistiOS (never read, never linked); an SH-4 single-step set unless
  its generator is known and clean.

## Sources used

| Source | What for | Status |
|---|---|---|
| Renesas, *SH-4 Software Manual*, REJ09B0318-0600 (Rev. 6.00, 2006-09-13), renesas.com document `sh-4-software-manual`, SHA-256 `577a998d...95b1e7` | every instruction (section 9, including the C models of DIV1, MAC.L and MAC.W, and RTE's delay-slot SR rule), the slot-illegal list, exception entry and codes (section 5), the reset state, FPSCR's reset value; the MMU (section 3: UTLB/ITLB, PTEH/PTEL/PTEA/TTB/TEA/MMUCR, LDTLB, the address arrays, protection and initial-page-write exceptions); the store queues and the operand cache's RAM mode (section 4); the FPU (section 6: formats, FPSCR, rounding, exceptions, the C models of FIPR and FTRV); H'FFFD as the designated undefined instruction (5.6, 7.4) | public vendor manual; kept in `tools/ref` (gitignored) with a text copy |
| Renesas, *SH7750, SH7750S, SH7750R Group User's Manual: Hardware*, REJ09B0366, renesas.com document `sh7750-sh7750s-sh7750r-group-users-manual-hardware`, SHA-256 `eaca2e6b...895bc` | P0-P4 and area 7; the SCIF's registers (table 16.2: SCSCR2 FFE80008h, SCFTDR2 FFE8000Ch, SCFSR2 FFE80010h with reset value 0060h; TDFE/TEND clear by writing 0 after reading 1, 16.2.7); the RTC (section 11), TMU (section 12), DMAC (section 14: auto-request transfers, CHCR/DMAOR; 14.3.2 "External Request Mode", Table 14.4, CHCR's TE), INTC (section 19: ICR, IPRA-C, table 19.5's sources, INTEVT codes and default priorities) and their addresses (Appendix A) | public vendor manual; `tools/ref` |
| Renesas, *SH-4A Software Manual*, REJ09B0003-0150Z (Rev. 1.50, 2004-10), renesas.com document `sh-4a-software-manual`, SHA-256 `14a2f803...97008c18` | **FSCA and FSRRA only**: 10.3.19 and 10.3.22 (encodings, the C models, FSRRA's special-case table, the 2^-21 error bound) | public vendor manual; `tools/ref`; nothing else in it is used |
| ARM, *ARM Architecture Reference Manual*, ARM DDI 0100B (Beta Draft, 1996), SHA-256 `8d47cbc6...287225bc` (in `tools/ref/arm`) | the ARMv3 limits of `Arch::V3` (1.1, the architecture versions): v3 = 32-bit addressing, CPSR/SPSRs, Undefined and Abort modes; v3M adds the 64-bit multiplies; v4 adds the halfword and signed transfers and System mode; v4T adds Thumb (and BX). So the AICA's ARM7DI (v3, no M) takes the Undefined trap for BX, LDRH/STRH/LDRSB/LDRSH and UMULL/UMLAL/SMULL/SMLAL, and has no T bit. **Not modelled:** the 26-bit modes v3 keeps for v2a compatibility, System mode's absence, the ARM7DI's multiply timing and MULS's carry (the v4T multiplier-array carry is kept, provisional) | allowed (ARM's ARM ARM v3/v4) |
| ECMA-119 (ISO9660) | the volume descriptor, directory records and path tables `orange-mkdisc` writes and `disc::iso9660` reads | public standard |
| ECMA-130 / SFF-8020 (CD frames, MSF addressing) | FAD = LBA + 150; the raw Mode 1 frame (sync, BCD MSF header, mode byte, 2048 user bytes at 16) | public standards |
| Comstedt, "Dreamcast memory map", http://mc.pp.se/dc/memory.html (modified 2000-11-18) | areas 0 (boot ROM 2 MB, flash 256 KB, hardware registers), 1 (video RAM 8 MB), 3 (system RAM 16 MB), 4 (tile accelerator input), 5 (expansion), 7 (= P4); the physical space repeating 4 times in P0 | allowed per page |
| Comstedt, "IP.BIN and 1ST_READ.BIN", http://mc.pp.se/dc/ip.bin.html (modified 2000-11-16) | IP.BIN is the first 16 sectors of the boot track, 32 KB, loaded at 8C008000h; its sections (meta 0-FFh, TOC 100-2FFh, the licence-screen code at 300h which is the entry the ROM calls, area symbols at 3700h, bootstraps 1 and 2); 1ST_READ.BIN is loaded and entered at 8C010000h, raw | allowed per page |
| Comstedt, "IP0000.BIN files", http://mc.pp.se/dc/ip0000.bin.html (modified 2000-10-16) | the meta-information fields and offsets (hardware id "SEGA SEGAKATANA", maker, device info, areas, peripherals, product, version, date, boot file name, company, title) | allowed per page |
| Comstedt, "System Calls", http://mc.pp.se/dc/syscalls.html (modified 2001-03-12) | the vectors 8C0000B0h (SYSINFO), B4h (ROMFONT), B8h (FLASHROM), BCh (MISC/GDROM); r7 selects (r1 for ROMFONT), r6 = -1 MISC / 0 GDROM; each documented function's parameters and returns; re-read 2026-10-21 (M7, `set_disc`'s lid): GDROM_CHECK_DRIVE's drive statuses 0 busy, 1 paused, 2 standby, 3 playing, 4 seeking, 5 scanning, 6 "drive lid is open", 7 "lid is closed, but there is no disc", and its disc types 00h CDDA, 10h CD-ROM, 20h CD-ROM/XA, 30h CDI, 80h GD-ROM. The page says its names are "totally arbitrary", i.e. not Sega's | allowed per page; no SDK-shaped names seen |
| Comstedt, "GD-ROM", http://mc.pp.se/dc/gdrom.html (modified 2000-06-22) | **not used for new facts** (2026-10-21). The one fact once taken from it (a single-density area of a data and an audio track, then a high-density area) now rests on observation instead: see `HD_LBA` below | re-based 2026-10-21 |
| Comstedt, "PowerVR", http://mc.pp.se/dc/pvr.html (modified 2001-04-25); its register descriptions are "partly based on research done by bITmASTER and maiwe" (method unstated; accepted 2026-10-18 as 1999-2001 scene research predating every Dreamcast emulator; observation wins on a conflict) | video RAM's 32-bit and 64-bit interfaces (address bit 24; 64-bit words alternate between the two 4 MB banks); the 22 registers it describes: VO_BORDER_COL 8040h, FB_R_CTRL 8044h, FB_R_SOF1/2 8050h/54h, FB_R_SIZE 805Ch, the raster-event lines 80CCh, VO_CONTROL 80D0h, the border and display ranges 80D4h-80F0h, the tile-bin/display-list addresses 8020h/802Ch/8124h/8128h/813Ch, FB_W_CTRL 8048h, FB_W_LINESTRIDE 804Ch, FB_W_SOF 8060h, the palette format 8108h (all A05Fxxxxh) | allowed per page; nothing SDK-shaped |
| US/EP patents (found through Google Patents) | see the list below | body text and figures only |
| Comstedt, "Maple Bus", http://mc.pp.se/dc/maplebus.html (modified 2001-02-04), and "Controllers", http://mc.pp.se/dc/controller.html (2000-08-26) | the Maple DMA registers (A05F6C04h the descriptor list, A05F6C18h ENA, A05F6C80h timing), the transfer descriptor (LAST, PORT, GUN, LENGTH; the result address), FFFFFFFFh for no answer, the frame header and addresses, the commands and responses, the device-info structure, the controller's function code, condition and function-data bits; re-read 2026-10-21 (M7, the FFI's pads): the condition's fields in order, buttons (16 bits, little endian, zero = pressed; bits 0 C, 1 B, 2 A, 3 START, 4-7 UP DOWN LEFT RIGHT, 8 Z, 9 Y, 10 X, 11 D, 12-15 the second pad), rtrigger, ltrigger, joyx, joyy, joyx2, joyy2, each 0-255; **no rest values given** (triggers 0, sticks 128 are **ours, provisional**) | allowed per page; nothing SDK-shaped |
| Comstedt, "Visual Memory System", http://mc.pp.se/dc/vms/index.html (modified 2000-03-27; read 2026-10-21, M4) | the VMU has "a Sanyo LC86K87 8-bit cpu" and "128 KB of Flash memory" (its two links); no provenance note on the page | allowed per page; the CPU page not read (no VMU minigames) |
| Comstedt, "VMS flash memory", http://mc.pp.se/dc/vms/flashmem.html (modified 2001-02-12; read 2026-10-21, M4) | **Provenance:** no Sega source named; the author marks the root block's format as partly unsure; the DCM/DCI formats come from a third-party card's transfer software and **nothing is taken from them**. Taken (the root block's fields **provisional**): 128 KB = 256 blocks of 512 bytes, 200 for user files; blocks 0-199 user, 200-240 unused, 241-253 the directory (253 first), 254 the FAT, 255 the root block; the root block's fields (0x55 x16 at 0, the colour bytes, the BCD timestamp at 30h, the FAT's and directory's location and size at 46h-4Dh, the icon at 4Eh, the user blocks at 50h); the FAT's 16-bit little-endian entries (FFFCh free, FFFAh last, else the next block); the 32-byte directory entry (type 00h/33h data/CCh game, copy protect, first block, 12-byte name, BCD time, size in blocks, header offset); the BCD time's eight bytes | allowed per page |
| Comstedt, "Maple Bus wire protocol", http://mc.pp.se/dc/maplewire.html (modified 2000-09-20; read 2026-10-21, M4) | no provenance note; the wire protocol only: it gives neither the get-memory-information reply's layout, nor the memory/LCD/clock function data, nor a write sequence | nothing taken |
| Comstedt, the index pages http://mc.pp.se/dc/, hw.html (modified **2016-08-07**, flagged: after 2004), sw.html (2004-10-03) | page titles only | read 2026-10-18 |
| Comstedt, the search for 005F688Ch and Holly's level-4 bits 12-18 (2026-10-21; one page at a time): http://mc.pp.se/dc/ (2004-05-01), hw.html, memory.html, gdrom.html, sw.html | **nothing**: no page names 005F688Ch, any 5F68xxh/5F69xxh register, or interrupt bits 12-18. sw.html links only software pages and source archives (not opened) | nothing taken |
| Comstedt, the clock look (2026-10-21, M4; one page): the hardware index and the SH-4's page (cpu.html, no provenance note) | no entry for a real-time clock or the AICA's registers; nothing at 00710000h. So `set_rtc` is accepted and stored but not visible to the machine (COMPAT) | nothing taken |

### Patents used

| Patent | Assignee, priority | Sections used | Facts taken |
|---|---|---|---|
| US6906715B1, "Shading and texturing 3-dimensional computer generated images" | Imagination Technologies, GB 1998-11-06 | the description of the auto-sort modes | per tile: opaque and punch-through surfaces sorted front to back (the alpha test passes only fully opaque texels in that pass); translucent surfaces sorted back to front with the depth test set to "greater than" against the closest opaque depth; extra tile depth stores for the sort; pre-sort mode = the application orders polygons. Whether the PowerVR2 works this way is checked by testing |
| EP0725366B1, "Texturing and shading 3-D images" | Imagination Technologies, GB 1995-01-31 | the description of texture addressing (Figures 6-7) and of mipmap storage | texel address = base + offset(u, v); the preferred offset interleaves the u and v bits, "v0 in the least significant bit" ("it is also possible to start with the U"): a self-similar Z order (twiddled), confirmed by testing; mipmaps stored smallest first ("lowest resolution map (1x1) at the base address") |
| US6338105B1, "Data transmission method and game system constructed by using the method" | Sega Enterprises (the Dreamcast peripheral bus) | body text read 2026-10-19 for Holly's status bits 5 and 6 | **nothing taken yet.** It lists the peripheral controller's interrupt causes (DMA completion, a transfer extending into V BLANK IN, reception FIFO overflow, a start outside the DMA table's protection area) with no bit positions; kept for the Maple model (M4) |

### Searches without a usable result

- 2026-10-19: Google Patents for Sega, VideoLogic and NEC patents naming render-end, list-end or
  blanking interrupt bits; pvr.html names only the two raster events. No allowed source names
  Holly status bits 5 and 6.
- 2026-10-20: two searches of Sega and Yamaha sound-generator patents for the AICA timers' rate;
  none gives it.
- 2026-10-21, the AICA's sound output: eight searches restricted to patents.google.com and
  uspto.gov, listings only. No Dreamcast-era (1997-2000) Yamaha or Sega patent on the AICA
  surfaced. A 1994-95 Yamaha family (EP0675481A1, US5869781A, US5741991, EP0675483B1,
  EP0675482B1) describes an earlier two-CPU game sound system, not the Dreamcast's hardware, so it
  is outside the allowance and was not read. Other hits were not Yamaha or Sega patents, or not on
  this hardware.
- 2026-10-21 and 2026-10-28, ADPCM: three rounds of searches restricted to patent office sites
  (patents.google.com, uspto.gov, ppubs.uspto.gov, worldwide.espacenet.com, epo.org), listings
  only, with the queries written down before each round. No hit names an ADPCM decoder in a Yamaha
  sound LSI of the AICA's family. The search is closed: ADPCM formats 2-3 stay silent. US5978492A's
  assignee could not be verified from a bibliographic page (moot).

### Facts observed, not from a document

- **The disc-probe signature** (basket's DISC-PROBE.md; the probe is `fb_orange_probe`,
  `docs/ffi-v1.9.md` "The disc probe", 2026-10-21; its own sources under "House code copied in"):
  the IP.BIN at the first sector of the boot track starts with the 16 bytes "SEGA SEGAKATANA "
  (trailing space; `ipbin::HARDWARE_ID`). Source: Comstedt's ip0000.bin.html (the hardware id
  field). The boot track is the first high-density data track, observed as track 3 at LBA 45000
  in all nine exit and spare images (2026-10-21, `--tracks`). A GD-ROM CHD's track metadata tag
  is CHGD (all nine).
- **`HD_LBA` = 45000, where the high-density area starts** (out of Provisional 2026-10-21). Basis,
  two observations: in all nine exit and spare CHDs' own track tables (`--tracks`, the CHGD
  metadata) tracks 1-2 total exactly 45000 frames (600 + 44400; 450 + 44550 in seven; 5574 +
  39426) and the boot data track 3 starts there; and a title's first disc read asks LBA 45016 =
  45000 + 16, the volume descriptor's sector. Used for `.cue` and `.chd`; a `.gdi` states its
  LBAs itself.
- The `.gdi` format: plain text, read from the files themselves (count; then number, LBA, type
  4 data / 0 audio, sector size, file, offset).
- **The GD-ROM `.cue` layout is not observed** (recorded 2026-10-21). `disc::cue` reads
  `REM SINGLE-DENSITY AREA` / `REM HIGH-DENSITY AREA` comments and places each track at its
  `INDEX 01` (the CUE sheet's generic `FILE`/`TRACK`/`INDEX` syntax). That layout came in with M0
  without a logged source; all nine exit and spare images are CHDs, so no real GD-ROM `.cue` has
  been seen. Its basis now is basket's shared disc-probe fixtures (rebuilt at basket 4f7b3f1 with
  area comments, INDEX 01 and sync headers). If a real `.cue` turns up, it is checked against this
  and recorded here; the CHD path is the one the titles exercise.
- **The nine exit and spare CHDs' track metadata** (observed 2026-10-21, `--tracks`, metadata
  only): every track, audio included, has `PREGAP:0` and `PGTYPE:MODE1` (no stored pregap, no
  `VAUDIO`); tracks 1 and 2 total 45000 frames (track 2 `FRAMES` 39426-44550, its `PAD` the rest);
  track 3 is MODE1_RAW at LBA 45000. Basket's `dreamcast-gd.chd` (4f7b3f1) agrees. Nothing here
  speaks to CD CHDs' `PGTYPE:VAUDIO` or to a `.gdi`'s audio track.
- **chdman's GD-ROM layout** (observed from chdman 0.251's output on our own hello.gdi): a CHGD
  metadata entry per track; each track's frames start on a multiple of 4; track 2 is stretched to
  reach the high-density area (FRAMES:44936 from a 64-frame track at LBA 64).
- **Determined by testing.** What no allowed document gives (the vector IP.BIN's code calls at
  8C0000E0h, the GD-ROM command blocks and CHECK_COMMAND's extended status, Holly's interrupt
  bits, the G2 and channel-2 DMA registers, the TA's packet formats, texture layouts and VQ, the
  Maple frames' byte order in memory, the AICA's channel and interrupt registers) was determined
  by testing: tracing titles at runtime under the rules above, varying values, and checking our
  own programs. Each such fact is recorded as a hypothesis or a provisional choice where the code
  uses it, and a format is called settled only when two titles agree under one interpretation.
  The texture and TA format tests (the pvrtest TA census, the 16-bit encodings by smoothness, the
  size-matched control, the binary-like filter, the bit-26 layout test, the CLUT test; 2026-10-20
  and 2026-10-21) were written down before they ran, measured counts only from fixed candidate
  lists, and never tuned a title to look right; their code is in `orange-test`, their controls'
  outputs in `docs/data/`. Candidate pictures from commercial discs were never committed.

### Candidate values (ours, from runtime behaviour; not from any dump)

| Constant | Value | Basis |
|---|---|---|
| `boot::FACTORY_SYSINFO` (the factory block SYSINFO_INIT copies to 8C000068h; the boot leaves it in place) | FFh except offset 8-9 = "00" (3030h) | **Grandfathered 2026-10-28:** a value seen at runtime before register stepping was ruled out; confirmed exact by value variation (FFFFh and 3031h stop the title that reads 8C000070h; 3030h runs it); not to be extended by the same method. An allowed document that gives it will be cited here. |
| `pvr::PVR_ID` (A05F8000h, read only) | 17FD11DBh | **Grandfathered 2026-10-28:** a register value at a title's ID check, seen before register stepping was ruled out; confirmed exact by value variation (0 and 17FD11DAh stop the titles that check it before their first disc read; 17FD11DBh runs them); not to be extended by the same method. An allowed document that gives it will be cited here. |
| `pvr::PVR_REVISION` (A05F8004h, read only) | 11h | 1 and 10h halt the titles that check it; 11h runs them; 12h runs them alike. 11h is required; whether every higher value is accepted is unknown |
| `boot::FACTORY_SYSINFO_AT` | 1A056h in our flash | placed so that a direct flash read at 1A05Eh (2 bytes) and the word at 8C000070h are the same field (an inference, not confirmed) |

### Provisional

- The ISO9660 extent convention on a GD-ROM (LBA or FAD): detected at run time from the root
  directory's own record, so either works.
- The register state at the boot entry: SR = MD | BL | IMASK 15, R15 = 8D000000h, FPSCR = the
  manual's reset value 00040001h. Ours, not the boot ROM's.
- The peripheral clock Pφ = CPU/4 (50 MHz): the boot ROM sets FRQCR, our HLE boot does not.
- DMAC auto-request transfers complete at once (the data is right; the time a transfer takes is not
  modelled).
- FSCA and FSRRA follow the SH-4A manual. Their result bits are ours (correctly rounded sin, cos
  and 1/sqrt): the manual only bounds the hardware's error at 2^-21.
- The AICA's ARM runs at 1/8 of the SH-4's clock.
- The AICA timers' rate: `aica::intc::TIMER_TICK_ARM_CYCLES` = 567 ARM cycles per count, i.e. one
  count per sample at 44.1 kHz on the provisional ARM clock. No allowed source read gives it. The
  one place to change it; deterministic (counted in ARM cycles).

### The AICA model (M5): our provisional choices

`orange-core/src/aica/channel.rs` holds the hypotheses (64 channels x 80h; the on bit, the format,
the address, the loop, the pitch, pan, level and attenuation; the select, loop-wrap and position
registers). **Our choices, each provisional until a source or a listening pass settles it:**

- The SH-4's 00700000h+x and the ARM's 00800000h+x are one register x, for the channel area and
  0280Ch-02817h only.
- `BASE_RATE` 44,100 samples a second at pitch 0; the rate is BASE_RATE x 2^octave x
  (1 + fraction/2048).
- Formats 0 and 1 are signed PCM16 (little-endian) and signed PCM8; 2-3 (4-bit ADPCM) sound silent.
- Every channel loops from the loop end to the loop start; a loop end of 0 does not loop.
- Gain: linear, (255 - attenuation)/255 x level/15. Pan: bits 3-0 how far toward one side, bit 4
  which side, **1Fh = left only, 0Fh = right only (the side unverified)**.
- 02810h bit 15 is set when the loop wraps and cleared by the read; its other bits read 0.
- Start on +00h bit 14 rising (position 0), stop on it falling; no envelope (the five-word block is
  kept, not modelled).
- Output: 48 kHz, made against the SH-4's clock (800.8 frames a field), mixed by summing and
  clamping to 16 bits.
- A listening pass of aicatest's FLAC (2026-10-21): the tones clean, the intervals right, the pan
  sides as built. **This checks the model against our own choices, not against hardware**; no
  audio golden comes from it.
- A listening pass of SA2's first 2400 fields (2026-10-28): recognisable, the pitch right, the
  loops OK. It supports BASE_RATE and the pitch law, the loop and the gain/pan scales to an ear's
  resolution (no hardware capture), and says nothing about the envelope (unmodelled) or ADPCM
  (silent). The same render is pinned as an interim audio golden (`titles.rs`
  `sa2_sound_2400_fields_interim_no_envelope`); it moves whenever any choice above changes, and
  each move gets a new listening pass.

### No register stepping (2026-10-28)

On a title the PC ring records PCs only: SR and R0-R15 are kept only when
`Dreamcast::own_program()` holds (no disc, or IP.BIN with `orange-mkdisc`'s maker "ORANGE
HOMEBREW" and product "T-ORANGE"). This is a check in orange-core, not a flag, and the gate
`boot.rs` `registers_only_on_our_own_programs` tests it. `--regs-at` records nothing on a title,
and the CLI refuses it there. Value variation is run-only: `--gd-word2 N`, `--pvr-reg 5F8000=V`,
`--sysinfo8 V` (with `--reg-read`, `--flash-write`). The exception log (code, PC, VBR) stays:
events at locations. Every fact that had rested on stepping registers was withdrawn that day and
either restated from location, data or value-variation facts, or dropped; `PARTITION_HEADER` was
deleted, and `PVR_ID` and `FACTORY_SYSINFO` are kept (above).

## Our own constructs

- `HLE_TRAP` = FFFDh: the software manual names H'FFFD as *the* undefined instruction (5.6: it
  raises the general or slot illegal-instruction exception; "operation is not guaranteed if an
  undefined code other than H'FFFD is decoded"; 7.4). It lives only in our ROM image. The boot ROM
  area holds our image (`boot::rom`); the syscall stubs are `HLE_TRAP; RTS; NOP` in the syscall
  area.
- Our IP.BIN (`orange-mkdisc`): the meta fields with our own names ("ORANGE HOMEBREW", "T-ORANGE")
  and a three-instruction bootstrap at 300h. No Sega code.
- The mailbox at 8CFF0000h (`OTTY`) and the SCIF TTY: our programs' protocol.
- Our crt0 sets FPSCR = 00080000h (PR = 1, round to nearest) because GCC's `-m4` code assumes
  PR = 1 at every call and toggles it with XOR around single-precision code (observed from its
  output). Our asm that needs single precision wraps itself in `ORT_SINGLE_BEGIN/END`.

## House code copied in

- **`orange-core/src/state.rs`** is Mango's `mango-core/src/state.rs` (github.com/0x000NULL/mango,
  ours) at commit 9d84768c77d0a3b2cf3854bbcd4db7df4fbad8b3, copied whole with its test on
  2026-10-21 (M4 states). Changes: the header comment, the magic `ORNGCORE`, `VERSION` 1, a
  32-byte disc identity (`GAME_ID`) in place of Mango's six bytes, and `Field` for `f32` (its bits)
  and for `BTreeMap`/`HashMap` (key order, so a state's bytes never depend on a hash seed). The
  copied ARM core (`aica/arm/cpu/regs.rs`) gains one `fields!` line for its registers, an addition
  that changes none of its API.
- **`orange-core/src/aica/arm/`** is Pear's `pear-arm` (github.com/0x000NULL/pear, MIT, ours) at
  commit 03b8cfafcea478d68665b3086151523885ebd13a, copied whole with its tests on 2026-10-18 (the
  AICA's ARM pulled forward into M2). Changes: the `crate::` paths, the serde derives dropped, and
  `Arch::V3` (the decode maps BX, the halfword transfers and the long multiplies to Undefined;
  `step` clears the T bit after every instruction). Pear's own sources for the core (GBATEK, via
  Strawberry) are Pear's record.
- **`orange-core/src/sh4/softfloat.rs`** is Mango's `cpu/softfloat.rs` (written from the PowerPC
  PEM and checked against Berkeley TestFloat), copied unchanged except for `sqrt`, added here.
- **`scripts/fetch-tests.sh`** is Mango's script, with the SH-4's operations and modes.
- **The disc probe, `fb_orange_probe`** (2026-10-21). The rule is basket's `docs/DISC-PROBE.md`:
  every container, the track-3 boot rule, CHGD and the legacy CHGT deciding a CHD from its
  metadata, the caps, read errors apart from "not recognised". House code reused: Kumquat's
  `kumquat-ffi` (`FbFile`, `FbStatus`, the callback reader, `put_str`, MIT, ours); the launcher's
  `probe.rs` (0x000NULL/fruit-basket-launcher, MIT, ours) for the CHD header fields the caps are
  checked from (v3/v4/v5 hunk count, hunk size, map length) and the cap values. The CHD tag names
  as the `chd` crate 0.3.4 defines them (`src/metadata.rs`: `CHGT` "legacy GD-ROM metadata",
  `CHGD`). The signature's own source is under "Facts observed" (ip0000.bin.html; track 3 at LBA
  45000). The `game_id` rule follows Peach's v1.8 rule (a) (house doc); the area bits reuse Peach's
  values for U, J and E. Nothing from an emulator.

## Third-party crates and tools

| Crate / tool | Version | Licence | Where |
|---|---|---|---|
| chd (chd-rs) | 0.3.4 | BSD-3-Clause | orange-core, feature `chd` (default): `disc::chd`. Its dependencies are listed by `cargo tree`; Kumquat's CLEAN-ROOM records the same set (claxon Apache-2.0, lzma-rs-perf-exp MIT, ruzstd MIT, flate2 + zlib-rs MIT/Apache-2.0/Zlib, crc, bitreader, arrayvec, num-traits/num-derive, text_io, byteorder, cfg-if, twox-hash MIT, simd-adler32 MIT, adler2) |
| Debian `gcc-sh4-linux-gnu` 12.2.0-13, `binutils-sh4-linux-gnu` (pinned image + snapshot, `scripts/rom-toolchain-pin.txt`) | | GPL-3.0+ (the tools); libgcc carries the GCC Runtime Library Exception | builds `tests/roms`; `-nostdlib`, our own crt0 and runtime |
| png | 0.18 | MIT OR Apache-2.0 | orange-test: `--shot` writes the scan-out as a PNG |
| Debian `mame-tools` (`chdman` 0.251), same pin | | GPL-2.0+ (the binary is run, its source is never read) | makes `tests/roms/bin/*/*.chd` from our own `.gdi` |

## Test suites

| Suite | Licence | Status |
|---|---|---|
| TestFloat/SoftFloat 3e (Berkeley) | BSD-3-Clause | approved 2026-10-18; used from M1 for the FPU |
| SingleStepTests/ARM7TDMI | MIT; generated from NanoBoyAdvance (a GBA emulator), per its README | approved 2026-10-18 (Pear precedent); used at M5 for the AICA's ARM |
| SingleStepTests/sh4 | MIT, but "made from Reicast's interpreter" (its description and README) | **rejected**: derived from a Dreamcast emulator |
| our own programs (`tests/roms`) | MIT | M0 on |
| basket's shared disc-probe set (`testdata/disc-probe`, copied byte for byte at basket 4f7b3f1 into `orange-ffi/tests/disc-probe`) | MIT, synthetic (built by the launcher's code, no bytes from any disc; its README) | 2026-10-21; `orange-ffi/tests/probe.rs` |

## Exposures

- 2026-10-18: SingleStepTests/sh4: the repository's metadata (description, licence, dates), its
  file list and the first 60 lines of README.md (which include one sample of the JSON format), read
  to judge provenance. No test data was downloaded; no code was read.
- 2026-10-18: secondary sources on Comstedt's method (thedreamcastjunkyard.co.uk "History of
  Independent Dreamcast Development", 2018; cadcdev.sourceforge.net KallistiOS "scene" page;
  scummvm.org news 2002-02-03), read for the provenance note only. The KallistiOS page is a history
  page, not its code or headers.
- 2026-10-20: diagnostic output from a test run was saved by a wrong shell redirect to an
  unintended local file. It was deleted at once and none of it is in git; since then every run
  that can print a listing writes to a file with stderr beside it and reports only counts.
- 2026-10-20: CN101536526B (original assignee ATI Technologies ULC, now Onesta IP LLC; US family
  member US9418450B2; priority 2006-08-31): **not an allowed source** (not Sega,
  VideoLogic/Imagination, NEC or Yamaha), and not off-limits either. Read: Google Patents search
  snippets, one page's summary of CN101536526B and of US7116335B2's description. Taken from it
  before its assignee was checked: one generic sentence (PowerVR's VQ; codebook entries are pixel
  blocks, "typically 2x2 or larger"), which put the 2x2-block VQ into the candidate list. The
  candidate stands on observation alone; the patent is not cited. The bounded search for an
  allowed VQ source (2026-10-20) returned only search-result snippets: later texture compression
  patents (US9418450 and its family) citing PowerVR's VQ as prior art, and US7242811B2
  (Imagination) by title only. None was opened.
- 2026-10-20: an off-limits source in a search summary. A web search for an allowed patent on the
  vertex colour forms returned, among patent results, a KallistiOS documentation page, and the
  search tool's summary quoted two sentences of it (the offset colour as an additive per-vertex
  term). The page was not opened; nothing from it is used. The colour-form hypothesis and its code
  were written before the search, and the offset colour stays unused. When it is implemented, its
  meaning must come from an allowed patent or from observation alone, cited as such; nothing from
  that snippet is used, and it is no tiebreaker.
- 2026-10-21 (clean-room audit): **a violation.** A diagnostic option, `--find-word` (added
  2026-10-20, removed 2026-10-21), searched memory for address-holding words and matched the
  instructions that load them, which decoded game code against the rules then in force. Every
  finding made with it was withdrawn; a fact may return only if re-found from scratch by runtime
  observation, and this record will say so.
- 2026-10-21 (clean-room audit): **earlier decodings.** From 2026-10-18 to 2026-10-20 the
  diagnostics displayed executed instructions (the PC ring's opcode column, `--watch`'s "next ops",
  `--trace`'s last unimplemented opcode), before decoding executed title code was ruled to count
  as reading it. All three outputs were removed on 2026-10-21; every fact that rested on them was
  removed, or rechecked with watches alone and kept only where the recheck confirmed it.
- 2026-10-28 (the ADPCM search): two search summaries added the search tool's own background,
  naming no source ("SCSP" as the Saturn's sound chip, "commonly documented as a 4-bit ADPCM
  format"). This isn't a source, and nothing is taken from it.

## Queue (listed, not read)

- The Sega engineers' GD-ROM presentation linked from Comstedt's GD-ROM page: Sega material,
  off-limits.
