//! The machine behind `FbCore` (docs/ffi-v1.9.md, parts 1 and 2; a draft, on the `m7-ffi` branch
//! until the freeze): `create_disc` and the v1.0/v1.1 calls, the v1.3 disc and pad calls, and
//! `game_id`/`title`, states (M4: `orange_core::state`) and the flash as `sram_*` (M4: the whole
//! synthesized flash, one per console, Peach's internal.bup shape). The VMU is M4's next.

use crate::{FbFile, FbStatus, Files, NotFound, game_id, put_str, read_at, sheet_text};
use orange_core::Dreamcast;
use orange_core::disc::{Disc, HD_LBA, chd, ipbin};
use orange_core::maple::{self, Pad};
use std::ffi::c_char;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::atomic::Ordering;

/// The picture's largest size: FbDisplay's max (bigger frame buffers are cropped).
pub const MAX_W: usize = 640;
pub const MAX_H: usize = 480;
/// 59.94 Hz: the SH-4's 200 MHz over our field of `CYCLES_PER_FIELD` cycles, reduced.
pub const FPS_NUM: u32 = 20_000_000;
pub const FPS_DEN: u32 = 333_667;
/// Audio frames kept unread at most: about 200 ms (CORE-ABI v1.0); the oldest go first.
const AUDIO_CAP: usize = 9_600;
/// Fields the lid stays open on a swap (CORE-ABI v1.3).
const SWAP_FIELDS: u32 = 60;
const PORTS: usize = 4;
/// The largest state `state_save` makes and `state_load` reads (docs/ffi-v1.9.md: 64 MiB).
pub const STATE_MAX: usize = 64 << 20;

/// CORE-ABI v1.0 `FbInfo`.
#[repr(C)]
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct FbInfo {
    pub width: u32,
    pub height: u32,
    pub fps_num: u32,
    pub fps_den: u32,
    pub sample_rate: u32,
    pub ports: u32,
}

/// CORE-ABI v1.1 `FbDisplay`.
#[repr(C)]
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct FbDisplay {
    pub base_width: u32,
    pub base_height: u32,
    pub max_width: u32,
    pub max_height: u32,
    pub tv_par_num: u32,
    pub tv_par_den: u32,
    pub flags: u32,
}

/// v1.1's `FB_DISPLAY_VARIABLE_SIZE` and v1.3's `FB_DISPLAY_ASPECT_4_3`.
pub const FB_DISPLAY_VARIABLE_SIZE: u32 = 1 << 0;
pub const FB_DISPLAY_ASPECT_4_3: u32 = 1 << 1;
/// v1.3 `FbPadKind`: NONE unplugs; any other kind is the standard controller.
pub const FB_PAD_NONE: u32 = 0;

/// The disc's identity, from IP.BIN.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Identity {
    pub game_id: String,
    pub title: String,
    pub disc_id: String,
    /// Rule (c): the maker id, and the y of "GD-ROMx/y" when it reads so.
    pub maker: String,
    pub set_size: Option<u32>,
}

/// One port as the app sets it.
#[derive(Debug, Clone, Copy)]
struct Port {
    plugged: bool,
    mask: u32,
    /// LX, LY, RX, RY, L, R (v1.7's numbering).
    axes: [i16; 6],
}

pub struct Core {
    files: Files,
    dc: Dreamcast,
    pub id: Identity,
    ports: [Port; PORTS],
    frame: Vec<u8>,
    size: (u32, u32),
    /// Stereo frames made and not yet read (interleaved), at most `AUDIO_CAP`.
    audio: std::collections::VecDeque<i16>,
    /// A field has run since create or reset: the flash can no longer be restored.
    started: bool,
    /// `set_rtc`'s local time, kept for when the clock is modelled (no allowed source yet says
    /// where the Dreamcast's real-time clock is or how it reads: CLEAN-ROOM, the clock look).
    pub rtc: Option<i64>,
    pub poisoned: bool,
}

/// Opens `files` as a Dreamcast disc for running: a `.gdi`, a `.cue` or a `.chd` (never a bare
/// track), by content as the probe tells them. NotDreamcast is `FB_ERR_ROM`, ReadError `FB_ERR_IO`.
fn open_disc(files: &Files) -> Result<(Disc, Identity), NotFound> {
    let read_error = || if files.failed.load(Ordering::Relaxed) { NotFound::ReadError } else { NotFound::NotDreamcast };
    let (name, first) = &files.list[0];
    let mut head = [0u8; 16];
    let n = read_at(&mut files.reader(0), 0, &mut head).ok_or(NotFound::ReadError)?;
    let mut disc = if head[..n].starts_with(chd::MAGIC) {
        match chd::is_gdrom(Box::new(files.reader(0)), name) {
            Ok(true) => {}
            Ok(false) => return Err(NotFound::NotDreamcast),
            Err(_) => return Err(NotFound::ReadError),
        }
        chd::open_reader(Box::new(files.reader(0)), name).map_err(|_| NotFound::ReadError)?
    } else if first.size <= crate::SHEET_LIMIT
        && let Some(text) = sheet_text(files)
    {
        crate::parse_sheet(files, name, &text).ok_or(NotFound::NotDreamcast)?.map_err(|_| read_error())?
    } else {
        return Err(NotFound::NotDreamcast);
    };
    let t = disc.tracks.iter().find(|t| !t.audio && t.lba >= HD_LBA).ok_or(NotFound::NotDreamcast)?;
    let header = disc.read_bytes(t.lba, 0x100).map_err(|_| read_error())?;
    let meta = ipbin::Meta::parse(&header).ok_or(NotFound::NotDreamcast)?;
    Ok((disc, identity(&meta, &header)))
}

/// Padding (spaces or NULs) trimmed from both ends.
fn trim(f: &str) -> &str {
    f.trim_matches(|c: char| c == ' ' || c == '\0')
}

/// The first run of ASCII digits in `s` from `at`, and where it ends.
fn digits(s: &[u8], at: usize) -> Option<(u32, usize)> {
    let end = at + s.get(at..)?.iter().take_while(|c| c.is_ascii_digit()).count();
    let v = std::str::from_utf8(&s[at..end]).ok()?.parse().ok()?;
    Some((v, end))
}

/// IP.BIN's device information (20h, ip0000.bin.html): "a four digit hexadecimal number" (a CRC
/// on the product number and version), a separator, "GD-ROM", then "x/y", disc x of y (1 or 2
/// digits each). Our own images write "CD-ROM" there, taken the same way. (0, None) when it doesn't
/// read so.
pub fn disc_of(device_info: &str) -> (u32, Option<u32>) {
    let dev = trim(device_info).as_bytes();
    let rest = if dev.len() > 5 && dev[..4].iter().all(u8::is_ascii_hexdigit) { &dev[5..] } else { dev };
    let Some(rest) = rest.strip_prefix(b"GD-ROM").or_else(|| rest.strip_prefix(b"CD-ROM")) else { return (0, None) };
    match digits(rest, 0) {
        Some((x, e)) if e <= 2 && rest.get(e) == Some(&b'/') => match digits(rest, e + 1) {
            Some((y, e2)) if e2 - e - 1 <= 2 => (x, Some(y)),
            _ => (0, None),
        },
        _ => (0, None),
    }
}

/// game_id, title, disc_id and rule (c)'s fields from IP.BIN.
pub fn identity(m: &ipbin::Meta, header: &[u8]) -> Identity {
    let game_id = game_id(trim(&m.product), header);
    // printable ASCII kept, anything else U+FFFD (Peach's rule), padding trimmed
    let title: String = trim(&m.title).chars().map(|c| if c == ' ' || c.is_ascii_graphic() { c } else { '\u{FFFD}' }).collect();
    let (disc, set_size) = disc_of(&m.device_info);
    // "Vn.nnn" at 4Ah: its four digits
    let v = trim(&m.version).as_bytes().to_vec();
    let version = match (v.first(), v.get(2)) {
        (Some(b'V'), Some(b'.')) if v.len() == 6 && v[1].is_ascii_digit() && v[3..].iter().all(u8::is_ascii_digit) => {
            format!("{}{}", v[1] as char, std::str::from_utf8(&v[3..]).unwrap())
        }
        _ => "0000".to_string(),
    };
    let disc_id = format!("{game_id}-{disc}-v{version}");
    Identity { game_id, title, disc_id, maker: trim(&m.maker_id).to_string(), set_size }
}

impl Core {
    /// `create_disc`: the files kept (their callbacks live until destroy), the disc booted.
    pub(crate) fn new(files: Files) -> Result<Core, FbStatus> {
        let (dc, id) = boot(&files)?;
        let rest = Port { plugged: false, mask: 0, axes: [0; 6] };
        let mut ports = [rest; PORTS];
        ports[0].plugged = true;
        let mut core = Core {
            files,
            dc,
            id,
            ports,
            frame: vec![0; MAX_W * MAX_H * 4],
            size: (MAX_W as u32, MAX_H as u32),
            audio: Default::default(),
            started: false,
            rtc: None,
            poisoned: false,
        };
        core.picture();
        Ok(core)
    }

    pub fn reset(&mut self) -> FbStatus {
        match boot(&self.files) {
            Ok((mut dc, id)) => {
                // the flash is the console's: it survives a power-on
                dc.bus.flash = std::mem::take(&mut self.dc.bus.flash);
                dc.bus.flash_dirty = self.dc.bus.flash_dirty;
                // and so are the cards
                dc.bus.maple.vmus = self.dc.bus.maple.vmus.clone();
                self.dc = dc;
                self.started = false;
                self.id = id;
                self.audio.clear();
                self.picture();
                FbStatus::Ok
            }
            Err(s) => s,
        }
    }

    pub fn run_frame(&mut self) {
        self.started = true;
        self.apply_input();
        self.dc.run_field();
        self.picture();
        // the AICA's mixer, 48 kHz paced by emulated time (orange_core::aica::channel)
        self.audio.extend(self.dc.bus.aica.out.drain(..));
        if self.audio.len() > 2 * AUDIO_CAP {
            let extra = self.audio.len() - 2 * AUDIO_CAP;
            self.audio.drain(..extra);
        }
    }

    /// The machine as a state (`orange_core::state`): no disc, no saves, no host inputs. None
    /// past `STATE_MAX` (the doc's bound; never seen: the six exit titles' states are 27-28 MB).
    pub fn state_save(&self) -> Option<Vec<u8>> {
        Some(self.dc.save_state()).filter(|s| s.len() <= STATE_MAX)
    }

    /// Another version's, another disc's, a damaged or an oversized state is refused and changes
    /// nothing.
    pub fn state_load(&mut self, data: &[u8]) -> FbStatus {
        if data.len() > STATE_MAX {
            return FbStatus::ErrState;
        }
        match self.dc.load_state(data) {
            Ok(()) => {
                self.picture();
                FbStatus::Ok
            }
            Err(_) => FbStatus::ErrState,
        }
    }

    /// `sram_*`: the whole flash (`FLASH_SIZE`), our synthesized layout only.
    pub fn sram(&self) -> &[u8] {
        &self.dc.bus.flash
    }

    /// Copies the flash out and clears `sram_dirty`.
    pub fn sram_read(&mut self, out: &mut [u8]) -> usize {
        let n = out.len().min(self.dc.bus.flash.len());
        out[..n].copy_from_slice(&self.dc.bus.flash[..n]);
        self.dc.bus.flash_dirty = false;
        n
    }

    /// Exactly the flash's size (else FB_ERR_ARG), before the first field (else FB_ERR_SAVE).
    pub fn sram_write(&mut self, data: &[u8]) -> FbStatus {
        if data.len() != self.dc.bus.flash.len() {
            return FbStatus::ErrArg;
        }
        if self.started {
            return FbStatus::ErrSave;
        }
        self.dc.bus.flash.copy_from_slice(data);
        self.dc.bus.flash_dirty = false;
        FbStatus::Ok
    }

    pub fn sram_dirty(&self) -> bool {
        self.dc.bus.flash_dirty
    }

    fn vmu(&mut self, slot: u32) -> Option<&mut maple::vmu::Vmu> {
        self.dc.bus.maple.vmus.get_mut(slot as usize)
    }

    /// `card_*`, slot = port: each controller's VMU, 131072 bytes whether or not it is in.
    pub fn card_size(&mut self, slot: u32) -> usize {
        self.vmu(slot).map_or(0, |v| v.image.len())
    }

    pub fn card_read(&mut self, slot: u32, out: &mut [u8]) -> usize {
        let Some(v) = self.vmu(slot) else { return 0 };
        let n = out.len().min(v.image.len());
        out[..n].copy_from_slice(&v.image[..n]);
        v.dirty = false;
        n
    }

    /// Exactly 131072 bytes at any time (v1.3: before the first frame the boot restore, after it
    /// a swap); another length, or a slot above 3, is FB_ERR_ARG and changes nothing. Layout 0
    /// (the only one yet) is taken as it is; a later layout migrates earlier bytes here.
    pub fn card_write(&mut self, slot: u32, data: &[u8]) -> FbStatus {
        match self.vmu(slot) {
            Some(v) if data.len() == v.image.len() => {
                v.image.copy_from_slice(data);
                v.dirty = false;
                FbStatus::Ok
            }
            _ => FbStatus::ErrArg,
        }
    }

    pub fn card_dirty(&mut self, slot: u32) -> bool {
        self.vmu(slot).is_some_and(|v| v.dirty)
    }

    pub fn card_insert(&mut self, slot: u32, inserted: bool) {
        if let Some(v) = self.vmu(slot) {
            v.inserted = inserted;
        }
    }

    pub fn framebuffer(&self) -> *const u8 {
        self.frame.as_ptr()
    }

    pub fn frame_size(&self) -> (u32, u32) {
        self.size
    }

    /// The AICA's output (M5), 48 kHz stereo, paced by emulated time.
    pub fn audio_read(&mut self, out: &mut [i16]) -> usize {
        let n = (self.audio.len() / 2).min(out.len() / 2);
        for (o, s) in out[..n * 2].iter_mut().zip(self.audio.drain(..n * 2)) {
            *o = s;
        }
        n
    }

    pub fn set_input(&mut self, port: u32, mask: u32) {
        if let Some(p) = self.ports.get_mut(port as usize) {
            p.mask = mask;
        }
    }

    pub fn set_pad(&mut self, port: u32, kind: u32) {
        if let Some(p) = self.ports.get_mut(port as usize) {
            p.plugged = kind != FB_PAD_NONE;
        }
    }

    pub fn set_axes(&mut self, port: u32, axes: &[i16]) {
        if let Some(p) = self.ports.get_mut(port as usize) {
            p.axes = [0; 6];
            for (a, v) in p.axes.iter_mut().zip(axes) {
                *a = *v;
            }
        }
    }

    pub fn pad_analog(&self, port: u32) -> bool {
        self.ports.get(port as usize).is_some_and(|p| p.plugged)
    }

    /// `set_disc`: rule (c), then the lid's swap; `files` None opens the lid.
    pub(crate) fn set_disc(&mut self, files: Option<Files>) -> FbStatus {
        let Some(files) = files else {
            self.dc.swap_disc(None, SWAP_FIELDS);
            return FbStatus::Ok;
        };
        let (disc, id) = match open_disc(&files) {
            Ok(d) => d,
            Err(NotFound::NotDreamcast) => return FbStatus::ErrRom,
            Err(NotFound::ReadError) => return FbStatus::ErrIo,
        };
        let same_set = id.maker == self.id.maker
            && match (id.set_size, self.id.set_size) {
                (Some(a), Some(b)) => a == b,
                _ => true,
            };
        if !same_set {
            return FbStatus::ErrRom;
        }
        self.dc.swap_disc(Some(disc), SWAP_FIELDS);
        self.files = files;
        self.id = id;
        FbStatus::Ok
    }

    /// The app's ports into Maple's pads.
    fn apply_input(&mut self) {
        for (pad, p) in self.dc.bus.maple.pads.iter_mut().zip(&self.ports) {
            *pad = pad_for(p);
        }
    }

    /// The scanned-out picture into the fixed buffer, cropped to the max size.
    fn picture(&mut self) {
        let f = self.dc.bus.pvr.scan_out(&self.dc.bus.vram);
        let (w, h) = (f.width.min(MAX_W), f.height.min(MAX_H));
        for y in 0..h {
            let src = &f.rgba[y * f.width * 4..][..w * 4];
            self.frame[y * w * 4..][..w * 4].copy_from_slice(src);
        }
        self.size = (w as u32, h as u32);
    }
}

/// A machine booted from `files`, with orange-sw drawing every render.
fn boot(files: &Files) -> Result<(Dreamcast, Identity), FbStatus> {
    files.failed.store(false, Ordering::Relaxed);
    let (disc, id) = open_disc(files).map_err(|e| if e == NotFound::ReadError { FbStatus::ErrIo } else { FbStatus::ErrRom })?;
    let mut dc =
        Dreamcast::with_disc(disc).map_err(|_| if files.failed.load(Ordering::Relaxed) { FbStatus::ErrIo } else { FbStatus::ErrRom })?;
    dc.render_hook = Some(Box::new(orange_sw::render_job));
    Ok((dc, id))
}

/// Runs `f` on a live core: NULL or poisoned gives `dead`; a panic poisons it (CORE-ABI v1.0).
pub fn with<T>(core: *mut Core, dead: T, f: impl FnOnce(&mut Core) -> T) -> T {
    let Some(c) = (unsafe { core.as_mut() }) else { return dead };
    if c.poisoned {
        return dead;
    }
    match catch_unwind(AssertUnwindSafe(|| f(c))) {
        Ok(v) => v,
        Err(_) => {
            c.poisoned = true;
            dead
        }
    }
}

/// `with` for a call that returns a status: a poisoned core is `FB_ERR_PANIC`, NULL `FB_ERR_ARG`.
pub fn status(core: *mut Core, f: impl FnOnce(&mut Core) -> FbStatus) -> FbStatus {
    if core.is_null() {
        return FbStatus::ErrArg;
    }
    with(core, FbStatus::ErrPanic, f)
}

/// snprintf for the identity calls.
pub unsafe fn put(s: &str, out: *mut c_char, cap: usize) -> usize {
    unsafe { put_str(s, out, cap) }
}

/// The FbFile array of a call, or None (FB_ERR_ARG).
pub(crate) unsafe fn files(files: *const FbFile, count: usize) -> Option<Files> {
    unsafe { Files::new(files, count) }
}

/// One port as Maple's pad (part 1's mapping): the face buttons by position, the triggers' travel
/// as max(axis, full if the bit is set) (rule (a)), the stick 0..255 with 128 at rest.
fn pad_for(p: &Port) -> Pad {
    // the ABI's bit -> the controller's button (by position)
    const MAP: [(u32, u16); 9] = [
        (1 << 1, maple::BUTTON_A),  // south
        (1 << 0, maple::BUTTON_B),  // east
        (1 << 11, maple::BUTTON_X), // west
        (1 << 10, maple::BUTTON_Y), // north
        (1 << 3, maple::BUTTON_START),
        (1 << 4, maple::BUTTON_RIGHT),
        (1 << 5, maple::BUTTON_LEFT),
        (1 << 6, maple::BUTTON_UP),
        (1 << 7, maple::BUTTON_DOWN),
    ];
    let stick = |v: i16| ((v as i32 + 32768) >> 8) as u8;
    let travel = |v: i16, bit: bool| if bit { 255 } else { (v.max(0) as u32 * 255 / 32767) as u8 };
    Pad {
        connected: p.plugged,
        buttons: MAP.iter().filter(|(bit, _)| p.mask & bit != 0).fold(0, |b, (_, btn)| b | btn),
        ltrigger: travel(p.axes[4], p.mask & 1 << 12 != 0),
        rtrigger: travel(p.axes[5], p.mask & 1 << 13 != 0),
        joyx: stick(p.axes[0]),
        joyy: stick(p.axes[1]),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_device_information_gives_disc_and_set() {
        assert_eq!(disc_of("5EE7 GD-ROM1/2  "), (1, Some(2)), "a real two-disc set's disc 1");
        assert_eq!(disc_of("5EE7 GD-ROM2/2"), (2, Some(2)));
        assert_eq!(disc_of("8B40 GD-ROM2/3"), (2, Some(3)), "ip0000.bin.html's example");
        assert_eq!(disc_of("0000 CD-ROM1/1"), (1, Some(1)), "ours");
        assert_eq!(disc_of("GD-ROM1/1"), (1, Some(1)));
        assert_eq!(disc_of("junk"), (0, None));
        assert_eq!(disc_of("5EE7 GD-ROM123/2"), (0, None));
    }

    #[test]
    fn the_mask_and_axes_map_by_position_and_travel() {
        let p = Port { plugged: true, mask: 1 << 1 | 1 << 0 | 1 << 11 | 1 << 10 | 1 << 3 | 1 << 6, axes: [-32768, 32767, 0, 0, 16384, 0] };
        let pad = pad_for(&p);
        let want = maple::BUTTON_A | maple::BUTTON_B | maple::BUTTON_X | maple::BUTTON_Y | maple::BUTTON_START | maple::BUTTON_UP;
        assert_eq!(pad.buttons, want);
        assert_eq!((pad.joyx, pad.joyy), (0, 255));
        assert_eq!((pad.ltrigger, pad.rtrigger), (127, 0), "half travel on L, R released");
        // the bit alone is full travel; the bumpers (8, 9) and Select (2) are ignored
        let q = Port { plugged: true, mask: 1 << 13 | 1 << 8 | 1 << 9 | 1 << 2, axes: [0; 6] };
        let pad = pad_for(&q);
        assert_eq!((pad.buttons, pad.rtrigger, pad.ltrigger, pad.joyx, pad.joyy), (0, 255, 0, 128, 128));
        assert!(!pad_for(&Port { plugged: false, ..q }).connected);
    }
}
