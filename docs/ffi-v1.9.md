# Orange's C ABI for the apps, CORE-ABI v1.9 (`orange-ffi`, prefix `fb_orange_`)

Status: **draft**, M7. CORE-ABI **v1.9** (2026-10-21; Peach's v1.8 came first).
The disc probe (below) is approved and built. **Parts 1 and 2 are a DRAFT of 2026-10-21, reviewed
(2026-10-21), sent to the iOS and Android apps for early comment, not for
freeze.** It freezes only once M4's states, VMU and flash and the clock and region are in, so one
revision carries everything. Until then it is implemented on the branch
`m7-ffi`, gated on hello, cputest and fbtest, and stays a branch. Types are CORE-ABI's: `FbFile` (v1.3) and `FbStatus`, with v1.8's
`FB_ERR_IO` (7: the disc couldn't be read).

Orange (Sega Dreamcast, No. 12, `fb_orange_`) on fruit-basket-ios `docs/CORE-ABI.md` (v1.6),
Mango's v1.7 (`..\mangosteen\docs\ffi-v1.7.md`) and Peach's v1.8 (`..\peach\docs\ffi-v1.8.md`,
frozen). **v1.9 reuses what they define and redefines none of it:** v1.0 and v1.1 whole; of v1.3
the disc and pad calls; of v1.7 only `set_axes`' axis numbering (axes 4 and 5 the triggers, item
2), as v1.8 takes it; of v1.8 only `FB_ERR_IO`. What is new is three core-specific calls:
`probe` (built), `game_id` and `title`.

This step (M7, scoped 2026-10-21) is create, frames, input and audio on
our own MIT programs. **The VMU, states, rumble, the flash (console settings), the clock and the
GPU renderer are not in this draft:** each is named under "Not in this draft" with the revision
it waits for, so the apps see the whole shape before anything freezes.

## 1. Mapping onto v1.0, v1.1 and v1.3

`abi_minor()` returns **9**. Orange implements v1.0 and v1.1, **none of v1.2** (one screen, no
touch, no lid), **none of v1.4** (a game is one disc's files), **none of v1.5** (no C buttons,
paks or expansion), **none of v1.6** (no memory stick), **none of v1.7's calls** (only its axis
numbering), of v1.3: `FbFile`, `create_disc`, `set_disc`, `disc_id`, `FB_DISPLAY_ASPECT_4_3`,
input bits 12-13, `set_pad`, `set_axes`, `pad_analog` (not `rumble` and not `card_*` in this
draft), and of v1.8: `FB_ERR_IO`.

| Call | Orange |
|---|---|
| `create` | **`FB_ERR_ROM` always** (Peach's rule): every Dreamcast program, ours included, is a disc. `bios` is never read: no BIOS and no flash, ever; the boot is HLE |
| `create_disc` | `files[0]` is a **`.gdi`**, a **`.cue`** (their track files in `files[1..count]`, matched by name as the probe matches them) or a **`.chd`**, told by content as the probe tells them. **v1.3's disc rules** (the array and names only for the call; `ctx` and `read` valid until `destroy` or a `set_disc` that replaces the disc returns; reads only inside `fb_orange_` calls, on their thread; streamed, never loaded whole; a read error is a disc error to the game). NULL and `FB_ERR_ROM` for a readable image that is not a Dreamcast disc (the probe's test); NULL and **`FB_ERR_IO`** when it can't be read (v1.8's cases, word for word: a failing or short `read` inside the file, a file the sheet names not given, a CHD that can't be opened or is past DISC-PROBE's caps). A `.m3u` is the app's: it passes one disc's files, and the next disc through `set_disc`. The HLE boot runs IP.BIN, then 1ST_READ.BIN |
| `set_disc` | v1.3's swap: the drive reports its lid open for 60 fields, then closed on the new disc. `count` 0 opens the lid. **Rule (c)** decides which discs it takes; another set is `FB_ERR_ROM`, an unreadable disc `FB_ERR_IO`; either changes nothing |
| `disc_id` | ASCII `[a-z0-9_-]`, at most 48 bytes, Peach's shape: `<game_id>-<disc>-v<version>`. `<disc>` is the x of IP.BIN's device information "GD-ROMx/y" (offset 20h, ip0000.bin.html), 1 or 2 digits, or `0` when it doesn't read so; `<version>` the four digits of the version "Vn.nnn" (4Ah), or `0000`. Apps keep states per `disc_id` |
| `FbInfo` | **640 x 480**, NTSC: `fps_num` **20000000**, `fps_den` **333667** (59.9400 Hz: the SH-4's 200 MHz over Orange's field of 3,336,670 cycles, `orange-core` `CYCLES_PER_FIELD`); 48000 Hz; **4 ports**. PAL and VGA timing are not modelled (COMPAT records it) |
| `FbDisplay` | base 640 x 480, max **640 x 480**, `tv_par` 1/1, flags `FB_DISPLAY_VARIABLE_SIZE \| FB_DISPLAY_ASPECT_4_3`: every frame fills 4:3 |
| `frame_size` | the frame buffer as the game programs it (FB_R_SIZE's words and lines, FB_R_CTRL's colour mode, pvr.html; an interlaced screen's two fields woven, as `scan_out` does): 320 or 640 wide, 240 or 480 high in practice; anything larger is cropped to 640 x 480. With the display disabled, the picture is the border colour at the last size |
| `framebuffer` | RGBA8888 of `frame_size`, A = 255, the field just run, from **orange-sw** (the hashed reference renderer). The pointer never moves (allocated at max) |
| input mask | ports 0-3, **by position** (the Dreamcast pad: A south, B east, X west, Y north): **B (south, bit 1) = A; A (east, bit 0) = B; Y (west, bit 11) = X; X (north, bit 10) = Y**; Start (3); the D-pad (4-7); **L2, R2 (bits 12, 13) = the triggers** (rule (a)). Select, L and R (bits 8, 9) and bits 14-20 are ignored: the pad has no Select and no bumpers |
| `set_pad` | `FB_PAD_NONE` unplugs; any other kind plugs in **the standard controller** (Comstedt's controller.html: the condition's buttons, the stick and the two triggers). Default: port 0 in, 1-3 out. A host input |
| `set_axes` | LX, LY = **the stick** (-32768..32767, Y positive down, mapped to 0..255 with 128 at rest; no dead zone: the app's); axes 4, 5 = **L, R, the analog triggers** (v1.7's numbering: 0 released .. 32767 fully down, mapped to 0..255). RX, RY ignored. `count` below 6: the missing axes at rest (stick centred, triggers released); never an error |
| `pad_analog` | true for a plugged-in controller |
| `audio_read` | 48 kHz stereo, paced by emulated time (800.8 frames a field). **In this draft: silence** (the AICA's output is M5); the pace is real, so the apps' audio path and test 3 run unchanged when sound arrives |
| `sram_*` | **size 0 in this draft**: nothing is saved yet (the flash and the VMU, "Not in this draft"). `sram_write` is `FB_ERR_SAVE` |
| `state_*` | **`FB_ERR_STATE` in this draft** for save and load: Orange's state format is M4's. Apps hide states for Orange until a revision adds them |
| `reset` | a power-on with the same disc; host inputs stay |

## 2. v1.9

### Additions

```c
// Identity, snprintf style as Durian's game_id (full length returned, out may be NULL when cap
// is 0, NULL core 0). The same rules as fb_orange_probe's fields (below): game_id from IP.BIN's
// product number, title its software name, trimmed, always valid UTF-8 (a byte outside printable
// ASCII becomes U+FFFD, Peach's rule).
size_t   fb_orange_game_id(const FbCore* core, char* out, size_t cap);
size_t   fb_orange_title(const FbCore* core, char* out, size_t cap);

// fb_orange_probe: below, unchanged.
```

No new types and no new status. `FbStatus`, `FbFile`, `FbDisplay`, `FbPadKind` and
`FB_DISPLAY_ASPECT_4_3` are the shared ones, as `gen-header.sh` and fbcore's asserts take them.

### Rules

- **(a) The triggers.** The Dreamcast's L and R are analog and have no click. The core reads
  **travel = max(axis, full if the bit is set)**: axis 4 / bit 12 is L, axis 5 / bit 13 is R. A
  set bit with the axis at 0 (a trigger with no analog, a keyboard, an on-screen button) is full
  travel. The apps send the bits they already send for the triggers (v1.3's L2/R2) and v1.7's
  axes; no threshold is needed, since there is no click to derive.
- **(b) One renderer in this draft, on the CPU.** orange-sw draws every frame: per 32x32 tile, on
  worker threads the core owns. They never call into the app and never touch the core's state
  outside the core's calls; **on Apple platforms they ask for QoS user-interactive** (Pear's and
  Peach's rule); `destroy` joins them. The core stays single-threaded to the app and may move
  between threads between calls, never used from two at once. The wgpu renderer (M3) comes with
  a later revision (below), on v1.7's shapes.
- **(c) A set, for `set_disc`** (Resident Evil Code: Veronica's two discs), Peach's rule (g) on
  the Dreamcast's fields: a readable Dreamcast disc with the **same maker id** (IP.BIN 10h) and,
  where both device fields read as "GD-ROMx/y", the **same y**. Product numbers are not compared.
  Observed against RE:CV's two discs in `ORANGE_ROMS` at implementation; if they don't meet it,
  the rule is amended here before the freeze, not loosened later.
- **(d) Host inputs** (the masks, the axes, pad kinds) survive `reset`, as v1.2 rule (d).
- **(e) No JIT on mobile** (v1.5/v1.6 rule (e)): the interpreter on both apps in this draft.
  The decision of 2026-10-18 allows a Cranelift JIT on Android only if M6 shows the cached
  interpreter misses the gate; that would be a later revision on v1.7's `set_jit` shape. Phone
  rows that miss full speed are documented "runs slow".
- **Not in this draft** (each a later revision of this document, before or after the freeze as
  decided):
  - **States** (M4): Orange's own format, without the disc or the VMUs; then v1.0 test 4.
  - **The VMU** (M4): `card_*` with slot = port, each controller's first VMU, its image size
    from an allowed source at M4; the LCD and the clock are later still. No VMU minigames
    (out of scope).
  - **The flash** (M4): the console's settings, one per console (Mango's and Peach's "one per
    console" `sram_*`), our synthesized layout only; never a dumped flash.
  - **Rumble** (M4): v1.3 `rumble` for the Puru Puru pack.
  - **The clock** (`set_rtc`, Peach's contract) when the RTC is modelled from an allowed source.
  - **The region** (Peach's `set_region` shape) with the flash.
  - **The GPU renderer and its scale** (M3): v1.7 items 1's calls under `fb_orange_`, the
    framebuffer then one field late (v1.7 rule (b)'s readback).
  - The modem, broadband, keyboard, mouse, light gun, fishing rod, microphone: none.

### Tests

`orange-ffi/tests/abi.rs` on Windows and Linux (CI), our MIT programs only (`tests/roms/bin`):
- v1.0's list through `create_disc` and a read callback: NULL safety for every call; 120 frames;
  **the audio pace** (48000 ± 2% frames per emulated second, of silence); garbage disc ->
  `FB_ERR_ROM`; a failing `read`, a missing track file and basket's read-error fixtures ->
  `FB_ERR_IO`; `create` -> `FB_ERR_ROM`; `state_save`/`state_load` -> `FB_ERR_STATE`; `sram_size`
  0 and `sram_write` `FB_ERR_SAVE`;
- `.gdi`, `.cue` and `.chd` builds of the same program give the same frames;
- the input: a mask and axes set through the ABI read back as the Maple condition the program
  gets (buttons, stick, triggers; rule (a)'s bit-without-axis case; `count` 4);
- `set_pad` NONE answers no device; `set_disc` with two of our discs (rule (c): another maker id
  refused, the lid's 60 fields);
- `disc_id`'s alphabet and length, `game_id`, `title` (one with a non-ASCII byte) and `probe` on
  our discs, all agreeing;
- `aarch64-apple-ios(-sim)` builds and the `aarch64-linux-android` check, as CI already runs.

**The golden** must show a picture, not a blank (the point made on Peach's hello).
`hello` and `cputest` draw nothing (TTY only), and the TA is not settled (pvrtest is parked), so
the draft proposes a new MIT program, **`fbtest`**: it writes a fixed pattern straight into
the frame buffer and sets FB_R_CTRL, FB_R_SIZE and FB_R_SOF1 (pvr.html's registers, already
used and settled by our scan-out), no TA. Through `create_disc`, 60 `run_frame` calls with no
input: **640 x 480, the FNV-1a 64 of `fb_orange_framebuffer`'s bytes pinned at implementation**,
with `game_id` and `disc_id`; shipped with releases as `orange-fbtest.gdi` and its track files,
each with a `.sha256`. fbcore adds it in `rust/fbcore/tests/golden.rs`, mirrored in
`CoreTests.swift`, when Orange is pinned.

### Open questions for the review

The rulings (2026-10-21); the apps may still comment:
1. **`create` refuses everything** (Peach's precedent): the v1.0 test 2 goes through
   `create_disc`. **Yes.**
2. **The face buttons by position** (Dreamcast A south = the ABI's B, and so on), not by label.
   **Yes.**
3. **The bumpers (bits 8/9) are ignored**: a Dreamcast pad has none, and no mapping is invented.
   The triggers are bits 12/13 and axes 4/5 as rule (a) says (travel = max(axis, full if the
   bit is set), consistent with v1.8's "a bit with the axis at 0 is full").
4. **No freeze yet.** The draft goes to both apps for early comment; it freezes once M4's
   states, VMU and flash and the clock and region are added.
5. **The golden is a new program, `fbtest`**: MIT, a MANIFEST line, built with the pinned toolchain, its
   contact sheet reviewed before the hash is pinned. **Yes.**

## Already settled for create_disc

- Orange's own CHD reader applies DISC-PROBE.md's caps from the header before decoding (a map of
  at most 16 MB, at most 4.5 M hunks, a hunk of at most 1 MB) and returns `FB_ERR_IO` past them.

## The disc probe

Orange's row in basket's [DISC-PROBE.md](../../basket/docs/DISC-PROBE.md): a Dreamcast disc is
one whose **IP.BIN, at the first sector of the boot track, starts with the 16 bytes
`SEGA SEGAKATANA `** (with the trailing space). The boot track is the first data track of the
high-density area: track 3, at LBA 45000. Sources: docs/CLEAN-ROOM.md ("Facts observed", "House
code copied in").

```c
// Core-less, for the library and the importers. files[0] is a .gdi, a .cue (files[1..count]
// are its track files, matched by name), a .chd, or a single track or image; told by content,
// never by extension. FB_OK for a Dreamcast disc, with game_id, title and areas; FB_ERR_IO (v1.8)
// when it couldn't be read (see below); FB_ERR_ROM for anything else; FB_ERR_ARG for NULL files,
// count 0 or a file without a read callback. id and title may be NULL when their cap is 0
// (snprintf style: the full length is what the caller sizes by); areas may be NULL. Every read
// happens inside the call and nothing is retained (v1.4's stricter FbFile rule).
FbStatus fb_orange_probe(const FbFile* files, size_t count, char* id, size_t id_cap,
                         char* title, size_t title_cap, uint32_t* areas);
```

How each container is read:

- **CHD:** decided by its track metadata alone, before any hunk is read: `CHGD` (current) or the
  legacy `CHGT` is a Dreamcast; `CHT2`, `CHTR`, `CHCD` or `DVD ` is not. DISC-PROBE.md's caps are
  checked from the header before the decoder is called (a map of at most 16 MB, at most 4.5 M
  hunks, a hunk of at most 1 MB). Then IP.BIN is read from track 3 for the library fields; if it
  doesn't read or doesn't carry the hardware id, the disc is still a Dreamcast, with `game_id`
  and `title` "" and `areas` 0.
- **`.gdi`:** its track 3 (LBA 45000, type 4), the file the line names.
- **`.cue`:** the first data track after `REM HIGH-DENSITY AREA` (Redump's GD-ROM layout: area
  comments, each track placed by its `INDEX 01`). Modes
  `MODE1/2352` and `MODE1/2048`.
- **A single track or image:** its first sector. Raw when it has the sync pattern (the user data
  where the mode byte says: 1 at 16, 2 at 24), otherwise 2048-byte sectors; never by the file's
  size. So `track03.bin` alone is found; `track01.bin` (the low-density area, no IP.BIN) is not.

A sheet's track files come in `files[1..count]`, matched by name, ASCII case-insensitive, with any
directories in the sheet's name dropped. Order doesn't matter, and extra files are ignored (an
app may pass the whole folder).

**Read errors** (DISC-PROBE.md rule 5: "couldn't read the disc", not "not recognised"): the app's
`read` returned an error; a file the sheet names was not given; or a CHD can't be opened (damaged,
or past the caps). Each is `FB_ERR_IO`. Anything that reads fine but doesn't match is
`FB_ERR_ROM`. On either, the outputs are "", "" and 0.

**The library fields** (IP.BIN's meta information, Comstedt's ip0000.bin.html):

- `game_id`: ASCII `[a-z0-9-]`, at most 32 bytes, stable across runs and devices: IP.BIN's product
  number (offset 40h, 10 bytes), lower case, every other character as `-`, runs folded, ends
  trimmed (Peach's v1.8 rule (a)). An empty product number: `dc-<FNV-1a 64 of IP.BIN's 256-byte
  header, 16 hex>` (19 bytes). One id for every disc of a game where IP.BIN gives them one product
  number.
- `title`: IP.BIN's software name (offset 80h, 128 bytes), padding (spaces or NULs) trimmed
  from both ends. The product number is trimmed the same way first.
- `areas`: the area symbols (offset 30h) as a bit set, Peach's values for the same letters:
  1 U, 2 J, 8 E.

Tests (`orange-ffi/tests/probe.rs`, Windows and the Linux CI leg): basket's shared set, copied
byte for byte into `orange-ffi/tests/disc-probe` (synthetic, MIT; refreshed when basket's
changes): every file probes as its `MANIFEST.tsv` line says: `Dreamcast` is `FB_OK`, `none` is
`FB_ERR_ROM`, `read-error` is `FB_ERR_IO`; the library fields from the `.gdi`, the `.cue`, the
bare track and the CHD, one `game_id` for all four; a failing `read` on the boot track and on a CHD, and a sheet without its track files,
are `FB_ERR_IO`; NULL and empty inputs are `FB_ERR_ARG`, and NULL
outputs are allowed.
