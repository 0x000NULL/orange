# Orange

![Orange](docs/branding/logo/png/orange-lockup@2x.png)

Orange is a from-scratch Sega Dreamcast emulator in Rust, Fruit Basket No. 12. It is a work in
progress: there is no release yet.

What runs today:

- The SH-4: the integer interpreter, the FPU (checked against Berkeley TestFloat 3e), the MMU,
  store queues and the on-chip peripherals.
- Discs from `.gdi`, `.cue`, `.chd` and `.m3u`, streamed, with an HLE boot (no BIOS or flash
  image is needed or used) and our own MIT boot-ROM image.
- Holly's interrupts and DMA, the PowerVR's scan-out and tile accelerator input, and `orange-sw`,
  the CPU reference renderer (texturing is off by default while the texture formats settle).
- The AICA's ARM and a first channel model (PCM16 and PCM8; ADPCM is silent).
- A controller and VMU images on the Maple bus, save states, and `orange-ffi`, the C ABI for the
  Fruit Basket iOS and Android apps (CORE-ABI v1.9).

The desktop window, the GPU renderer and speed work come later. `docs/COMPAT.md` lists every test
program and title with its result.

## Building and running

```sh
cargo build --release
cargo run --release -p orange-frontend -- --headless --frames 600 <disc.gdi|.cue|.chd|.m3u>
cargo run --release -p orange-test -- <disc> --frames 600 --shot out.png
```

Orange never needs a BIOS or flash dump. Use discs you own.

## Tests

```sh
sh scripts/fetch-tests.sh tools/tests        # the TestFloat 3e vectors (pinned)
ORANGE_TESTS_DIR=$PWD/tools/tests cargo test --workspace
```

Title tests run only when `ORANGE_ROMS` points at your own copies of the titles in
`docs/COMPAT.md`; otherwise they skip.

## Documentation

- `CONTRIBUTING.md`: the project's rules, the layout, commands and CI.
- `docs/COMPAT.md`: test programs and titles, with results.
- `docs/CLEAN-ROOM.md`: every source Orange is written from, the crates and tools, and exposures.
- `docs/ffi-v1.9.md`: the C ABI for the apps.
- `SECURITY.md`: reporting a security problem.

## Licence

MIT licensed (see `LICENSE`). The Fruit Basket and Orange names, marks and icons are not covered
by the MIT License; see `NOTICE`.
