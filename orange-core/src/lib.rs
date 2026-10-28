//! Orange's Dreamcast: the machine without a GPU dependency.

pub mod aica;
pub mod boot;
pub mod bus;
pub mod disc;
pub mod holly;
pub mod maple;
pub mod onchip;
pub mod pvr;
pub mod sh4;
pub mod state;

use std::io;
use std::path::Path;

/// SH-4 instructions per NTSC field: 200 MHz / 59.94 Hz, at one instruction a cycle until M1's costs.
pub const CYCLES_PER_FIELD: u64 = 3_336_670;
/// The AICA's ARM is run in slices of this many SH-4 cycles (ours).
const AICA_SLICE: u64 = 2048;

/// Our programs' mailbox (tests/roms/common): magic `OTTY`, then a heartbeat, a status and a count.
pub const MAILBOX: u32 = 0x8CFF_0000;
pub const MAILBOX_MAGIC: u32 = u32::from_le_bytes(*b"OTTY");
/// `orange-mkdisc`'s IP.BIN maker and product fields (mkdisc.rs): our own programs
/// (`Dreamcast::own_program`).
pub const OWN_MAKER: &str = "ORANGE HOMEBREW";
pub const OWN_PRODUCT: &str = "T-ORANGE";

pub struct Dreamcast {
    pub cpu: sh4::Sh4,
    pub bus: bus::Machine,
    pub hle: boot::Hle,
    pub disc: Option<disc::Disc>,
    /// Fields run.
    pub field: u64,
    /// When set, the last instructions run (diagnostics; see `PcRing`).
    pub pc_ring: Option<PcRing>,
    /// When set, R0-R15 each time the instruction at this PC is about to run, the first 65536.
    /// Our own programs only (`own_program`): on any other disc nothing is recorded.
    pub regs_at: Option<(u32, Vec<[u32; 16]>)>,
    /// The renderer: given each render started (STARTRENDER) and video RAM (its 32-bit view).
    /// orange-core has no renderer of its own; without a hook renders are dropped.
    pub render_hook: Option<RenderHook>,
}

pub type RenderHook = Box<dyn FnMut(&pvr::RenderJob, &mut [u8])>;

/// The last `PcRing::LEN` instructions run as their PCs, frozen at the first jump into the boot ROM
/// area (physical 0-1FFFFFh), where no program should go once booted, at a branch to itself (the
/// same entry twice running), or 16 instructions after a watched access. No opcodes: a title's
/// instructions are never decoded or printed (2026-10-21). On a title the ring holds
/// PCs only: SR and R0-R15 are recorded for our own programs alone (`own_program`; rule of
/// 2026-10-28; CLEAN-ROOM).
/// SR and R0-R15 after an instruction, kept only on our own programs.
pub type RingRegs = (u32, [u32; 16]);

#[derive(Clone, Debug, Default)]
pub struct PcRing {
    pub ring: std::collections::VecDeque<(u32, Option<RingRegs>)>, // pc, (sr, r) on our programs
    /// The PC that froze the ring.
    pub frozen_at: Option<u32>,
    /// The field it froze in and the rule that froze it.
    pub frozen_by: Option<(u64, &'static str)>,
    /// Also freeze at the first exception or interrupt (`--pcs-exc`).
    pub freeze_on_exception: bool,
    /// With `freeze_on_exception`, only an exception with this code (`--pcs-exc=CODE`).
    pub exception_code: Option<u32>,
    /// Freeze when the PC enters [lo, hi] from outside it, from this field on (`--pcs-enter`).
    pub freeze_enter: Option<(u32, u32, u64)>,
    /// With `freeze_enter`: instructions to keep recording after the entry (`+N`).
    pub enter_after: u32,
    /// With `freeze_enter`: entries to let pass before the one that counts (`#K` = K - 1).
    pub enter_skip: u32,
    /// Instructions run since the entry.
    pub since_enter: Option<u32>,
    /// Instructions run since the watched access (the ring freezes `AFTER_HIT` later).
    pub after_hit: u32,
}

impl PcRing {
    pub const LEN: usize = 2048;
    pub const AFTER_HIT: u32 = 16;
}

impl Default for Dreamcast {
    fn default() -> Self {
        Self::new()
    }
}

/// What our programs report through the mailbox.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Mailbox {
    pub heartbeat: u32,
    pub status: u32,
    pub failures: u32,
}

impl Dreamcast {
    /// A machine at reset with our ROM image (no disc).
    pub fn new() -> Self {
        let mut dc = Dreamcast {
            cpu: sh4::Sh4::new(),
            bus: bus::Machine::new(),
            hle: boot::Hle::default(),
            disc: None,
            field: 0,
            pc_ring: None,
            regs_at: None,
            render_hook: None,
        };
        boot::install(&mut dc);
        dc
    }

    /// A machine booted from a disc image through the HLE boot.
    pub fn with_disc(mut disc: disc::Disc) -> io::Result<Self> {
        let mut dc = Dreamcast::new();
        boot::boot_disc(&mut dc, &mut disc)?;
        dc.disc = Some(disc);
        Ok(dc)
    }

    pub fn open(path: &Path) -> io::Result<Self> {
        Self::with_disc(disc::open(path)?)
    }

    /// Whether the machine runs one of our own MIT programs: no disc (our ROM image alone), or a
    /// disc whose IP.BIN carries `orange-mkdisc`'s maker and product. The only gate on recording
    /// registers (`PcRing`, `regs_at`); a title's registers are never stepped (rule of
    /// 2026-10-28).
    pub fn own_program(&self) -> bool {
        match (&self.disc, &self.hle.meta) {
            (None, _) => true,
            (Some(_), Some(m)) => m.maker_id == OWN_MAKER && m.product == OWN_PRODUCT,
            (Some(_), None) => false,
        }
    }

    /// Runs one field's worth of instructions.
    pub fn run_field(&mut self) {
        let end = self.cpu.cycles + CYCLES_PER_FIELD;
        // The display's two raster events this field (Holly status bits; see holly.rs)
        let start = self.cpu.cycles - self.cpu.cycles % CYCLES_PER_FIELD;
        let lines = self.bus.pvr.reg(pvr::VO_FULL_SIZE) >> 16 & 0x3FF;
        let lines = if lines == 0 { 525 } else { lines as u64 + 1 };
        let ev = self.bus.pvr.reg(pvr::SPG_VBLANK_INT);
        let at = |line: u32| start + (line as u64).min(lines - 1) * CYCLES_PER_FIELD / lines;
        let mut events = [(at(ev & 0x3FF), holly::IST_RASTER_BOTTOM), (at(ev >> 16 & 0x3FF), holly::IST_RASTER_TOP)];
        events.sort_by_key(|e| e.0);
        let mut next_ev = 0;
        self.bus.holly.log_field = self.field;
        if let Some(l) = self.bus.aica.reg_log.as_mut() {
            l.field = self.field as u32;
        }
        let own = self.own_program();
        while self.cpu.cycles < end {
            self.bus.onchip.now = self.cpu.cycles;
            if self.bus.watch.is_some() {
                self.bus.watch_pc = self.cpu.pc;
            }
            if let Some((at, seen)) = self.regs_at.as_mut()
                && own
                && self.cpu.pc == *at
                && seen.len() < 65_536
            {
                seen.push(self.cpu.r);
            }
            let taken = self.cpu.exc_log.len();
            self.cpu.step(&mut self.bus);
            if self.bus.holly.log.is_some()
                && let Some(&(code, spc, _)) = self.cpu.exc_log.get(taken)
            {
                self.bus.holly.note(format!("exception {code:03X} at {spc:08X}"));
            }
            if let Some(r) = self.pc_ring.as_mut()
                && r.frozen_at.is_none()
            {
                let entry = (self.cpu.cur_pc, own.then_some((self.cpu.sr, self.cpu.r)));
                if r.ring.back() == Some(&entry) {
                    // the same entry again: a branch to itself (a halt)
                    r.frozen_at = Some(self.cpu.cur_pc);
                    r.frozen_by = Some((self.field, "a branch to itself"));
                } else {
                    if r.ring.len() == PcRing::LEN {
                        r.ring.pop_front();
                    }
                    r.ring.push_back(entry);
                }
                if self.bus.watch_hit.is_some() {
                    r.after_hit += 1;
                }
                let entered = r.freeze_enter.is_some_and(|(lo, hi, from)| {
                    let inside = |pc: u32| (lo..=hi).contains(&pc);
                    // from the title's own code (at or above 8C010000h) only: returns from our
                    // stubs in the system area do not count
                    let from_ram = self.cpu.cur_pc & 0x1C00_0000 == 0x0C00_0000 && self.cpu.cur_pc & 0x00FF_FFFF >= 0x1_0000;
                    self.field >= from && inside(self.cpu.pc) && !inside(self.cpu.cur_pc) && from_ram
                });
                // --pcs-enter ...#K: the K-th entry; ...+N: keep recording N instructions past it
                let entered = if entered && r.since_enter.is_none() && r.enter_skip > 0 {
                    r.enter_skip -= 1;
                    false
                } else {
                    entered
                };
                if entered && r.since_enter.is_none() {
                    r.since_enter = Some(0);
                } else if let Some(n) = r.since_enter.as_mut() {
                    *n += 1;
                }
                let rule = if self.cpu.pc & 0x1FFF_FFFF < 0x0020_0000 {
                    Some("a jump into the boot ROM area")
                } else if r.since_enter.is_some_and(|n| n >= r.enter_after) {
                    Some("--pcs-enter")
                } else if r.after_hit > PcRing::AFTER_HIT {
                    Some("the watch hit")
                } else if r.freeze_on_exception && self.cpu.exc_log.iter().any(|&(code, _, _)| r.exception_code.is_none_or(|c| c == code)) {
                    Some("an exception")
                } else {
                    None
                };
                if let Some(rule) = rule {
                    r.frozen_at = Some(self.cpu.pc);
                    r.frozen_by = Some((self.field, rule));
                }
            }
            if let Some(pc) = self.cpu.hle.take() {
                boot::syscall(self, pc);
            }
            if !self.bus.pvr.jobs.is_empty() {
                let jobs = std::mem::take(&mut self.bus.pvr.jobs);
                if let Some(hook) = self.render_hook.as_mut() {
                    for job in &jobs {
                        hook(job, &mut self.bus.vram);
                    }
                }
            }
            while next_ev < events.len() && self.cpu.cycles >= events[next_ev].0 {
                {
                    self.bus.holly.raise(events[next_ev].1);
                    self.bus.update_irl();
                }
                next_ev += 1;
            }
            if self.cpu.cycles >= self.bus.aica.cycles * aica::CLOCK_DIVIDER + AICA_SLICE {
                self.bus.aica.run_to(&mut self.bus.aram, self.cpu.cycles);
            }
            if self.cpu.cycles >= self.bus.onchip.next_event {
                self.bus.onchip.now = self.cpu.cycles;
                self.bus.onchip.service();
            }
            if let Some((level, code)) = self.bus.onchip.pending
                && self.cpu.accepts(level)
            {
                self.cpu.interrupt(code);
            }
        }
        if let Some(n) = self.hle.lid.as_mut()
            && *n != boot::LID_HELD
        {
            *n = n.saturating_sub(1);
            if *n == 0 {
                self.hle.lid = None;
            }
        }
        self.field += 1;
    }

    /// Changes the disc as a lid opening does: the drive reports its lid open for `fields`
    /// fields, then closed on `disc`; with no disc the lid stays open (CORE-ABI v1.3's swap).
    /// Reads fail while it is open.
    pub fn swap_disc(&mut self, disc: Option<disc::Disc>, fields: u32) {
        self.hle.lid = Some(if disc.is_some() { fields.max(1) } else { boot::LID_HELD });
        self.disc = disc;
    }

    /// The disc a state belongs to (`state::GAME_ID`): IP.BIN's product number and version, then
    /// FNV-1a 64s of its device information and title. Zeros with no disc.
    pub fn game_id(&self) -> [u8; state::GAME_ID] {
        let mut id = [0u8; state::GAME_ID];
        let Some(m) = &self.hle.meta else { return id };
        let fnv = |s: &str| s.bytes().fold(0xCBF2_9CE4_8422_2325u64, |h, b| (h ^ b as u64).wrapping_mul(0x0000_0100_0000_01B3));
        for (at, len, src) in [(0, 10, m.product.as_bytes()), (10, 6, m.version.as_bytes())] {
            let n = src.len().min(len);
            id[at..at + n].copy_from_slice(&src[..n]);
        }
        id[16..24].copy_from_slice(&fnv(&m.device_info).to_le_bytes());
        id[24..].copy_from_slice(&fnv(&m.title).to_le_bytes());
        id
    }

    /// The machine as a save state (`state`), taken between fields: the CPU, the memories and
    /// devices, the HLE's open requests and the drive's lid, the field count. Not the disc, the
    /// flash or the VMUs (the apps keep those), not host inputs, not diagnostics.
    pub fn save_state(&self) -> Vec<u8> {
        use state::{Field, Writer};
        let mut w = Writer::new();
        w.bytes(state::MAGIC);
        state::VERSION.put(&mut w);
        self.game_id().put(&mut w);
        w.section(b"SH4 ", |w| self.cpu.put(w));
        w.section(b"BUS ", |w| self.bus.put(w));
        w.section(b"HLE ", |w| self.hle.put(w));
        w.section(b"MISC", |w| self.field.put(w));
        w.buf
    }

    /// Loads a save state. One from another version or disc, or that does not parse whole, is
    /// refused and the machine left as it was.
    pub fn load_state(&mut self, data: &[u8]) -> Result<(), state::StateError> {
        let backup = self.save_state();
        match self.load_unchecked(data) {
            Ok(()) => Ok(()),
            Err(e) => {
                self.load_unchecked(&backup).expect("the machine's own state loads");
                Err(e)
            }
        }
    }

    fn load_unchecked(&mut self, data: &[u8]) -> Result<(), state::StateError> {
        use state::{Field, Reader, StateError};
        let mut r = Reader::new(data);
        if r.take(8).map_err(|_| StateError::NotAState)? != state::MAGIC {
            return Err(StateError::NotAState);
        }
        let mut version = 0u32;
        version.get(&mut r)?;
        if version != state::VERSION {
            return Err(StateError::Version(version));
        }
        let mut id = [0u8; state::GAME_ID];
        id.get(&mut r)?;
        if id != self.game_id() {
            return Err(StateError::OtherGame(id));
        }
        r.section(b"SH4 ", |r| self.cpu.get(r))?;
        r.section(b"BUS ", |r| self.bus.get(r))?;
        r.section(b"HLE ", |r| self.hle.get(r))?;
        r.section(b"MISC", |r| self.field.get(r))?;
        if !r.done() {
            return Err(StateError::Short);
        }
        Ok(())
    }

    /// The text our programs sent through the SCIF.
    pub fn tty(&self) -> String {
        String::from_utf8_lossy(&self.bus.serial).into_owned()
    }

    /// Our programs' mailbox, if one has been set up.
    pub fn mailbox(&mut self) -> Option<Mailbox> {
        if self.bus.read32(MAILBOX) != MAILBOX_MAGIC {
            return None;
        }
        Some(Mailbox {
            heartbeat: self.bus.read32(MAILBOX + 4),
            status: self.bus.read32(MAILBOX + 8),
            failures: self.bus.read32(MAILBOX + 12),
        })
    }
}
