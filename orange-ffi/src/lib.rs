//! CORE-ABI for the apps (`..\ios\docs\CORE-ABI.md`); M7. For now the version and the core-less
//! disc probe (`docs/ffi-v1.9.md`, "The disc probe"; basket's `docs/DISC-PROBE.md` is the rule).

use orange_core::disc::{Disc, HD_LBA, RAW, ReadSeek, SECTOR, chd, cue, gdi, ipbin};
use std::ffi::{CStr, c_char, c_void};
use std::io::{self, Read, Seek, SeekFrom};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

/// CORE-ABI's status codes (identical in every FFI crate; fbcore asserts it).
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FbStatus {
    Ok = 0,
    ErrArg = 1,
    ErrRom = 2,
    ErrBios = 3,
    ErrState = 4,
    ErrSave = 5,
    ErrPanic = 6,
}

/// CORE-ABI v1.3 `FbFile`: one file of a disc image, read through the app's callback.
#[repr(C)]
#[derive(Debug, Clone, Copy)]
pub struct FbFile {
    /// UTF-8 file name without directories, as a sheet's lines name it.
    pub name: *const c_char,
    /// Bytes.
    pub size: u64,
    /// The app's handle.
    pub ctx: *mut c_void,
    /// Reads `len` bytes at `offset` into `buf`; returns the bytes read (fewer only at the end
    /// of the file), or a negative value on an I/O error.
    pub read: Option<ReadFn>,
}

#[cfg(target_pointer_width = "64")]
const _: () = assert!(std::mem::size_of::<FbFile>() == 32);

pub type ReadFn = unsafe extern "C" fn(*mut c_void, u64, *mut u8, usize) -> i64;

/// CORE-ABI major version.
#[unsafe(no_mangle)]
pub extern "C" fn fb_orange_abi_version() -> u32 {
    1
}

/// An `FbFile` as a seekable reader. A failed read is an I/O error to the image reader, and sets
/// `failed`, so the probe can tell "couldn't read the disc" from "not a Dreamcast disc".
struct CallbackReader {
    ctx: *mut c_void,
    read: ReadFn,
    size: u64,
    pos: u64,
    failed: Arc<AtomicBool>,
}

// SAFETY: the callback is only called from inside an fb_orange_ call, on the thread that made it
// (CORE-ABI); `Send` is only needed because the disc readers require it.
unsafe impl Send for CallbackReader {}

impl Read for CallbackReader {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        let len = buf.len().min(self.size.saturating_sub(self.pos) as usize);
        if len == 0 {
            return Ok(0);
        }
        let n = unsafe { (self.read)(self.ctx, self.pos, buf.as_mut_ptr(), len) };
        if n < 0 || n as usize > len {
            self.failed.store(true, Ordering::Relaxed);
            return Err(io::Error::other(format!("read of {len} at {} gave {n}", self.pos)));
        }
        self.pos += n as u64;
        Ok(n as usize)
    }
}

impl Seek for CallbackReader {
    fn seek(&mut self, to: SeekFrom) -> io::Result<u64> {
        let p = match to {
            SeekFrom::Start(p) => Some(p),
            SeekFrom::End(d) => self.size.checked_add_signed(d),
            SeekFrom::Current(d) => self.pos.checked_add_signed(d),
        };
        self.pos = p.ok_or_else(|| io::Error::from(io::ErrorKind::InvalidInput))?;
        Ok(self.pos)
    }
}

/// The files of one call: names and readers, all sharing one failure flag.
struct Files {
    list: Vec<(String, FbFile)>,
    failed: Arc<AtomicBool>,
}

impl Files {
    /// None for a NULL array, an empty one, or a file without a read callback.
    unsafe fn new(files: *const FbFile, count: usize) -> Option<Files> {
        if files.is_null() || count == 0 {
            return None;
        }
        let all = unsafe { std::slice::from_raw_parts(files, count) };
        let mut list = Vec::with_capacity(count);
        for f in all {
            f.read?;
            let name = if f.name.is_null() { String::new() } else { unsafe { CStr::from_ptr(f.name) }.to_string_lossy().into_owned() };
            list.push((name, *f));
        }
        Some(Files { list, failed: Arc::new(AtomicBool::new(false)) })
    }

    fn reader(&self, i: usize) -> CallbackReader {
        let f = self.list[i].1;
        CallbackReader { ctx: f.ctx, read: f.read.unwrap(), size: f.size, pos: 0, failed: self.failed.clone() }
    }

    /// A sheet's track file by name: matched against files[1..], ASCII case-insensitive, any
    /// directories in the sheet's name dropped. A file not given is a read error.
    fn open(&self, name: &str) -> io::Result<(Box<dyn ReadSeek>, u64)> {
        let base = name.rsplit(['/', '\\']).next().unwrap_or(name);
        match self.list.iter().skip(1).position(|(n, _)| n.eq_ignore_ascii_case(base)) {
            Some(i) => Ok((Box::new(self.reader(i + 1)), self.list[i + 1].1.size)),
            None => {
                self.failed.store(true, Ordering::Relaxed);
                Err(io::Error::new(io::ErrorKind::NotFound, format!("{name}: not given")))
            }
        }
    }
}

/// What the probe found.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Probe {
    pub game_id: String,
    pub title: String,
    /// 1 U, 2 J, 8 E (Peach's bits for the same letters).
    pub areas: u32,
}

/// Why the probe said no.
#[derive(Debug, PartialEq, Eq)]
pub enum NotFound {
    /// Not a Dreamcast disc (or nothing this probe reads).
    NotDreamcast,
    /// The app's reader failed, a file the sheet names was not given, or a CHD can't be opened
    /// (damaged, or past DISC-PROBE.md's caps).
    ReadError,
}

/// The largest sheet read as text.
const SHEET_LIMIT: u64 = 64 << 10;

/// The probe: by content, never by extension. A CHD is decided by its track metadata (`CHGD` or
/// `CHGT`); a `.gdi` or `.cue` by IP.BIN at the high-density area's first data track (track 3); a
/// single track or image by its own first sector.
fn probe(files: &Files) -> Result<Probe, NotFound> {
    let found = probe_inner(files);
    match found {
        Some(p) => Ok(p),
        None if files.failed.load(Ordering::Relaxed) => Err(NotFound::ReadError),
        None => Err(NotFound::NotDreamcast),
    }
}

fn probe_inner(files: &Files) -> Option<Probe> {
    let (name, first) = &files.list[0];
    let mut head = [0u8; 16];
    let n = read_at(&mut files.reader(0), 0, &mut head)?;
    if head[..n].starts_with(chd::MAGIC) {
        // a CHD that can't be opened (damaged, or past the caps) is a read error (DISC-PROBE.md
        // rule 5, basket's `error-*.chd`); one with CD or DVD metadata is not ours
        match chd::is_gdrom(Box::new(files.reader(0)), name) {
            Ok(true) => {}
            Ok(false) => return None,
            Err(_) => {
                files.failed.store(true, Ordering::Relaxed);
                return None;
            }
        }
        // Dreamcast from the metadata alone; the library fields when IP.BIN reads
        let meta = chd::open_reader(Box::new(files.reader(0)), name).ok().and_then(|mut d| ip_bin(&mut d));
        files.failed.store(false, Ordering::Relaxed);
        return Some(meta.map(fields).unwrap_or_default());
    }
    if first.size <= SHEET_LIMIT
        && let Some(text) = sheet_text(files)
    {
        let path = Path::new(name.as_str());
        let mut open = |n: &str| files.open(n);
        let first_word = text.split_whitespace().next().unwrap_or("");
        let mut disc = if first_word.parse::<u32>().is_ok() {
            gdi::parse(&text, path, &mut open).ok()?
        } else if text.lines().any(|l| l.trim_start().get(..4).is_some_and(|w| w.eq_ignore_ascii_case("FILE"))) {
            cue::parse(&text, path, &mut open).ok()?
        } else {
            return None;
        };
        return ip_bin(&mut disc).map(fields);
    }
    // a single track or image: its first sector, cooked or raw. Raw when it has the sync
    // pattern (the user data where the mode byte says), or when its size is whole 2352-byte
    // frames and not whole 2048-byte sectors (at 16: basket's raw tracks carry no header)
    let mut sector = [0u8; RAW];
    let n = read_at(&mut files.reader(0), 0, &mut sector)?;
    const SYNC: [u8; 12] = [0, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0];
    let size = first.size;
    let data = if n == RAW && sector[..12] == SYNC {
        match sector[15] {
            1 => &sector[16..16 + SECTOR],
            2 => &sector[24..24 + SECTOR],
            _ => return None,
        }
    } else if n == RAW && size.is_multiple_of(RAW as u64) && !size.is_multiple_of(SECTOR as u64) {
        &sector[16..16 + SECTOR]
    } else {
        &sector[..n.min(SECTOR)]
    };
    ipbin::Meta::parse(data).map(|m| fields((m, data[..0x100].try_into().unwrap())))
}

/// Reads up to `buf.len()` bytes at `at`; None on an I/O error.
fn read_at(r: &mut CallbackReader, at: u64, buf: &mut [u8]) -> Option<usize> {
    r.seek(SeekFrom::Start(at)).ok()?;
    let mut n = 0;
    while n < buf.len() {
        match r.read(&mut buf[n..]).ok()? {
            0 => break,
            k => n += k,
        }
    }
    Some(n)
}

/// files[0] as a sheet's text: printable ASCII and line ends only (a BOM allowed).
fn sheet_text(files: &Files) -> Option<String> {
    let mut b = vec![0u8; files.list[0].1.size as usize];
    let n = read_at(&mut files.reader(0), 0, &mut b)?;
    let b = &b[..n];
    let b = b.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(b);
    if b.is_empty() || !b.iter().all(|&c| c == b'\t' || c == b'\r' || c == b'\n' || (0x20..0x7F).contains(&c)) {
        return None;
    }
    Some(String::from_utf8_lossy(b).into_owned())
}

/// IP.BIN's meta information at the high-density area's first data track, if it carries the
/// hardware id.
fn ip_bin(disc: &mut Disc) -> Option<(ipbin::Meta, [u8; 0x100])> {
    let t = disc.tracks.iter().find(|t| !t.audio && t.lba >= HD_LBA)?;
    let b = disc.read_bytes(t.lba, 0x100).ok()?;
    Some((ipbin::Meta::parse(&b)?, b.try_into().ok()?))
}

/// The library's fields from IP.BIN.
fn fields((m, header): (ipbin::Meta, [u8; 0x100])) -> Probe {
    let areas = [(b'U', 1), (b'J', 2), (b'E', 8)].iter().filter(|(c, _)| m.areas.as_bytes().contains(c)).map(|(_, bit)| bit).sum();
    // padding may be spaces or NULs
    let trim = |f: &str| f.trim_matches(|c: char| c == ' ' || c == '\0').to_string();
    Probe { game_id: game_id(&trim(&m.product), &header), title: trim(&m.title), areas }
}

/// IP.BIN's product number, lower case, every other character as `-`, runs folded, ends trimmed;
/// an empty one gives `dc-<FNV-1a 64 of the 256-byte header, 16 hex>`. At most 32 bytes.
pub fn game_id(product: &str, header: &[u8]) -> String {
    let mut id = String::new();
    for c in product.chars() {
        let c = c.to_ascii_lowercase();
        if c.is_ascii_lowercase() || c.is_ascii_digit() {
            id.push(c);
        } else if !id.ends_with('-') {
            id.push('-');
        }
    }
    let id = id.trim_matches('-');
    if !id.is_empty() {
        return id.chars().take(32).collect::<String>().trim_end_matches('-').to_string();
    }
    let mut h: u64 = 0xCBF2_9CE4_8422_2325;
    for &b in header {
        h = (h ^ b as u64).wrapping_mul(0x0000_0100_0000_01B3);
    }
    format!("dc-{h:016x}")
}

/// snprintf style: writes at most `cap - 1` bytes and a NUL (never splitting a UTF-8
/// character), returns the full length. `out` may be NULL when `cap` is 0.
unsafe fn put_str(s: &str, out: *mut c_char, cap: usize) -> usize {
    if !out.is_null() && cap > 0 {
        let mut n = s.len().min(cap - 1);
        while !s.is_char_boundary(n) {
            n -= 1;
        }
        let dst = unsafe { std::slice::from_raw_parts_mut(out.cast::<u8>(), cap) };
        dst[..n].copy_from_slice(&s.as_bytes()[..n]);
        dst[n] = 0;
    }
    s.len()
}

/// Core-less, for the library and the importers (docs/ffi-v1.9.md, "The disc probe"). `files[0]` is a
/// `.gdi`, a `.cue` (the other files are its tracks, by name), a `.chd`, or a single track or
/// image; told by content. FB_OK for a Dreamcast disc, with `game_id`, `title` (snprintf style)
/// and `areas`; FB_ERR_ROM otherwise, with `*read_error` true when the reason was a failed read,
/// a track file not given or a CHD that can't be opened; FB_ERR_ARG for NULL files. `id`, `title` may be NULL when their cap
/// is 0; `areas` and `read_error` may be NULL. Every read happens inside the call.
///
/// # Safety
/// `files` points to `count` valid `FbFile`s whose `read` callbacks may be called during the
/// call; each output is NULL or valid for writing (`id`, `title` for their caps).
#[unsafe(no_mangle)]
pub unsafe extern "C" fn fb_orange_probe(
    files: *const FbFile,
    count: usize,
    id: *mut c_char,
    id_cap: usize,
    title: *mut c_char,
    title_cap: usize,
    areas: *mut u32,
    read_error: *mut bool,
) -> FbStatus {
    let Some(files) = (unsafe { Files::new(files, count) }) else { return FbStatus::ErrArg };
    let found = catch_unwind(AssertUnwindSafe(|| probe(&files))).unwrap_or(Err(NotFound::NotDreamcast));
    unsafe {
        if let Some(r) = read_error.as_mut() {
            *r = found == Err(NotFound::ReadError);
        }
    }
    match found {
        Ok(p) => {
            unsafe {
                put_str(&p.game_id, id, id_cap);
                put_str(&p.title, title, title_cap);
                if let Some(a) = areas.as_mut() {
                    *a = p.areas;
                }
            }
            FbStatus::Ok
        }
        Err(_) => {
            unsafe {
                put_str("", id, id_cap);
                put_str("", title, title_cap);
                if let Some(a) = areas.as_mut() {
                    *a = 0;
                }
            }
            FbStatus::ErrRom
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn game_ids_fold_and_fall_back() {
        assert_eq!(game_id("MK-51052", &[0; 256]), "mk-51052");
        assert_eq!(game_id(" T--1234 N ", &[0; 256]), "t-1234-n");
        let fallback = game_id("   ", &[0; 256]);
        assert!(fallback.starts_with("dc-") && fallback.len() == 19, "{fallback}");
    }

    #[test]
    fn put_str_is_snprintf() {
        let mut buf = [0x55 as c_char; 4];
        assert_eq!(unsafe { put_str("orange", buf.as_mut_ptr(), 4) }, 6);
        assert_eq!(unsafe { CStr::from_ptr(buf.as_ptr()) }.to_bytes(), b"ora");
        assert_eq!(unsafe { put_str("orange", std::ptr::null_mut(), 0) }, 6);
    }
}
