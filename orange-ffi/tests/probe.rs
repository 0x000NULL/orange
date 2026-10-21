//! `fb_orange_probe` against basket's shared disc-probe set (`tests/disc-probe`, a byte-for-byte
//! copy of basket's `testdata/disc-probe`; synthetic, MIT): every file whose MANIFEST line lists
//! Dreamcast is found, every other is not, and `read-error` lines (and only they) are read errors.

use orange_ffi::{FbFile, FbStatus, fb_orange_probe};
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

fn dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/disc-probe")
}

/// Every file of the set, `first` first (a sheet's tracks are found among the rest by name).
fn set(first: &str, fail: Option<&str>) -> (Vec<Mem>, Vec<CString>) {
    let mut names: Vec<String> = std::fs::read_dir(dir()).unwrap().map(|e| e.unwrap().file_name().into_string().unwrap()).collect();
    names.sort();
    names.retain(|n| n != first);
    names.insert(0, first.to_string());
    let mems = names
        .iter()
        .map(|n| {
            let data = std::fs::read(dir().join(n)).unwrap();
            let fail_at = if fail == Some(n.as_str()) { 0 } else { u64::MAX };
            Mem { data, fail_at }
        })
        .collect();
    (mems, names.iter().map(|n| CString::new(n.as_str()).unwrap()).collect())
}

fn files(mems: &[Mem], names: &[CString]) -> Vec<FbFile> {
    mems.iter()
        .zip(names)
        .map(|(m, n)| FbFile { name: n.as_ptr(), size: m.data.len() as u64, ctx: m as *const Mem as *mut c_void, read: Some(read) })
        .collect()
}

struct Out {
    status: FbStatus,
    id: String,
    title: String,
    areas: u32,
    read_error: bool,
}

fn probe(f: &[FbFile]) -> Out {
    let (mut id, mut title) = ([0x55 as c_char; 40], [0x55 as c_char; 140]);
    let (mut areas, mut read_error) = (0xFFFF_FFFFu32, true);
    let status = unsafe { fb_orange_probe(f.as_ptr(), f.len(), id.as_mut_ptr(), 40, title.as_mut_ptr(), 140, &mut areas, &mut read_error) };
    let s = |b: &[c_char]| unsafe { CStr::from_ptr(b.as_ptr()) }.to_string_lossy().into_owned();
    Out { status, id: s(&id), title: s(&title), areas, read_error }
}

#[test]
fn the_shared_set_probes_as_its_manifest_says() {
    let manifest = std::fs::read_to_string(dir().join("MANIFEST.tsv")).unwrap();
    let mut checked = 0;
    for line in manifest.lines().filter(|l| !l.starts_with('#') && !l.trim().is_empty()) {
        let (name, systems) = line.split_once('\t').unwrap();
        let want = systems.split(',').any(|s| s == "Dreamcast");
        let read_error = systems == "read-error";
        let (mems, names) = set(name, None);
        let out = probe(&files(&mems, &names));
        println!("{name}: {:?} id {:?} title {:?} areas {}", out.status, out.id, out.title, out.areas);
        assert_eq!(out.status == FbStatus::Ok, want, "{name}");
        assert_eq!(out.read_error, read_error, "{name}");
        if !want {
            assert_eq!((out.id.as_str(), out.title.as_str(), out.areas), ("", "", 0), "{name}");
        }
        checked += 1;
    }
    assert_eq!(checked, 31);
}

#[test]
fn a_dreamcast_found_through_ip_bin_has_its_library_fields() {
    // the sheets and the track read IP.BIN; the CHD's hunk is zeros, so it is a Dreamcast by its
    // metadata alone, with no library fields
    for name in ["dreamcast.gdi", "dreamcast.cue", "dreamcast (Track 3).bin"] {
        let (mems, names) = set(name, None);
        let out = probe(&files(&mems, &names));
        assert_eq!(out.status, FbStatus::Ok, "{name}");
        assert!(!out.id.is_empty() && out.id.len() <= 32, "{name}: {}", out.id);
        assert!(out.id.bytes().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == b'-' || c == b'_'), "{name}: {}", out.id);
        // basket's IP.BIN carries only the hardware id, its fields NULs: the fallback id, no title
        assert!(out.id.starts_with("dc-") && out.id.len() == 19, "{name}: {}", out.id);
        assert_eq!((out.title.as_str(), out.areas), ("", 0), "{name}");
    }
    let (mems, names) = set("dreamcast-gd.chd", None);
    let out = probe(&files(&mems, &names));
    assert_eq!((out.status, out.id.as_str(), out.title.as_str(), out.areas), (FbStatus::Ok, "", "", 0));
}

#[test]
fn read_failures_are_reported_as_such() {
    // the app's reader fails on the boot track
    let (mems, names) = set("dreamcast.gdi", Some("dreamcast (Track 3).bin"));
    let out = probe(&files(&mems, &names));
    assert_eq!((out.status, out.read_error), (FbStatus::ErrRom, true));
    // on the CHD itself
    let (mems, names) = set("dreamcast-gd.chd", Some("dreamcast-gd.chd"));
    let out = probe(&files(&mems, &names));
    assert_eq!((out.status, out.read_error), (FbStatus::ErrRom, true));
    // a sheet whose track file wasn't given
    let (mems, names) = set("dreamcast.cue", None);
    let out = probe(&files(&mems[..1], &names[..1]));
    assert_eq!((out.status, out.read_error), (FbStatus::ErrRom, true));
}

#[test]
fn null_and_empty_inputs_are_arg_errors_and_outputs_may_be_null() {
    assert_eq!(unsafe { fb_orange_probe(null(), 1, null_mut(), 0, null_mut(), 0, null_mut(), null_mut()) }, FbStatus::ErrArg);
    let (mems, names) = set("dreamcast.gdi", None);
    let f = files(&mems, &names);
    assert_eq!(unsafe { fb_orange_probe(f.as_ptr(), 0, null_mut(), 0, null_mut(), 0, null_mut(), null_mut()) }, FbStatus::ErrArg);
    assert_eq!(unsafe { fb_orange_probe(f.as_ptr(), f.len(), null_mut(), 0, null_mut(), 0, null_mut(), null_mut()) }, FbStatus::Ok);
    let mut no_read = f.clone();
    no_read[0].read = None;
    assert_eq!(unsafe { fb_orange_probe(no_read.as_ptr(), 1, null_mut(), 0, null_mut(), 0, null_mut(), null_mut()) }, FbStatus::ErrArg);
}
