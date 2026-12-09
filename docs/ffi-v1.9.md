# Orange's C ABI for the apps, CORE-ABI v1.9 (`orange-ffi`, prefix `fb_orange_`)

Status: **FROZEN 2026-10-21 at f1b895c**, agreed by both apps (Android's
final pass; iOS's three conditions applied at f1b895c): its Linux-box gate (workspace tests debug
and release, clippy, the title goldens and the six exit titles' state round trips) and branch CI
run **39675002191** green. Any change is a new CORE-ABI revision. M7 and
M4, gated on hello, cputest and fbtest. CORE-ABI **v1.9** (Peach's v1.8 came first). The interface
is complete for everything with a source: the disc, the pads, the picture, paced audio, identity,
states, the flash (`sram_*`), the VMU cards (`card_*`) and `set_rtc`. **The apps pin Orange from
the freeze.** Types are
CORE-ABI's: `FbFile` (v1.3) and `FbStatus`, with v1.8's `FB_ERR_IO` (7: the disc couldn't be
read). The apps' early comments (Android and iOS, 2026-10-21) are folded in below.

- **Future additions, each a later revision:** `set_region` (Peach's shape; waits for a source
  for the flash's settings layout) and `rumble` (v1.3's call for the Puru-Puru pack; waits for a
  source for Maple's set-condition data). The GPU renderer and its scale (v1.7's shapes, M3), and
  a JIT on Android if M6 needs one, are later revisions too.
- **Behaviour still missing behind existing calls (COMPAT items, not interface changes):** titles
  do not see the VMU cards yet (the Maple memory function's replies have no source); `set_rtc` is
  stored but not visible to the machine (no source for the real-time clock); `audio_read` is
  paced silence until the AICA's output (M5).

Orange (Sega Dreamcast, No. 12, `fb_orange_`) on fruit-basket-ios `docs/CORE-ABI.md` (v1.6),
Mango's v1.7 (`..\mangosteen\docs\ffi-v1.7.md`) and Peach's v1.8 (`..\peach\docs\ffi-v1.8.md`,
frozen). **v1.9 reuses what they define and redefines none of it:** v1.0 and v1.1 whole; of v1.3
the disc and pad calls; of v1.7 only `set_axes`' axis numbering (axes 4 and 5 the triggers, item
2), as v1.8 takes it; of v1.8 only `FB_ERR_IO`. What is new is four core-specific calls:
`probe` (built), `game_id`, `title` and `set_rtc` (Peach's contract).

What each piece waits for is under "Not in this draft" (the rules' last item).

## 1. Mapping onto v1.0, v1.1 and v1.3

`abi_minor()` returns **9**. Orange implements v1.0 and v1.1, **none of v1.2** (one screen, no
touch, no lid), **none of v1.4** (a game is one disc's files), **none of v1.5** (no C buttons,
paks or expansion), **none of v1.6** (no memory stick), **none of v1.7's calls** (only its axis
numbering), of v1.3: `FbFile`, `create_disc`, `set_disc`, `disc_id`, `FB_DISPLAY_ASPECT_4_3`,
input bits 12-13, `set_pad`, `set_axes`, `pad_analog` and `card_*` (not `rumble` in this draft),
and of v1.8: `FB_ERR_IO`.

| Call | Orange |
|---|---|
| `create` | **`FB_ERR_ROM` always** (Peach's rule): every Dreamcast program, ours included, is a disc. `bios` is never read: no BIOS and no flash, ever; the boot is HLE |
| `create_disc` | `files[0]` is a **`.gdi`**, a **`.cue`** (their track files in `files[1..count]`, matched by name as the probe matches them) or a **`.chd`**, told by content as the probe tells them. **v1.3's disc rules** (the array and names only for the call; `ctx` and `read` valid until `destroy` or a `set_disc` that replaces the disc returns; reads only inside `fb_orange_` calls, on their thread; streamed, never loaded whole; a read error is a disc error to the game). NULL and `FB_ERR_ROM` for a readable image that is not a Dreamcast disc (the probe's test); NULL and **`FB_ERR_IO`** when it can't be read (v1.8's cases, word for word: a failing or short `read` inside the file, a file the sheet names not given, a CHD that can't be opened or is past DISC-PROBE's caps). A `.m3u` is the app's: it passes one disc's files, and the next disc through `set_disc`. **The apps import `.gdi`, `.cue` and `.chd` only**, never a bare track (iOS's comment): the probe's result for a single track is for diagnostics and the library's tests, and DISC-PROBE's routing never sends a lone track here. The sheet grammar is "Sheets" below. The HLE boot runs IP.BIN, then 1ST_READ.BIN |
| `set_disc` | v1.3's swap: the drive reports its lid open for 60 fields, then closed on the new disc. `count` 0 opens the lid. **Rule (c)** decides which discs it takes; another set is `FB_ERR_ROM`, an unreadable disc `FB_ERR_IO`; either changes nothing |
| `disc_id` | ASCII `[a-z0-9_-]`, at most 48 bytes, Peach's shape: `<game_id>-<disc>-v<version>`. `<disc>` is the x of IP.BIN's device information (offset 20h, ip0000.bin.html: "a four digit hexadecimal number" (a CRC on the product number and version), a separator, then "GD-ROMx/y"; RE:CV's discs read `5EE7 GD-ROM1/2` and `5EE7 GD-ROM2/2`; our own images write `CD-ROM`, taken the same way), 1 or 2 digits, or `0` when it doesn't read so; `<version>` the four digits of the version "Vn.nnn" (4Ah), or `0000`. Apps keep states per `disc_id` |
| `FbInfo` | **640 x 480**, NTSC: `fps_num` **20000000**, `fps_den` **333667** (59.9400 Hz: the SH-4's 200 MHz over Orange's field of 3,336,670 cycles, `orange-core` `CYCLES_PER_FIELD`); 48000 Hz; **4 ports**. PAL and VGA timing are not modelled (COMPAT records it) |
| `FbDisplay` | base 640 x 480, max **640 x 480**, `tv_par` 1/1, flags `FB_DISPLAY_VARIABLE_SIZE \| FB_DISPLAY_ASPECT_4_3`: every frame fills 4:3 |
| `frame_size` | the frame buffer as the game programs it (FB_R_SIZE's words and lines, FB_R_CTRL's colour mode, pvr.html; an interlaced screen's two fields woven, as `scan_out` does): 320 or 640 wide, 240 or 480 high in practice; anything larger is cropped to 640 x 480. With the display disabled, the picture is the border colour at the last size |
| `framebuffer` | RGBA8888 of `frame_size`, A = 255, the field just run, from **orange-sw** (the hashed reference renderer). The pointer never moves (allocated at max) |
| input mask | ports 0-3, **by position** (the Dreamcast pad: A south, B east, X west, Y north): **B (south, bit 1) = A; A (east, bit 0) = B; Y (west, bit 11) = X; X (north, bit 10) = Y**; Start (3); the D-pad (4-7); **L2, R2 (bits 12, 13) = the triggers** (rule (a)). Select, L and R (bits 8, 9) and bits 14-20 are ignored: the pad has no Select and no bumpers |
| `set_pad` | `FB_PAD_NONE` unplugs; any other kind plugs in **the standard controller** (Comstedt's controller.html: the condition's buttons, the stick and the two triggers). Default: port 0 in, 1-3 out. A host input |
| `set_axes` | LX, LY = **the stick** (-32768..32767, Y positive down, mapped to 0..255 with 128 at rest; no dead zone: the app's); axes 4, 5 = **L, R, the analog triggers** (v1.7's numbering: 0 released .. 32767 fully down, mapped to 0..255). RX, RY ignored. `count` below 6: the missing axes at rest (stick centred, triggers released); never an error |
| `pad_analog` | true for a plugged-in controller |
| `audio_read` | 48 kHz stereo, paced by emulated time (800.8 frames a field). **In this draft: silence** (the AICA's output is M5); the pace is real, so the apps' audio path and test 3 run unchanged when sound arrives |
| `sram_*` | **the console's flash, one per console, not per game** (M4, 2026-10-21; Peach's internal.bup shape): **exactly 262144 bytes**, the whole synthesized flash (memory.html's 256 KB; the whole of it, so a later finding about its layout never changes the file's size). **Our synthesized layout only**: the apps keep and restore the bytes this core gave them, never a flash from anywhere else (no BIOS and no flash, ever). The apps store one Orange flash file and restore it before every first frame; `sram_write` takes exactly 262144 bytes before the first frame (another length `FB_ERR_ARG`; the right length after the first frame `FB_ERR_SAVE`; either changes nothing). It survives `reset`; a state never carries it, so a load never rolls it back. `sram_dirty` once the game writes or erases it (the FLASHROM calls), cleared by `sram_read`; the apps keep a `.bak` before each overwrite |
| `card_*` | **slot = port** (0-3): that controller's **VMU**, exactly **131072 bytes** (Comstedt's flashmem.html: 256 blocks of 512), in flash order. **Slot 0 is not `sram_*`** (the flash is; Starfruit's precedent). Default: slot 0 in, formatted blank (flashmem.html's layout; the root block's fields provisional, CLEAN-ROOM), slots 1-3 out. `card_size`/`read`/`write`/`dirty` address the 131072 bytes whether or not the card is in, so the apps save and restore it without inserting it. `card_write` takes exactly 131072 bytes at any time (v1.3: before the first frame the boot restore, after it a swap); **another length, or a slot above 3, is `FB_ERR_ARG`** and changes nothing (with writes allowed at any time, `FB_ERR_SAVE` has no case: iOS's condition). Cards survive `reset`; a state never carries them. **`card_dirty`** is set when a title writes the card (none can yet) and **cleared by `card_read`** (and by `card_write`), as `sram_dirty` is: the apps write a VMU file only when it changed. **Titles do not see the cards yet**: the Maple memory function's replies have no allowed source (COMPAT, "Not in this draft") |
| `state_*` | **Orange's own format** (M4, `orange-core/src/state.rs`, Mango's framework): the magic `ORNGCORE`, its version (1), the disc's identity (IP.BIN's product number and version, FNV-1a 64s of its device information and title: 32 bytes), then tagged sections (`SH4 `, `BUS `, `HLE `, `MISC`) of little-endian fields, independent of the host. About 27 MB (RAM 16 MiB, video RAM 8 MiB, sound RAM 2 MiB, the rest; 27.0-27.8 MB measured on the six exit titles); **the apps compress it**. **A state is at most 64 MiB** (`ORANGE_STATE_MAX`, 67108864 bytes): `state_save` never makes a larger one, and `state_load` refuses a larger one with `FB_ERR_STATE` before reading it, so the apps may refuse a file whose raw length is past it before inflating it. **No disc, no flash, no VMU, no host inputs**: a load keeps the live ones. Another version's, another disc's (a set's other disc included) or a damaged state is `FB_ERR_STATE` and changes nothing. `state_save` allocates; `buffer_free` frees it |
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

// The clock, set to local time: the contract of fb_gba_set_rtc, fb_durian_set_rtc and
// fb_peach_set_rtc (after create and after every state_load). Accepted and stored, but not yet
// visible to the machine: no allowed source yet says where the Dreamcast's real-time clock is or
// how it reads (CLEAN-ROOM, the clock look of 2026-10-21; COMPAT says so). The apps call it anyway,
// so nothing changes for them when the clock arrives.
void     fb_orange_set_rtc(FbCore* core, int64_t local_unix_secs);

// fb_orange_probe: below, unchanged.
```

No new types and no new status. `FbStatus`, `FbFile`, `FbDisplay`, `FbPadKind` and
`FB_DISPLAY_ASPECT_4_3` are the shared ones, as `gen-header.sh` and fbcore's asserts take them.

### Rules

- **(a) The triggers.** The Dreamcast's L and R are analog and have no click. The core reads
  **travel = max(axis, full if the bit is set)**: axis 4 / bit 12 is L, axis 5 / bit 13 is R. A
  set bit with the axis at 0 (a trigger with no analog, a keyboard, an on-screen button) is full
  travel. **The apps' rule** (Android's and iOS's comments; 2026-10-21): on a
  controller with analog triggers the apps send axes 4 and 5 and **leave bits 12 and 13 clear**:
  they never set a trigger's bit from its own axis (no 29491 threshold) and ignore the pad's own
  L2/R2 key events, which many pads send part-way through the travel and would make the trigger
  jump to full. The bits are only for digital triggers, keyboards and on-screen buttons. This is
  Orange's rule; Peach's frozen v1.8 keeps its own bit-13 meaning.
- **(b) One renderer in this draft, on the CPU.** orange-sw draws every frame: per 32x32 tile, on
  worker threads the core owns. They never call into the app and never touch the core's state
  outside the core's calls; **on Apple platforms they ask for QoS user-interactive** (Pear's and
  Peach's rule; on Android they inherit the emulation thread's priority); `destroy` joins them.
  **A fixed count** (Android's comment: a count from the machine lands tiles on little cores):
  **2 workers on iOS and Android builds**, and on desktop `min(available_parallelism, 8)`; the
  count never changes a picture. **A panic on a worker never aborts the process**: the worker
  catches it, the core is poisoned, and the next call returns `FB_ERR_PANIC` (or zero), as a
  panic at the boundary does. The core stays single-threaded to the app and may move
  between threads between calls, never used from two at once. The wgpu renderer (M3) comes with
  a later revision (below), on v1.7's shapes.
- **(c) A set, for `set_disc`** (Resident Evil Code: Veronica's two discs), Peach's rule (g) on
  the Dreamcast's fields: a readable Dreamcast disc with the **same maker id** (IP.BIN 10h) and,
  where both device fields read as "GD-ROMx/y", the **same y**. Product numbers are not compared.
  **Checked against RE:CV's two discs (2026-10-21; temp copies on the
  Linux box, sha1s matched):** both have maker id `SEGA ENTERPRISES`, product `T1204N`, version
  `V1.000` and device information `5EE7 GD-ROM1/2` / `5EE7 GD-ROM2/2`, so rule (c) takes the set:
  `set_disc` disc 1 -> disc 2 and back are both `FB_OK` (`orange-ffi/tests/set_rule.rs`, ignored
  without the discs). Both discs share `game_id` `t1204n`; their `disc_id`s are
  `t1204n-1-v1000` and `t1204n-2-v1000` (the first run read the device field without its CRC
  prefix and gave both `-0-`; fixed before this was recorded).
- **(d) Host inputs** (the masks, the axes, pad kinds) survive `reset`, as v1.2 rule (d).
- **(e) No JIT on mobile** (v1.5/v1.6 rule (e)): the interpreter on both apps in this draft.
  The decision of 2026-10-18 allows a Cranelift JIT on Android only if M6 shows the cached
  interpreter misses the gate; that would be a later revision on v1.7's `set_jit` shape. Phone
  rows that miss full speed are documented "runs slow". (Android's data point: Cranelift code ran
  on the Pixel 10 Pro and the AVD with W^X dual mappings on the wgpu-probe branch, so the memory
  side is proven if M6 needs it.)
- **Not in this draft** (each a later revision of this document, before or after the freeze as
  decided):
  - **States: in** (M4, 2026-10-21, on `m7-ffi`; part 1's `state_*` row). With the clock in,
    the apps call `set_rtc` after every `state_load`, as for Peach.
  - **The VMU, partly in** (M4, 2026-10-21): the card image and `card_*` (part 1's row). **The
    Maple memory function is not wired**: no allowed source gives the get-memory-information
    reply, the device information's function data for the memory, LCD and clock functions, or
    the write sequence beyond "phase" and 128-byte writes (maplebus.html and maplewire.html read;
    no reply layout is guessed). Next, if approved: a pre-registered observation
    of what a title sends to a card. The LCD and the VMU's clock are later still. No VMU
    minigames (out of scope).
  - **The flash: in** (M4, 2026-10-21, on `m7-ffi`; part 1's `sram_*` row).
  - **Layout stability** (Peach's rule; iOS's condition): the flash's and the VMU's bytes are
    **layout 0**, committed as fixtures (`orange-ffi/tests/layouts/flash-layout0.bin`,
    `vmu-layout0.bin`: what a fresh core makes). Neither image has room for a header the guest
    would not see, so a later layout is told from layout 0 by its content, and **every later
    `orange-ffi` reads every earlier layout and migrates it on `sram_write`/`card_write`**: the
    stored bytes survive a later finding (the VMU's provisional root block most of all). A new
    layout adds its fixture beside these; these stay and must still load.
  - **Rumble** (M4): v1.3 `rumble` for the Puru Puru pack.
  - **The clock:** `set_rtc` is in the additions, accepted and stored; it reaches the machine
    when an allowed source gives the real-time clock (the one-page look found none).
  - **The region: deferred** (2026-10-21). The console's region would live in the
    flash's settings, and no source we hold gives that layout; the disc's areas drive what is
    needed now. `set_region` (Peach's shape) comes only with a source for the settings layout.
  - **The GPU renderer and its scale** (M3): v1.7 item 1's calls under `fb_orange_`, the
    framebuffer then one field late (v1.7 rule (b)'s readback). **That revision takes Mango's
    blocker-A resolution word for word** (on iOS's comment): a background
    `state_save` and the framebuffer never need the GPU, and a denied submission is never a
    device loss. The exact wording is copied from Mango's frozen text into that revision.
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
input: **640 x 480, the FNV-1a 64 of `fb_orange_framebuffer`'s bytes: `96b700b772edb565`**
(pinned 2026-10-21 on `m7-ffi` after the contact sheet was reviewed; the same from
`.gdi`, `.cue` and `.chd`), with `game_id` `t-orange` and `disc_id` `t-orange-1-v1000` (every one
of our programs carries the same product number); shipped with releases as `orange-fbtest.gdi` and its track files,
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

## Sheets (for the apps' "is this folder complete" check)

**The probe and `create_disc` apply this one grammar, through the same parser** (`parse_sheet` in
`orange-ffi`), so an import never accepts a sheet that `create_disc` then refuses (iOS's
condition; tested).

Android asked for the grammar the core accepts, so the apps can mirror it (as they mirror cue
FILE lines). Both sheets are read the same way first: at most 64 KiB; a UTF-8 BOM is skipped;
**every other byte must be printable ASCII, tab, CR or LF** (a sheet with any other byte is not a
sheet, so a non-ASCII file name is not accepted: **`FB_ERR_ROM`**, readable but not a disc, from the
probe and `create_disc` alike); lines end in LF or CRLF; leading and trailing
blanks and empty lines are ignored. Words are split on blanks; a double-quoted word may hold
blanks (`"track 03.bin"`), quotes are not part of the name. **A file a sheet names is matched
against `files[1..count]` by its base name** (any `/` or `\` directories dropped), ASCII
case-insensitive; one not given is `FB_ERR_IO`.

- **`.gdi`:** the first non-empty line is a decimal number alone: the track count. Then one line per
  track, six words: `number lba type sector_size file offset`, all decimal but the file; type `4`
  is data and `0` audio (any other is not a disc); sector size `2352` or `2048`; extra words after
  the sixth are ignored. The number of track lines must equal the count. (Observed format; the
  same parser as the desktop's, `orange-core` `disc/gdi.rs`.)
- **`.cue`:** a text with a line starting `FILE`. Redump's GD-ROM layout, keywords in upper case:
  `FILE "name" BINARY`, `TRACK nn MODE1/2352|MODE1/2048|AUDIO`, `INDEX 01 mm:ss:ff`, with the
  `REM HIGH-DENSITY AREA` comment placing the boot track (the probe's rules above; `orange-core`
  `disc/cue.rs`). Other lines are ignored.

## The disc probe

Orange's row in basket's [DISC-PROBE.md](https://github.com/0x000NULL/fruit-basket/blob/main/docs/DISC-PROBE.md): a Dreamcast disc is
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

- `game_id`: ASCII `[a-z0-9_-]` (the others' alphabet; Orange's rule produces no `_`), at most 32 bytes, stable across runs and devices: IP.BIN's product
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
