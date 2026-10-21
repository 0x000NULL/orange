//! Rule (c) against a real two-disc set (docs/ffi-v1.9.md; 2026-10-21): each
//! disc's probe and identity, then `set_disc` from disc 1 to disc 2 and back. Ignored by default:
//! it needs ORANGE_SET_1 and ORANGE_SET_2, paths to temp copies of the two CHDs (never the
//! originals). Prints identities and statuses only.

use orange_ffi::*;
use std::ffi::{CStr, CString, c_char, c_void};
use std::fs::File;

/// A file on disk, read through the callback (streamed, never loaded whole).
struct Disk {
    file: File,
}

unsafe extern "C" fn read(ctx: *mut c_void, off: u64, buf: *mut u8, len: usize) -> i64 {
    let d = unsafe { &*(ctx as *const Disk) };
    let out = unsafe { std::slice::from_raw_parts_mut(buf, len) };
    #[cfg(unix)]
    let r = std::os::unix::fs::FileExt::read_at(&d.file, out, off);
    #[cfg(windows)]
    let r = std::os::windows::fs::FileExt::seek_read(&d.file, out, off);
    r.map_or(-1, |n| n as i64)
}

struct One {
    disk: Box<Disk>,
    name: CString,
    size: u64,
}

impl One {
    fn new(var: &str) -> One {
        let path = std::env::var(var).unwrap_or_else(|_| panic!("{var} unset"));
        let file = File::open(&path).unwrap();
        let size = file.metadata().unwrap().len();
        let name = CString::new(std::path::Path::new(&path).file_name().unwrap().to_str().unwrap()).unwrap();
        One { disk: Box::new(Disk { file }), name, size }
    }

    fn file(&self) -> FbFile {
        FbFile { name: self.name.as_ptr(), size: self.size, ctx: &*self.disk as *const Disk as *mut c_void, read: Some(read) }
    }
}

fn s(b: &[c_char]) -> String {
    unsafe { CStr::from_ptr(b.as_ptr()) }.to_string_lossy().into_owned()
}

fn ids(c: *mut FbCore) -> (String, String) {
    let (mut g, mut d) = ([0 as c_char; 64], [0 as c_char; 64]);
    unsafe {
        fb_orange_game_id(c, g.as_mut_ptr(), 64);
        fb_orange_disc_id(c, d.as_mut_ptr(), 64);
    }
    (s(&g), s(&d))
}

#[test]
#[ignore]
fn a_real_set_swaps_both_ways() {
    let discs = [One::new("ORANGE_SET_1"), One::new("ORANGE_SET_2")];
    for (i, d) in discs.iter().enumerate() {
        let f = [d.file()];
        let (mut id, mut title, mut areas) = ([0 as c_char; 64], [0 as c_char; 140], 0u32);
        let st = unsafe { fb_orange_probe(f.as_ptr(), 1, id.as_mut_ptr(), 64, title.as_mut_ptr(), 140, &mut areas) };
        println!("disc {}: probe {st:?} game_id {} title {:?} areas {areas}", i + 1, s(&id), s(&title));
    }
    let f1 = [discs[0].file()];
    let mut st = FbStatus::ErrPanic;
    let c = unsafe { fb_orange_create_disc(f1.as_ptr(), 1, &mut st) };
    println!("create_disc(disc 1): {st:?}");
    assert!(!c.is_null());
    for _ in 0..30 {
        unsafe { fb_orange_run_frame(c) };
    }
    println!("disc 1 running: game_id/disc_id {:?}", ids(c));
    let f2 = [discs[1].file()];
    let one = ids(c);
    let to2 = unsafe { fb_orange_set_disc(c, f2.as_ptr(), 1) };
    println!("set_disc(disc 1 -> disc 2): {to2:?}; now {:?}", ids(c));
    assert_eq!(to2, FbStatus::Ok, "rule (c) takes the set");
    assert_ne!(ids(c).1, one.1, "each disc its own disc_id");
    for _ in 0..61 {
        unsafe { fb_orange_run_frame(c) };
    }
    let to1 = unsafe { fb_orange_set_disc(c, f1.as_ptr(), 1) };
    println!("set_disc(disc 2 -> disc 1): {to1:?}; now {:?}", ids(c));
    assert_eq!((to1, ids(c)), (FbStatus::Ok, one), "and back");
    unsafe { fb_orange_destroy(c) };
}
