//! CORE-ABI for the apps (`..\ios\docs\CORE-ABI.md`); M7. The core-less disc probe
//! (`docs/ffi-v1.9.md`, "The disc probe"; basket's `docs/DISC-PROBE.md` is the rule), and the core
//! (parts 1 and 2 of the same doc: a draft, on the `m7-ffi` branch until the freeze).

mod machine;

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
    /// v1.8: the disc couldn't be read (DISC-PROBE.md rule 5). Older cores never return it.
    ErrIo = 7,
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
        let mut disc = parse_sheet(files, name, &text)?.ok()?;
        return ip_bin(&mut disc).map(fields);
    }
    // a single track or image: its first sector, cooked or raw. Raw when it has the sync
    // pattern, the user data where the mode byte says; never by the file's size
    let mut sector = [0u8; RAW];
    let n = read_at(&mut files.reader(0), 0, &mut sector)?;
    const SYNC: [u8; 12] = [0, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0];
    let data = if n == RAW && sector[..12] == SYNC {
        match sector[15] {
            1 => &sector[16..16 + SECTOR],
            2 => &sector[24..24 + SECTOR],
            _ => return None,
        }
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

/// A sheet's text as a disc, the one grammar the probe and `create_disc` share (docs/ffi-v1.9.md,
/// "Sheets"): None when it is neither a `.gdi` (a leading track count) nor a `.cue` (a FILE
/// line); otherwise the parse, an error for a bad sheet or a track file not given.
fn parse_sheet(files: &Files, name: &str, text: &str) -> Option<io::Result<Disc>> {
    let path = Path::new(name);
    let mut open = |n: &str| files.open(n);
    let first_word = text.split_whitespace().next().unwrap_or("");
    if first_word.parse::<u32>().is_ok() {
        Some(gdi::parse(text, path, &mut open))
    } else if text.lines().any(|l| l.trim_start().get(..4).is_some_and(|w| w.eq_ignore_ascii_case("FILE"))) {
        Some(cue::parse(text, path, &mut open))
    } else {
        None
    }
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
/// and `areas`; FB_ERR_IO (v1.8) when it couldn't be read (a failed read, a track file not given,
/// a CHD that can't be opened); FB_ERR_ROM for anything else; FB_ERR_ARG for NULL files. `id`,
/// `title` may be NULL when their cap is 0; `areas` may be NULL. Every read happens inside the
/// call.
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
) -> FbStatus {
    let Some(files) = (unsafe { Files::new(files, count) }) else { return FbStatus::ErrArg };
    let found = catch_unwind(AssertUnwindSafe(|| probe(&files))).unwrap_or(Err(NotFound::NotDreamcast));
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
        Err(why) => {
            unsafe {
                put_str("", id, id_cap);
                put_str("", title, title_cap);
                if let Some(a) = areas.as_mut() {
                    *a = 0;
                }
            }
            if why == NotFound::ReadError { FbStatus::ErrIo } else { FbStatus::ErrRom }
        }
    }
}

// ---- The core (docs/ffi-v1.9.md, parts 1 and 2: a draft, on m7-ffi until the freeze) ----------

pub use machine::{FB_DISPLAY_ASPECT_4_3, FB_DISPLAY_VARIABLE_SIZE, FbDisplay, FbInfo, STATE_MAX as ORANGE_STATE_MAX};

/// The opaque core handle.
pub type FbCore = machine::Core;

/// The newest CORE-ABI revision whose calls Orange carries.
#[unsafe(no_mangle)]
pub extern "C" fn fb_orange_abi_minor() -> u32 {
    9
}

unsafe fn set_out(out: *mut FbStatus, s: FbStatus) {
    if let Some(o) = unsafe { out.as_mut() } {
        *o = s;
    }
}

/// Always NULL with FB_ERR_ROM: every Dreamcast program is a disc (`create_disc`). `bios` is
/// never read.
///
/// # Safety
/// `out` is NULL or valid for writing.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn fb_orange_create(
    _rom: *const u8,
    _rom_len: usize,
    _bios: *const u8,
    _bios_len: usize,
    out: *mut FbStatus,
) -> *mut FbCore {
    unsafe { set_out(out, FbStatus::ErrRom) };
    std::ptr::null_mut()
}

/// A `.gdi`, `.cue` or `.chd` through the app's callbacks (CORE-ABI v1.3's disc rules); NULL with
/// FB_ERR_ROM (not a Dreamcast disc), FB_ERR_IO (it couldn't be read) or FB_ERR_ARG.
///
/// # Safety
/// `files` points to `count` valid `FbFile`s whose `ctx` and `read` stay valid until `destroy` or a
/// `set_disc` that replaces the disc returns; `out` is NULL or valid for writing.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn fb_orange_create_disc(files: *const FbFile, count: usize, out: *mut FbStatus) -> *mut FbCore {
    let Some(files) = (unsafe { machine::files(files, count) }) else {
        unsafe { set_out(out, FbStatus::ErrArg) };
        return std::ptr::null_mut();
    };
    let made = catch_unwind(AssertUnwindSafe(|| machine::Core::new(files))).unwrap_or(Err(FbStatus::ErrPanic));
    match made {
        Ok(c) => {
            unsafe { set_out(out, FbStatus::Ok) };
            Box::into_raw(Box::new(c))
        }
        Err(s) => {
            unsafe { set_out(out, s) };
            std::ptr::null_mut()
        }
    }
}

/// # Safety
/// `core` is NULL or from `create_disc`, not yet destroyed.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn fb_orange_destroy(core: *mut FbCore) {
    if !core.is_null() {
        let _ = catch_unwind(AssertUnwindSafe(|| drop(unsafe { Box::from_raw(core) })));
    }
}

/// # Safety
/// `core` is NULL or a live core.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn fb_orange_info(core: *const FbCore) -> FbInfo {
    machine::with(core.cast_mut(), FbInfo::default(), |_| FbInfo {
        width: machine::MAX_W as u32,
        height: machine::MAX_H as u32,
        fps_num: machine::FPS_NUM,
        fps_den: machine::FPS_DEN,
        sample_rate: 48_000,
        ports: 4,
    })
}

/// # Safety
/// `core` is NULL or a live core.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn fb_orange_display(core: *const FbCore) -> FbDisplay {
    machine::with(core.cast_mut(), FbDisplay::default(), |_| FbDisplay {
        base_width: machine::MAX_W as u32,
        base_height: machine::MAX_H as u32,
        max_width: machine::MAX_W as u32,
        max_height: machine::MAX_H as u32,
        tv_par_num: 1,
        tv_par_den: 1,
        flags: FB_DISPLAY_VARIABLE_SIZE | FB_DISPLAY_ASPECT_4_3,
    })
}

/// # Safety
/// `core` is NULL or a live core.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn fb_orange_reset(core: *mut FbCore) -> FbStatus {
    machine::status(core, |c| c.reset())
}

/// # Safety
/// `core` is NULL or a live core.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn fb_orange_run_frame(core: *mut FbCore) -> FbStatus {
    machine::status(core, |c| {
        c.run_frame();
        FbStatus::Ok
    })
}

/// `frame_size`'s RGBA8888 picture, stride width * 4, valid until the next call that runs,
/// loads or resets; the pointer never moves. NULL for a NULL or poisoned core.
///
/// # Safety
/// `core` is NULL or a live core.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn fb_orange_framebuffer(core: *const FbCore) -> *const u8 {
    machine::with(core.cast_mut(), std::ptr::null(), |c| c.framebuffer())
}

/// # Safety
/// `core` is NULL or a live core; `width` and `height` are NULL or valid for writing.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn fb_orange_frame_size(core: *const FbCore, width: *mut u32, height: *mut u32) {
    let (w, h) = machine::with(core.cast_mut(), (0, 0), |c| c.frame_size());
    unsafe {
        if let Some(o) = width.as_mut() {
            *o = w;
        }
        if let Some(o) = height.as_mut() {
            *o = h;
        }
    }
}

/// Up to `max_frames` stereo frames of i16 at 48 kHz; silence until the AICA (M5).
///
/// # Safety
/// `core` is NULL or a live core; `out` is NULL or valid for `max_frames * 2` samples.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn fb_orange_audio_read(core: *mut FbCore, out: *mut i16, max_frames: usize) -> usize {
    if out.is_null() {
        return 0;
    }
    let buf = unsafe { std::slice::from_raw_parts_mut(out, max_frames.saturating_mul(2)) };
    machine::with(core, 0, |c| c.audio_read(buf))
}

/// # Safety
/// `core` is NULL or a live core.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn fb_orange_set_input(core: *mut FbCore, port: u32, mask: u32) {
    machine::with(core, (), |c| c.set_input(port, mask))
}

/// The console's flash, one per console: its whole 256 KiB (our synthesized layout).
///
/// # Safety
/// `core` is NULL or a live core.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn fb_orange_sram_size(core: *const FbCore) -> usize {
    machine::with(core.cast_mut(), 0, |c| c.sram().len())
}

/// Copies at most `cap` bytes of the flash; returns the bytes copied and clears `sram_dirty`.
///
/// # Safety
/// `core` is NULL or a live core; `out` is NULL or valid for `cap` bytes.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn fb_orange_sram_read(core: *const FbCore, out: *mut u8, cap: usize) -> usize {
    if out.is_null() {
        return 0;
    }
    let out = unsafe { std::slice::from_raw_parts_mut(out, cap) };
    machine::with(core.cast_mut(), 0, |c| c.sram_read(out))
}

/// The flash restored: exactly `sram_size` bytes (else FB_ERR_ARG) before the first frame (else
/// FB_ERR_SAVE); either refusal changes nothing.
///
/// # Safety
/// `core` is NULL or a live core; `data` is NULL or valid for `len` bytes.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn fb_orange_sram_write(core: *mut FbCore, data: *const u8, len: usize) -> FbStatus {
    if data.is_null() {
        return FbStatus::ErrArg;
    }
    let data = unsafe { std::slice::from_raw_parts(data, len) };
    machine::status(core, |c| c.sram_write(data))
}

/// True once the game has written or erased the flash since the last `sram_read`.
///
/// # Safety
/// `core` is NULL or a live core.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn fb_orange_sram_dirty(core: *const FbCore) -> bool {
    machine::with(core.cast_mut(), false, |c| c.sram_dirty())
}

/// The machine as a state (Orange's own format, `ORNGCORE`, versioned; no disc, no saves),
/// allocated by the core: free it with `buffer_free`. FB_ERR_ARG for NULL outputs.
///
/// # Safety
/// `core` is NULL or a live core; `out` and `out_len` are NULL or valid for writing.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn fb_orange_state_save(core: *mut FbCore, out: *mut *mut u8, out_len: *mut usize) -> FbStatus {
    unsafe {
        if let Some(o) = out.as_mut() {
            *o = std::ptr::null_mut();
        }
        if let Some(o) = out_len.as_mut() {
            *o = 0;
        }
    }
    if out.is_null() || out_len.is_null() {
        return FbStatus::ErrArg;
    }
    machine::status(core, |c| {
        let Some(v) = c.state_save() else { return FbStatus::ErrState };
        let b = v.into_boxed_slice();
        unsafe {
            *out_len = b.len();
            *out = Box::into_raw(b).cast::<u8>();
        }
        FbStatus::Ok
    })
}

/// Another version's, another disc's or a damaged state: FB_ERR_STATE, the machine unchanged.
///
/// # Safety
/// `core` is NULL or a live core; `data` is NULL or valid for `len` bytes.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn fb_orange_state_load(core: *mut FbCore, data: *const u8, len: usize) -> FbStatus {
    if data.is_null() {
        return if core.is_null() { FbStatus::ErrArg } else { FbStatus::ErrState };
    }
    let data = unsafe { std::slice::from_raw_parts(data, len) };
    machine::status(core, |c| c.state_load(data))
}

/// Frees a `state_save` buffer.
///
/// # Safety
/// `ptr` is NULL, or from `state_save` with its `len`, not yet freed.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn fb_orange_buffer_free(ptr: *mut u8, len: usize) {
    if !ptr.is_null() {
        drop(unsafe { Box::from_raw(std::ptr::slice_from_raw_parts_mut(ptr, len)) });
    }
}

/// The clock, set to local time (the contract of fb_gba_set_rtc, fb_durian_set_rtc and
/// fb_peach_set_rtc: after create and after every state_load). **Accepted and stored, not yet
/// visible to the machine**: no allowed source yet gives the Dreamcast's real-time clock.
///
/// # Safety
/// `core` is NULL or a live core.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn fb_orange_set_rtc(core: *mut FbCore, local_unix_secs: i64) {
    machine::with(core, (), |c| c.rtc = Some(local_unix_secs))
}

/// v1.3 cards, slot = port (0-3): each controller's VMU, exactly 131072 bytes, whether or not it
/// is in. Slot 0 is not `sram_*` (the flash is). 0 for another slot.
///
/// # Safety
/// `core` is NULL or a live core.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn fb_orange_card_size(core: *const FbCore, slot: u32) -> usize {
    machine::with(core.cast_mut(), 0, |c| c.card_size(slot))
}

/// Copies at most `cap` bytes of a card; returns the bytes copied and clears its dirty flag.
///
/// # Safety
/// `core` is NULL or a live core; `out` is NULL or valid for `cap` bytes.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn fb_orange_card_read(core: *const FbCore, slot: u32, out: *mut u8, cap: usize) -> usize {
    if out.is_null() {
        return 0;
    }
    let out = unsafe { std::slice::from_raw_parts_mut(out, cap) };
    machine::with(core.cast_mut(), 0, |c| c.card_read(slot, out))
}

/// Exactly 131072 bytes at any time; another length or a slot above 3 is FB_ERR_ARG, nothing
/// changed.
///
/// # Safety
/// `core` is NULL or a live core; `data` is NULL or valid for `len` bytes.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn fb_orange_card_write(core: *mut FbCore, slot: u32, data: *const u8, len: usize) -> FbStatus {
    if data.is_null() {
        return FbStatus::ErrArg;
    }
    let data = unsafe { std::slice::from_raw_parts(data, len) };
    machine::status(core, |c| c.card_write(slot, data))
}

/// # Safety
/// `core` is NULL or a live core.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn fb_orange_card_dirty(core: *const FbCore, slot: u32) -> bool {
    machine::with(core.cast_mut(), false, |c| c.card_dirty(slot))
}

/// Default: slot 0 in, 1-3 out.
///
/// # Safety
/// `core` is NULL or a live core.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn fb_orange_card_insert(core: *mut FbCore, slot: u32, inserted: bool) {
    machine::with(core, (), |c| c.card_insert(slot, inserted))
}

/// v1.3: FB_PAD_NONE unplugs; any other kind plugs in the standard controller.
///
/// # Safety
/// `core` is NULL or a live core.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn fb_orange_set_pad(core: *mut FbCore, port: u32, kind: u32) {
    machine::with(core, (), |c| c.set_pad(port, kind))
}

/// v1.3 with v1.7's numbering: LX, LY the stick; axes 4, 5 the L and R triggers; RX, RY ignored.
///
/// # Safety
/// `core` is NULL or a live core; `axes` is NULL or valid for `count` values.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn fb_orange_set_axes(core: *mut FbCore, port: u32, axes: *const i16, count: u32) {
    let axes = if axes.is_null() { &[][..] } else { unsafe { std::slice::from_raw_parts(axes, count as usize) } };
    machine::with(core, (), |c| c.set_axes(port, axes))
}

/// # Safety
/// `core` is NULL or a live core.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn fb_orange_pad_analog(core: *const FbCore, port: u32) -> bool {
    machine::with(core.cast_mut(), false, |c| c.pad_analog(port))
}

/// v1.3's swap, rule (c): another set is FB_ERR_ROM, an unreadable disc FB_ERR_IO; count 0 opens
/// the lid.
///
/// # Safety
/// `core` is NULL or a live core; `files` as for `create_disc` (or NULL with `count` 0).
#[unsafe(no_mangle)]
pub unsafe extern "C" fn fb_orange_set_disc(core: *mut FbCore, files: *const FbFile, count: usize) -> FbStatus {
    let files = if count == 0 {
        None
    } else {
        match unsafe { machine::files(files, count) } {
            Some(f) => Some(f),
            None => return FbStatus::ErrArg,
        }
    };
    machine::status(core, |c| c.set_disc(files))
}

/// # Safety
/// `core` is NULL or a live core; `out` is NULL or valid for `cap` bytes.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn fb_orange_disc_id(core: *const FbCore, out: *mut c_char, cap: usize) -> usize {
    let s = machine::with(core.cast_mut(), String::new(), |c| c.id.disc_id.clone());
    unsafe { machine::put(&s, out, cap) }
}

/// # Safety
/// `core` is NULL or a live core; `out` is NULL or valid for `cap` bytes.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn fb_orange_game_id(core: *const FbCore, out: *mut c_char, cap: usize) -> usize {
    let s = machine::with(core.cast_mut(), String::new(), |c| c.id.game_id.clone());
    unsafe { machine::put(&s, out, cap) }
}

/// # Safety
/// `core` is NULL or a live core; `out` is NULL or valid for `cap` bytes.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn fb_orange_title(core: *const FbCore, out: *mut c_char, cap: usize) -> usize {
    let s = machine::with(core.cast_mut(), String::new(), |c| c.id.title.clone());
    unsafe { machine::put(&s, out, cap) }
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
