# Contributing to Orange

Orange is a from-scratch Sega Dreamcast emulator in Rust, Fruit Basket No. 12. Its siblings share
its layout: Mango, Starfruit and Kumquat were the templates for the workspace, the test harness,
CI, the docs, releases, the FFI, the frontend, PGO and benchmarking, and Pear's ARM7TDMI core
(`pear-arm`) is where the AICA's ARM starts. No sibling has an SH-4 or a PowerVR, so those are
written fresh. `docs/COMPAT.md` lists every test program and title with its result;
`docs/CLEAN-ROOM.md` records the sources, crates, tools and exposures.

Decisions so far: straight to v1.0, no public v0.x. GPU rendering through wgpu, with `orange-sw`
as the hashed reference and a real fallback; native 1x plus an upscale setting (desktop 2x/3x/4x,
phones 2x), goldens at 1x. A Cranelift JIT on desktop and Android only if M6's measurement shows
the cached interpreter misses the speed gate; iOS runs the cached interpreter. No VMU minigames,
no modem or broadband adapter.

## Ground rules

- **Clean room.** Orange is written from Hitachi/Renesas's SH-4 software manual and SH7750
  hardware manual, ARM's ARM7DI datasheet and ARM Architecture Reference Manual (v3/v4), the T13
  ATA/ATAPI documents, US patents assigned to Sega, VideoLogic/Imagination, NEC and Yamaha on the
  Dreamcast hardware (body text and figures only, no SDK-derived appendices, found through the
  patent offices, never through emulator wikis), Marcus Comstedt's pages (mc.pp.se/dc, per page,
  for hardware and protocol behaviour only), licence-clean test suites, house code from the other
  fruits, and crates with recorded licences. Each source is logged in `docs/CLEAN-ROOM.md`.
- **Off-limits** (no source, no diffs, no docs): Flycast/Reicast, Redream, lxdream, Demul, nullDC,
  Makaron, Chankast and every other Dreamcast or Naomi emulator; emulation-based AICA/SCSP players
  and their docs; KallistiOS (never read, never linked); dreamcast.wiki; Neill Corlett's AICA/SCSP
  notes; the Katana SDK, the Dreamcast WinCE SDK, Sega's hardware manuals (Dreamcast, Saturn, the
  SCSP manual) and anything derived from them. A contribution derived from any of them cannot be
  accepted.
- **Observing titles.** What a title does at runtime may be traced (registers polled, values
  awaited, bus traffic, PCs as locations) and is recorded as a hypothesis where the code uses it.
  A title's instructions are never decoded, its registers are never stepped to reconstruct what
  an instruction does, and nothing (code, tables, data) is ever copied from a disc. The rules are
  in `docs/CLEAN-ROOM.md`.
- **Disc images only; no BIOS, no flash, ever.** `.gdi`, `.chd`, `.cue` (`.m3u` for multi-disc),
  streamed, never loaded whole. `.cdi` is deferred until an independent specification exists. The
  boot is HLE: IP.BIN, the boot ROM's state, 1ST_READ.BIN at 8C010000h, then IP.BIN's own
  bootstrap. The boot ROM area is our own MIT image of trapping syscall stubs; GD-ROM syscalls sit
  on the low-level drive model. A clean-room public-domain font for ROMFONT; a synthesized flash.
  No boot-ROM menus.
- **Two renderers.** `orange-sw` (CPU, 1x, exact, threaded per tile) is the source of every hashed
  golden and the CI renderer. `orange-gpu` (wgpu) is checked against it by PSNR on real GPUs, never
  hashed. Frames reach the frontend and the FFI as RGBA through a one-frame-deferred readback.
- **CPU engines.** The interpreter (the reference), the cached interpreter (iOS's engine), and the
  Cranelift JIT only if M6's ceiling experiment says the cached interpreter can't make the gate.
  `JIT_CHECK=1` compares every block against the interpreter. Measure a ceiling before building
  speed work.
- **Gates are gates.** A milestone is done only when its gate passes headless through
  `cargo test`. Never weaken, skip or special-case a test. Regressions block.
- **Goldens are pinned only after review** of a contact sheet of the PNGs; audio goldens only
  after a listening pass. PNGs and audio from commercial discs are never committed.
- **Discs are never committed.** `ORANGE_TESTS_DIR` holds the test data (`scripts/fetch-tests.sh`);
  `ORANGE_ROMS` points at your own copies of the titles in `docs/COMPAT.md` (sha1s in a `MANIFEST`
  beside them). Orange reads them and never writes beside them; tests that need them skip when the
  variable is unset. Run title tests one at a time.
- **Branding.** The Orange set lives in `docs/branding/` (read its README.txt first): ten
  segments, four red pips; red only ever the seeds; the `-small` marks below 32 px. The names and
  marks are not MIT-licensed (see `NOTICE`).
- **Commits** are signed. Any change to Orange's C ABI is a new CORE-ABI revision.

## Layout

```
orange-core/       no GPU dependency
  sh4/             the SH-4: registers and banks, the integer interpreter (mod.rs), fpu.rs and
                   softfloat.rs (the FPU on the manual's models: PR/SZ/FR, FIPR, FTRV, FSCA,
                   FSRRA), mmu.rs (the CCN registers, UTLB/ITLB, store queues, OC RAM)
  onchip.rs        TMU, INTC, RTC, DMAC; the rest a register file
  bus.rs           the memory map, the SCIF (our TTY), DMAC transfers, channel-2 DMA
  holly/           interrupts, the G2 DMA
  pvr/             the PVR registers, scan-out, the TA (ta.rs: packets, lists)
  aica/            arm/ (from pear-arm, gated to ARMv3), intc.rs (interrupts and timers),
                   channel.rs (the channels and the 48 kHz mixer)
  maple/           the Maple DMA, controllers, the VMU image
  disc/            gdi.rs, cue.rs, chd.rs (feature `chd`), m3u.rs, iso9660.rs, ipbin.rs
  boot/            the HLE boot and syscalls, rom.rs (our MIT boot-ROM image), flash synthesis
  state.rs         save states (Mango's framework)
orange-sw/         the reference renderer (ISP/TSP per 32x32 tile, threaded), texture.rs
orange-gpu/        the wgpu renderer (M3); a stub until then
orange-jit/        the Cranelift JIT (M6, only if needed); a stub
orange-test/       lib + CLI `orange-test` (exit 0/1/2) + `orange-mkdisc`; the gates in tests/
orange-frontend/   bin `orange` (headless today; the window arrives at M4, on basket v0.6.0)
orange-ffi/        rlib for the apps: fb_orange_*, CORE-ABI v1.9 (docs/ffi-v1.9.md)
tests/roms/        our MIT programs (hello, cputest, bench, aicatest, fbtest) and common/ (crt0.S,
                   dc.ld, ort.c/.h: the SCIF TTY, the mailbox at 8CFF0000h); built images +
                   MANIFEST committed in tests/roms/bin/<name>/
scripts/           fetch-tests.sh (+ fetch-tests-docker.sh), build-test-roms.sh, rom-compile.sh,
                   title-probes.sh (title probes against floors in title-probes.txt)
```

Workspace: edition 2024, rust-version 1.89, release = thin LTO, `dist` profile = fat LTO (every
shipped binary and speed number). GCC 12 `-m4` traps in our programs: code assumes FPSCR.PR = 1
(crt0 sets it), a C access to a misaligned address is split into aligned ones (use asm), and it
has branched on a stale T bit across calls (keep verdict logic in a `noipa` function; load polled
flags with asm).

## Commands

```sh
sh scripts/fetch-tests.sh tools/tests      # TestFloat 3e vectors (Linux; Windows: fetch-tests-docker.sh)
export ORANGE_TESTS_DIR=$PWD/tools/tests
cargo test --workspace
cargo run --release -p orange-test -- tests/roms/bin/hello/hello.gdi --frames 10 --tty --trace
cargo run --release -p orange-frontend -- --headless --frames 10 --tty <disc>
bash scripts/build-test-roms.sh            # after editing tests/roms or mkdisc.rs (Docker); commit tests/roms/bin
```

`ORANGE_TESTS_REQUIRED=1` turns the "ORANGE_TESTS_DIR unset" skip into a failure (CI sets it).
`ORANGE_MKDISC` runs `orange-mkdisc` another way for `build-test-roms.sh` (for example a cargo
container on a host without Rust). The Hitachi manuals are kept in `tools/ref` (gitignored, with
text copies).

## Shared docs

The fruit-basket repository's `docs/` (ECOSYSTEM, LAUNCHER-CONTRACT, RELEASING, DEPS, DISC-PROBE)
cover re-pins, releases, launcher flags and the disc probe. basket-* crates are used at tag v0.6.0
and never edited from here. CORE-ABI is defined in the fruit-basket-ios repository's
`docs/CORE-ABI.md`; Orange's revision is v1.9 (Peach's v1.8 came first and adds `FB_ERR_IO`). The
launcher's `ext` for Orange (`.gdi .chd .cue`) overlaps Fig, Kumquat and Pomegranate on
`.chd`/`.cue`; the launcher's disc probe tells a Dreamcast disc by its IP.BIN.

## CI

`.github/workflows/ci.yml` runs on GitHub-hosted runners on every push and pull request. It builds
the TestFloat vectors (cached between runs), runs `cargo test --workspace` in debug and release
with `ORANGE_TESTS_REQUIRED=1`, builds orange-ffi for aarch64-apple-ios(-sim), and checks
orange-ffi and orange-core's tests for aarch64-linux-android. It has no discs and no GPU: title
tests skip, and the software renderer is the one tested. It does not build tests/roms: the images
are committed and checked against their MANIFEST.
