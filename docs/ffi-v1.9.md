# Orange's C ABI for the apps, CORE-ABI v1.9 (`orange-ffi`, prefix `fb_orange_`)

Status: **draft**, M7. CORE-ABI **v1.9** (2026-10-21; Peach's v1.8 came first).
Only the disc probe below exists. The rest of the ABI (create, frames, audio, states, the VMU) is
drafted at M7 for what v1.7 and v1.8 lack. Types are CORE-ABI's: `FbFile`
(v1.3) and `FbStatus`, with v1.8's `FB_ERR_IO` (7: the disc couldn't be read).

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
