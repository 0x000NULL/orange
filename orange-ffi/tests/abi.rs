//! The core's ABI (docs/ffi-v1.9.md parts 1 and 2, a draft on `m7-ffi`) on our MIT programs in
//! `tests/roms/bin`: CORE-ABI v1.0's list through `create_disc` and a read callback, the v1.3 disc
//! and pad calls, the identity calls, and the apps' golden (fbtest).

use orange_ffi::*;
use std::ffi::{CStr, CString, c_char, c_void};
use std::path::{Path, PathBuf};
use std::ptr::{null, null_mut};

/// A file in memory, its reads failing from `fail_at` on.
struct Mem {
    data: Vec<u8>,
    fail_at: u64,
}

unsafe extern "C" fn read(ctx: *mut c_void, off: u64, buf: *mut u8, len: usize) -> i64 {
    let m = unsafe { &*(ctx as *const Mem) };
    if off + len as u64 > m.fail_at {
        return -1;
    }
    let start = (off as usize).min(m.data.len());
    let n = len.min(m.data.len() - start);
    unsafe { std::ptr::copy_nonoverlapping(m.data[start..].as_ptr(), buf, n) };
    n as i64
}

fn bin(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../tests/roms/bin").join(name)
}

/// One of our programs as the app would pass it: the sheet (or CHD) first, then its track files.
/// Kept alive for the core's lifetime (CORE-ABI v1.3: the callbacks live until destroy).
struct Disc {
    mems: Vec<Mem>,
    names: Vec<CString>,
}

impl Disc {
    fn new(prog: &str, ext: &str) -> Disc {
        let first = format!("{prog}.{ext}");
        let mut names = vec![first.clone()];
        if ext != "chd" {
            names.extend(["track01.bin", "track02.raw", "track03.bin"].map(String::from));
        }
        let mems = names.iter().map(|n| Mem { data: std::fs::read(bin(prog).join(n)).unwrap(), fail_at: u64::MAX }).collect();
        Disc { mems, names: names.iter().map(|n| CString::new(n.as_str()).unwrap()).collect() }
    }

    fn files(&self) -> Vec<FbFile> {
        self.mems
            .iter()
            .zip(&self.names)
            .map(|(m, n)| FbFile { name: n.as_ptr(), size: m.data.len() as u64, ctx: m as *const Mem as *mut c_void, read: Some(read) })
            .collect()
    }

    fn create(&self) -> (*mut FbCore, FbStatus) {
        let f = self.files();
        let mut s = FbStatus::ErrPanic;
        let c = unsafe { fb_orange_create_disc(f.as_ptr(), f.len(), &mut s) };
        (c, s)
    }
}

fn text(f: impl Fn(*mut c_char, usize) -> usize) -> String {
    let mut b = [0x55 as c_char; 128];
    let n = f(b.as_mut_ptr(), b.len());
    let s = unsafe { CStr::from_ptr(b.as_ptr()) }.to_string_lossy().into_owned();
    assert_eq!(n, s.len(), "snprintf length");
    s
}

fn frame(c: *mut FbCore) -> (u32, u32, Vec<u8>) {
    let (mut w, mut h) = (0, 0);
    unsafe { fb_orange_frame_size(c, &mut w, &mut h) };
    let p = unsafe { fb_orange_framebuffer(c) };
    assert!(!p.is_null());
    (w, h, unsafe { std::slice::from_raw_parts(p, (w * h * 4) as usize) }.to_vec())
}

fn fnv1a64(b: &[u8]) -> u64 {
    b.iter().fold(0xCBF2_9CE4_8422_2325u64, |h, &x| (h ^ x as u64).wrapping_mul(0x0000_0100_0000_01B3))
}

fn run(c: *mut FbCore, frames: u32) {
    for _ in 0..frames {
        assert_eq!(unsafe { fb_orange_run_frame(c) }, FbStatus::Ok);
    }
}

#[test]
fn every_call_takes_a_null_core() {
    let n: *mut FbCore = null_mut();
    unsafe {
        assert_eq!(fb_orange_info(n), FbInfo::default());
        assert_eq!(fb_orange_display(n), FbDisplay::default());
        assert_eq!(fb_orange_reset(n), FbStatus::ErrArg);
        assert_eq!(fb_orange_run_frame(n), FbStatus::ErrArg);
        assert!(fb_orange_framebuffer(n).is_null());
        let (mut w, mut h) = (9, 9);
        fb_orange_frame_size(n, &mut w, &mut h);
        assert_eq!((w, h), (0, 0));
        let mut buf = [1i16; 8];
        assert_eq!(fb_orange_audio_read(n, buf.as_mut_ptr(), 4), 0);
        fb_orange_set_input(n, 0, 0xFFFF);
        fb_orange_set_pad(n, 0, 1);
        fb_orange_set_rtc(n, 0);
        assert_eq!(fb_orange_card_size(n, 0), 0);
        assert_eq!(fb_orange_card_read(n, 0, [0u8; 4].as_mut_ptr(), 4), 0);
        assert_eq!(fb_orange_card_write(n, 0, [0u8; 4].as_ptr(), 4), FbStatus::ErrArg);
        assert!(!fb_orange_card_dirty(n, 0));
        fb_orange_card_insert(n, 0, true);
        fb_orange_set_axes(n, 0, [0i16; 6].as_ptr(), 6);
        assert!(!fb_orange_pad_analog(n, 0));
        assert_eq!(fb_orange_sram_size(n), 0);
        assert_eq!(fb_orange_sram_read(n, [0u8; 4].as_mut_ptr(), 4), 0);
        assert_eq!(fb_orange_sram_write(n, null(), 0), FbStatus::ErrArg);
        assert!(!fb_orange_sram_dirty(n));
        let (mut p, mut l) = (std::ptr::dangling_mut::<u8>(), 1usize);
        assert_eq!(fb_orange_state_save(n, &mut p, &mut l), FbStatus::ErrArg);
        assert!(p.is_null() && l == 0);
        assert_eq!(fb_orange_state_load(n, null(), 0), FbStatus::ErrArg);
        fb_orange_buffer_free(null_mut(), 0);
        assert_eq!(fb_orange_set_disc(n, null(), 0), FbStatus::ErrArg);
        assert_eq!(fb_orange_disc_id(n, null_mut(), 0), 0);
        assert_eq!(fb_orange_game_id(n, null_mut(), 0), 0);
        assert_eq!(fb_orange_title(n, null_mut(), 0), 0);
        fb_orange_destroy(n);
        let mut s = FbStatus::Ok;
        assert!(fb_orange_create_disc(null(), 0, &mut s).is_null());
        assert_eq!(s, FbStatus::ErrArg);
    }
}

#[test]
fn create_refuses_everything() {
    let mut s = FbStatus::Ok;
    let rom = [0u8; 64];
    assert!(unsafe { fb_orange_create(rom.as_ptr(), rom.len(), null(), 0, &mut s) }.is_null());
    assert_eq!(s, FbStatus::ErrRom);
    assert_eq!(fb_orange_abi_version(), 1);
    assert_eq!(fb_orange_abi_minor(), 9);
}

#[test]
fn hello_and_cputest_run_120_frames_from_every_container() {
    for prog in ["hello", "cputest"] {
        let mut frames = Vec::new();
        for ext in ["gdi", "cue", "chd"] {
            let d = Disc::new(prog, ext);
            let (c, s) = d.create();
            assert_eq!(s, FbStatus::Ok, "{prog}.{ext}");
            let info = unsafe { fb_orange_info(c) };
            assert_eq!(info, FbInfo { width: 640, height: 480, fps_num: 20_000_000, fps_den: 333_667, sample_rate: 48_000, ports: 4 });
            let disp = unsafe { fb_orange_display(c) };
            assert_eq!((disp.base_width, disp.max_width, disp.max_height, disp.flags), (640, 640, 480, 3));
            run(c, 120);
            let (w, h, px) = frame(c);
            assert!(w <= 640 && h <= 480 && w > 0 && h > 0);
            assert!(px.chunks(4).all(|p| p[3] == 255), "A = 255 throughout");
            frames.push(fnv1a64(&px));
            unsafe { fb_orange_destroy(c) };
        }
        assert!(frames.iter().all(|f| *f == frames[0]), "{prog}: the same frame from .gdi, .cue and .chd");
    }
}

/// The apps' golden (docs/ffi-v1.9.md "Tests"): fbtest through create_disc, 60 frames, no input.
const FBTEST_GOLDEN: u64 = 0x96b7_00b7_72ed_b565;

#[test]
fn fbtest_is_the_golden() {
    let mut hashes = Vec::new();
    for ext in ["gdi", "cue", "chd"] {
        let d = Disc::new("fbtest", ext);
        let (c, s) = d.create();
        assert_eq!(s, FbStatus::Ok);
        run(c, 60);
        let (w, h, px) = frame(c);
        assert_eq!((w, h), (640, 480));
        let distinct: std::collections::HashSet<&[u8]> = px.chunks(4).collect();
        assert!(distinct.len() > 100, "a picture, not one colour: {} colours", distinct.len());
        hashes.push(fnv1a64(&px));
        let id = text(|o, n| unsafe { fb_orange_game_id(c, o, n) });
        let disc_id = text(|o, n| unsafe { fb_orange_disc_id(c, o, n) });
        println!("fbtest.{ext}: {w}x{h} FNV-1a 64 {:016x} game_id {id} disc_id {disc_id}", hashes.last().unwrap());
        unsafe { fb_orange_destroy(c) };
    }
    assert!(hashes.iter().all(|h| *h == hashes[0]), "one picture from every container");
    assert_eq!(hashes[0], FBTEST_GOLDEN, "fbtest's golden (pinned 2026-10-21, after review of the contact sheet)");
}

#[test]
fn audio_is_paced_at_48_khz() {
    let d = Disc::new("hello", "gdi");
    let (c, _) = d.create();
    let mut total = 0usize;
    for _ in 0..600 {
        run(c, 1);
        let mut buf = vec![1i16; 4096];
        let n = unsafe { fb_orange_audio_read(c, buf.as_mut_ptr(), 2048) };
        assert!(buf[..n * 2].iter().all(|&s| s == 0), "hello starts no channel: silence");
        assert!(buf[n * 2..].iter().all(|&s| s == 1), "nothing written past the frames returned");
        total += n;
    }
    let per_second = total as f64 * 20_000_000.0 / 333_667.0 / 600.0;
    assert!((per_second - 48_000.0).abs() < 48_000.0 * 0.02, "{per_second} frames per emulated second");
    unsafe { fb_orange_destroy(c) };
}

/// The flash as `sram_*` (Peach's internal.bup shape): the whole 256 KiB, restored before the
/// first frame only, the wrong length refused, kept across reset, never in a state.
#[test]
fn the_flash_is_the_consoles_save() {
    let d = Disc::new("hello", "gdi");
    let (c, _) = d.create();
    unsafe {
        let n = fb_orange_sram_size(c);
        assert_eq!(n, 256 * 1024);
        let mut fresh = vec![0u8; n];
        assert_eq!(fb_orange_sram_read(c, fresh.as_mut_ptr(), n), n);
        assert!(!fb_orange_sram_dirty(c));
        // a restore: the wrong length is ARG, the right one OK, both before the first frame
        let mut mine = fresh.clone();
        mine[0x8000..0x8010].copy_from_slice(b"ORANGE FLASH OK!");
        assert_eq!(fb_orange_sram_write(c, mine.as_ptr(), n - 1), FbStatus::ErrArg);
        assert_eq!(fb_orange_sram_write(c, mine.as_ptr(), n), FbStatus::Ok);
        run(c, 1);
        assert_eq!(fb_orange_sram_write(c, fresh.as_ptr(), n), FbStatus::ErrSave, "after the first frame");
        let mut back = vec![0u8; n];
        assert_eq!(fb_orange_sram_read(c, back.as_mut_ptr(), n), n);
        assert_eq!(back, mine, "unchanged by the refusal");
        // a state carries no flash: loading one keeps the live flash
        let s = save(c);
        assert_eq!(fb_orange_reset(c), FbStatus::Ok);
        fb_orange_sram_read(c, back.as_mut_ptr(), n);
        assert_eq!(back, mine, "the flash survives reset");
        assert_eq!(fb_orange_sram_write(c, fresh.as_ptr(), n), FbStatus::Ok, "a power-on restores again");
        assert_eq!(fb_orange_state_load(c, s.as_ptr(), s.len()), FbStatus::Ok);
        fb_orange_sram_read(c, back.as_mut_ptr(), n);
        assert_eq!(back, fresh, "a state never rolls the flash back");
        fb_orange_destroy(c);
    }
}

fn save(c: *mut FbCore) -> Vec<u8> {
    let (mut p, mut l) = (null_mut(), 0);
    assert_eq!(unsafe { fb_orange_state_save(c, &mut p, &mut l) }, FbStatus::Ok);
    let v = unsafe { std::slice::from_raw_parts(p, l) }.to_vec();
    unsafe { fb_orange_buffer_free(p, l) };
    v
}

/// v1.3 cards, slot = port: a formatted blank card in each, sizes, refusals, kept across reset and
/// state loads.
#[test]
fn cards_are_the_controllers_vmus() {
    let d = Disc::new("hello", "gdi");
    let (c, _) = d.create();
    unsafe {
        for slot in 0..4 {
            assert_eq!(fb_orange_card_size(c, slot), 131_072);
        }
        assert_eq!(fb_orange_card_size(c, 4), 0);
        let mut blank = vec![0u8; 131_072];
        assert_eq!(fb_orange_card_read(c, 1, blank.as_mut_ptr(), blank.len()), 131_072);
        assert!(blank[255 * 512..255 * 512 + 16].iter().all(|&b| b == 0x55), "formatted");
        let mut mine = blank.clone();
        mine[0] = 0xAB;
        assert_eq!(fb_orange_card_write(c, 1, mine.as_ptr(), 131_071), FbStatus::ErrArg);
        assert_eq!(fb_orange_card_write(c, 4, mine.as_ptr(), 131_072), FbStatus::ErrArg);
        assert_eq!(fb_orange_card_write(c, 1, mine.as_ptr(), 131_072), FbStatus::Ok);
        run(c, 2);
        assert_eq!(fb_orange_card_write(c, 2, mine.as_ptr(), 131_072), FbStatus::Ok, "a swap after the first frame");
        let s = save(c);
        assert_eq!(fb_orange_reset(c), FbStatus::Ok);
        assert_eq!(fb_orange_card_write(c, 1, blank.as_ptr(), 131_072), FbStatus::Ok);
        assert_eq!(fb_orange_state_load(c, s.as_ptr(), s.len()), FbStatus::Ok);
        let mut back = vec![0u8; 131_072];
        fb_orange_card_read(c, 1, back.as_mut_ptr(), back.len());
        assert_eq!(back, blank, "a state never rolls a card back");
        fb_orange_card_read(c, 2, back.as_mut_ptr(), back.len());
        assert_eq!(back, mine, "cards survive reset");
        assert!(!fb_orange_card_dirty(c, 2));
        fb_orange_destroy(c);
    }
}

fn fixture(name: &str) -> Vec<u8> {
    std::fs::read(Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/layouts").join(name)).unwrap()
}

/// Layout stability (Peach's rule, iOS's condition): the flash's and the VMU's layout 0, committed
/// as fixtures, are what a fresh core makes and what every later core still takes. When a layout
/// changes, its fixture is added beside these, and these stay: they must still load (migrated)
/// on `sram_write`/`card_write`.
#[test]
fn layout_zero_fixtures_load_and_match_a_fresh_core() {
    if std::env::var_os("ORANGE_WRITE_LAYOUTS").is_some() {
        // writes the fixtures from a fresh core (done once, for layout 0; never over a committed one)
        let d = Disc::new("hello", "gdi");
        let (c, _) = d.create();
        let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/layouts");
        std::fs::create_dir_all(&dir).unwrap();
        let (mut f, mut v) = (vec![0u8; 262_144], vec![0u8; 131_072]);
        unsafe {
            fb_orange_sram_read(c, f.as_mut_ptr(), f.len());
            fb_orange_card_read(c, 0, v.as_mut_ptr(), v.len());
            fb_orange_destroy(c);
        }
        for (n, b) in [("flash-layout0.bin", &f), ("vmu-layout0.bin", &v)] {
            assert!(!dir.join(n).exists(), "{n} is committed: a new layout gets a new fixture");
            std::fs::write(dir.join(n), b).unwrap();
        }
    }
    let flash = fixture("flash-layout0.bin");
    let vmu = fixture("vmu-layout0.bin");
    assert_eq!((flash.len(), vmu.len()), (262_144, 131_072));
    let d = Disc::new("hello", "gdi");
    let (c, _) = d.create();
    unsafe {
        let mut now = vec![0u8; 262_144];
        fb_orange_sram_read(c, now.as_mut_ptr(), now.len());
        assert_eq!(now, flash, "a fresh core's flash is layout 0");
        let mut card = vec![0u8; 131_072];
        fb_orange_card_read(c, 0, card.as_mut_ptr(), card.len());
        assert_eq!(card, vmu, "a fresh card is layout 0");
        assert_eq!(fb_orange_sram_write(c, flash.as_ptr(), flash.len()), FbStatus::Ok);
        assert_eq!(fb_orange_card_write(c, 3, vmu.as_ptr(), vmu.len()), FbStatus::Ok);
        fb_orange_sram_read(c, now.as_mut_ptr(), now.len());
        fb_orange_card_read(c, 3, card.as_mut_ptr(), card.len());
        assert_eq!((now, card), (flash, vmu), "layout 0 read back as written");
        fb_orange_destroy(c);
    }
}

/// A sheet with a byte outside printable ASCII is not a sheet: FB_ERR_ROM from the probe and from
/// create_disc alike (one grammar, so an import never takes what create_disc refuses).
#[test]
fn a_non_ascii_sheet_is_rom_for_both() {
    let mut d = Disc::new("hello", "gdi");
    let text = String::from_utf8(d.mems[0].data.clone()).unwrap().replace("track03.bin", "tr\u{e4}ck03.bin");
    d.mems[0].data = text.into_bytes();
    let f = d.files();
    let mut s = FbStatus::Ok;
    assert!(unsafe { fb_orange_create_disc(f.as_ptr(), f.len(), &mut s) }.is_null());
    assert_eq!(s, FbStatus::ErrRom);
    assert_eq!(unsafe { fb_orange_probe(f.as_ptr(), f.len(), null_mut(), 0, null_mut(), 0, null_mut()) }, FbStatus::ErrRom);
}

/// CORE-ABI v1.0 test 4, and the refusals.
#[test]
fn a_state_round_trips_and_others_are_refused() {
    let d = Disc::new("cputest", "gdi");
    let (c, _) = d.create();
    run(c, 60);
    let s = save(c);
    run(c, 60);
    let (_, _, a) = frame(c);
    let later = save(c);
    unsafe {
        assert_eq!(fb_orange_state_load(c, s.as_ptr(), s.len()), FbStatus::Ok);
        run(c, 60);
        let (_, _, b) = frame(c);
        assert_eq!(fnv1a64(&a), fnv1a64(&b), "the same frame after the same 60 frames");
        assert_eq!(save(c), later, "and the same machine");
        // garbage, another disc's state, a damaged one: refused, the machine as it was
        let now = save(c);
        assert_eq!(fb_orange_state_load(c, [7u8; 64].as_ptr(), 64), FbStatus::ErrState);
        let other = Disc::new("hello", "gdi");
        let (h, _) = other.create();
        let theirs = save(h);
        fb_orange_destroy(h);
        assert_eq!(fb_orange_state_load(c, theirs.as_ptr(), theirs.len()), FbStatus::ErrState);
        assert_eq!(fb_orange_state_load(c, s.as_ptr(), s.len() - 1), FbStatus::ErrState);
        assert_eq!(fb_orange_state_load(c, null(), 0), FbStatus::ErrState);
        let huge = vec![0u8; ORANGE_STATE_MAX + 1];
        assert_eq!(fb_orange_state_load(c, huge.as_ptr(), huge.len()), FbStatus::ErrState, "past the bound");
        assert!(s.len() <= ORANGE_STATE_MAX);
        assert_eq!(save(c), now);
        let (mut p, mut l) = (null_mut(), 0usize);
        assert_eq!(fb_orange_state_save(c, null_mut(), &mut l), FbStatus::ErrArg);
        assert_eq!(fb_orange_state_save(c, &mut p, null_mut()), FbStatus::ErrArg);
        fb_orange_destroy(c);
    }
}

#[test]
fn bad_discs_are_rom_and_unreadable_ones_io() {
    // garbage
    let junk = Box::new(Mem { data: vec![0xA5; 70_000], fail_at: u64::MAX });
    let name = CString::new("junk.bin").unwrap();
    let f = [FbFile { name: name.as_ptr(), size: junk.data.len() as u64, ctx: &*junk as *const Mem as *mut c_void, read: Some(read) }];
    let mut s = FbStatus::Ok;
    assert!(unsafe { fb_orange_create_disc(f.as_ptr(), 1, &mut s) }.is_null());
    assert_eq!(s, FbStatus::ErrRom);
    // a bare track is not imported (the probe's diagnostics only)
    let d = Disc::new("hello", "gdi");
    let t3 = d.files()[3];
    assert!(unsafe { fb_orange_create_disc(&t3, 1, &mut s) }.is_null());
    assert_eq!(s, FbStatus::ErrRom);
    // a sheet without its track files
    let sheet = d.files()[0];
    assert!(unsafe { fb_orange_create_disc(&sheet, 1, &mut s) }.is_null());
    assert_eq!(s, FbStatus::ErrIo);
    // a failing read on the boot track, and on a CHD
    for (ext, i) in [("gdi", 3), ("chd", 0)] {
        let mut d = Disc::new("hello", ext);
        d.mems[i].fail_at = 0;
        let (c, s) = d.create();
        assert!(c.is_null());
        assert_eq!(s, FbStatus::ErrIo, "{ext}");
    }
    // basket's read-error fixtures
    for n in ["error-truncated.chd", "error-hunk-cap.chd"] {
        let p = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/disc-probe").join(n);
        let m = Box::new(Mem { data: std::fs::read(&p).unwrap(), fail_at: u64::MAX });
        let cn = CString::new(n).unwrap();
        let f = [FbFile { name: cn.as_ptr(), size: m.data.len() as u64, ctx: &*m as *const Mem as *mut c_void, read: Some(read) }];
        assert!(unsafe { fb_orange_create_disc(f.as_ptr(), 1, &mut s) }.is_null());
        assert_eq!(s, FbStatus::ErrIo, "{n}");
    }
}

#[test]
fn identity_agrees_with_the_probe() {
    for prog in ["hello", "fbtest"] {
        let d = Disc::new(prog, "gdi");
        let (c, _) = d.create();
        let id = text(|o, n| unsafe { fb_orange_game_id(c, o, n) });
        let title = text(|o, n| unsafe { fb_orange_title(c, o, n) });
        let disc_id = text(|o, n| unsafe { fb_orange_disc_id(c, o, n) });
        let f = d.files();
        let (mut pid, mut ptitle) = ([0 as c_char; 64], [0 as c_char; 140]);
        assert_eq!(
            unsafe { fb_orange_probe(f.as_ptr(), f.len(), pid.as_mut_ptr(), 64, ptitle.as_mut_ptr(), 140, null_mut()) },
            FbStatus::Ok
        );
        let s = |b: &[c_char]| unsafe { CStr::from_ptr(b.as_ptr()) }.to_string_lossy().into_owned();
        assert_eq!((id.as_str(), title.as_str()), (s(&pid).as_str(), s(&ptitle).as_str()));
        let ok = |s: &str| s.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-' || b == b'_');
        assert!(ok(&id) && id.len() <= 32, "{id}");
        assert!(ok(&disc_id) && disc_id.len() <= 48 && disc_id.starts_with(&format!("{id}-")), "{disc_id}");
        println!("{prog}: game_id {id} title {title:?} disc_id {disc_id}");
        unsafe { fb_orange_destroy(c) };
    }
}

#[test]
fn pads_plug_and_report_analog() {
    let d = Disc::new("hello", "gdi");
    let (c, _) = d.create();
    unsafe {
        assert!(fb_orange_pad_analog(c, 0), "port 0 in by default");
        assert!(!fb_orange_pad_analog(c, 1));
        fb_orange_set_pad(c, 1, 1);
        fb_orange_set_pad(c, 0, 0);
        assert!(fb_orange_pad_analog(c, 1) && !fb_orange_pad_analog(c, 0));
        assert!(!fb_orange_pad_analog(c, 7), "no such port");
        fb_orange_set_axes(c, 1, [100i16, -100, 0, 0].as_ptr(), 4);
        fb_orange_set_input(c, 1, 1 << 1 | 1 << 13);
        run(c, 2);
        assert_eq!(fb_orange_reset(c), FbStatus::Ok);
        assert!(fb_orange_pad_analog(c, 1), "host inputs survive reset");
        fb_orange_destroy(c);
    }
}

#[test]
fn set_disc_swaps_within_a_set() {
    let hello = Disc::new("hello", "gdi");
    let (c, _) = hello.create();
    run(c, 10);
    let fbtest = Disc::new("fbtest", "gdi");
    let f = fbtest.files();
    unsafe {
        assert_eq!(fb_orange_set_disc(c, f.as_ptr(), f.len()), FbStatus::Ok, "our discs are one maker's");
        run(c, 61);
        assert_eq!(fb_orange_set_disc(c, null(), 0), FbStatus::Ok, "count 0 opens the lid");
        // another maker id is refused and changes nothing
        let mut other = Disc::new("fbtest", "gdi");
        let t3 = &mut other.mems[3].data;
        // IP.BIN's maker id (10h) in the boot track's first sector (raw: the user data at 16)
        let at = if t3[1..11].iter().all(|&b| b == 0xFF) { 16 } else { 0 };
        t3[at + 0x10..at + 0x20].copy_from_slice(b"SEGA ENTERPRISEZ");
        let before = text(|o, n| fb_orange_disc_id(c, o, n));
        let g = other.files();
        assert_eq!(fb_orange_set_disc(c, g.as_ptr(), g.len()), FbStatus::ErrRom);
        assert_eq!(text(|o, n| fb_orange_disc_id(c, o, n)), before);
        // a garbage disc is ROM, an unreadable one IO
        let mut bad = Disc::new("hello", "gdi");
        bad.mems[3].fail_at = 0;
        let b = bad.files();
        assert_eq!(fb_orange_set_disc(c, b.as_ptr(), b.len()), FbStatus::ErrIo);
        fb_orange_destroy(c);
    }
}
