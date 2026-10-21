//! The physical memory map (MMU off) and the on-chip registers in P4.
//!
//! Sources: SH7750 hardware manual (REJ09B0366) section 3 (P0-P4 and area 7 = P4) and the SCIF's
//! register table (section 16); Marcus Comstedt, "Dreamcast memory map" (mc.pp.se/dc/memory.html,
//! modified 2000-11-18): areas 0 (boot ROM 2 MB, flash 256 KB, hardware registers), 1 (video RAM,
//! 8 MB), 3 (system RAM, 16 MB), 4 (tile accelerator input). Everything not modelled yet is a plain
//! register file, counted in `unmodelled`, so tests can see what a program touched.
//!
//! The CPU resolves virtual addresses (`sh4::mmu`): the bus sees physical addresses, or P4 addresses
//! for the on-chip modules (`onchip`). The CCN registers stay in the CPU.

use crate::holly::Holly;
use crate::onchip::OnChip;
use crate::pvr::{self, Pvr};
use crate::sh4::Bus;
use std::collections::{BTreeMap, HashMap};

pub const RAM_SIZE: usize = 16 << 20;
pub const ROM_SIZE: usize = 2 << 20;
pub const FLASH_SIZE: usize = 256 << 10;
pub const VRAM_SIZE: usize = 8 << 20;
/// Sound RAM: 2 MB (Comstedt's hardware page) at 00800000h (inferred: every G2 DMA destination the
/// titles use lies in 00800000h-009FFFFFh).
pub const ARAM_BASE: u32 = 0x0080_0000;
pub const ARAM_SIZE: usize = 2 << 20;
/// Holly's channel-2 DMA registers (determined by testing; `Machine::ch2_dma`).
pub const CH2_DMA_DEST: u32 = 0x005F_6800;
pub const CH2_DMA_LEN: u32 = 0x005F_6804;
pub const CH2_DMA_START: u32 = 0x005F_6808;

/// SCIF (manual table 16.2): the transmit FIFO data register and the status register.
pub const SCFTDR2: u32 = 0xFFE8_000C;
pub const SCFSR2: u32 = 0xFFE8_0010;
pub const SCSCR2: u32 = 0xFFE8_0008;
/// SCFSR2's TEND and TDFE: the transmitter is always empty and ready (output is immediate).
const SCFSR2_READY: u16 = 0x0060;

pub struct Machine {
    pub ram: Vec<u8>,
    pub rom: Vec<u8>,
    pub flash: Vec<u8>,
    /// The flash was written or erased (FLASHROM) since the apps last read it (`sram_dirty`).
    pub flash_dirty: bool,
    pub vram: Vec<u8>,
    pub aram: Vec<u8>,
    /// The G2 bus DMA (observed; holly/g2dma.rs).
    pub g2dma: crate::holly::g2dma::G2Dma,
    /// The AICA: its register file and its ARM (aica/).
    pub aica: crate::aica::Aica,
    /// The width of the register access under way (Other targets), for the AICA's shared file.
    reg_n: usize,
    /// Bytes sent through the SCIF: our programs' TTY.
    pub serial: Vec<u8>,
    /// TMU, INTC, RTC, DMAC and the other P4 modules.
    pub onchip: OnChip,
    /// The PowerVR2's registers (A05F8000h-A05F9FFFh) and scan-out.
    pub pvr: Pvr,
    /// Holly's interrupt controller (observed; see holly.rs).
    pub holly: Holly,
    /// The Maple bus (maple.rs) and its descriptor-list register.
    pub maple: crate::maple::Maple,
    mdstar: u32,
    /// Registers and areas not modelled yet, by address (all access sizes share one map).
    regs: HashMap<u32, u32>,
    /// Accesses that went to `regs`.
    pub unmodelled: u64,
    /// Value-variation experiments (diagnostics, `--reg-read`; empty by default): an unmodelled
    /// register reads this value instead of its last write.
    pub reg_reads: std::collections::HashMap<u32, u32>,
    /// Writes into the boot ROM (ignored).
    pub rom_writes: u64,
    /// When set, every access that went to `regs`, by address (area 4, the tile accelerator's
    /// input, by 16 MB block): what a title touches, for "observed from <title>" notes.
    pub access_log: Option<BTreeMap<u32, RegAccess>>,
    /// A physical range to watch (diagnostics): the first unmodelled access in it is kept in
    /// `watch_hit` as (address, written value or None for a read).
    pub watch: Option<(u32, u32)>,
    pub watch_hit: Option<(u32, Option<u32>)>,
    /// Accesses in `watch` to let pass before `watch_hit` is taken.
    pub watch_skip: u64,
    /// Count only writes in `watch` (diagnostics).
    pub watch_writes_only: bool,
    /// Writes into RAM inside `watch` as (PC, address, value, writer), the first `WATCH_WRITES`
    /// (diagnostics); the writer is "cpu" or the DMA that wrote it (`dma_src`), and
    /// `watch_writes_total` counts them all.
    pub watch_writes: Vec<(u32, u32, u32, &'static str)>,
    /// The bus master writing RAM now when it is not the CPU (a DMA, or our HLE GD-ROM read), and
    /// the RAM span it has written: (lowest, highest, bytes). Diagnostics, for the event log.
    dma_src: Option<&'static str>,
    dma_span: Option<(u32, u32, u64)>,
    pub watch_writes_total: u64,
    /// Every distinct PC that accessed a register inside `watch`, with its access count and the
    /// last value read or written (diagnostics: which code tests a status register).
    pub watch_pcs: BTreeMap<u32, (u64, u32)>,
    /// When set, every write into area 4 (the tile accelerator's input) as (address, value), in
    /// order (diagnostics: the TA stream a title sends, for observed-from-title notes).
    pub ta_dump: Option<Vec<(u32, u32)>>,
    /// The instruction being run, kept up to date only while `watch` is set.
    pub watch_pc: u32,
    /// When set, the SH-4's (and its DMAC's) reads of sound RAM by address (diagnostics: which
    /// word a title polls).
    pub aram_reads: Option<HashMap<u32, u64>>,
    /// When set, every data read (instruction fetches excluded) by physical address, with its
    /// count and the last value read (the stall census, 2026-10-21; runtime values only).
    pub hot_reads: Option<HashMap<u32, (u64, u32)>>,
    /// When set, data reads of the system area (8C000000h-8C00FFFFh) against the state our HLE
    /// boot left (the stall census, group A, 2026-10-21; runtime values only).
    pub sys_reads: Option<Box<SysReads>>,
    /// True while the CPU fetches an instruction, so `hot_reads` counts data only.
    fetching: bool,
}

/// One address's accesses in `Machine::access_log`.
#[derive(Clone, Debug, Default)]
pub struct RegAccess {
    pub reads: u64,
    pub writes: u64,
    pub first_write: Option<u32>,
    pub last_write: Option<u32>,
}

impl Default for Machine {
    fn default() -> Self {
        Self::new()
    }
}

enum Target {
    Ram(usize),
    Rom(usize),
    Flash(usize),
    Vram(usize),
    Aram(usize),
    /// A P4 / area 7 register, by its P4 address.
    P4(u32),
    /// Anything else, by physical address.
    Other(u32),
}

impl Machine {
    pub fn new() -> Self {
        Machine {
            ram: vec![0; RAM_SIZE],
            rom: vec![0; ROM_SIZE],
            flash: vec![0xFF; FLASH_SIZE],
            flash_dirty: false,
            vram: vec![0; VRAM_SIZE],
            aram: vec![0; ARAM_SIZE],
            g2dma: Default::default(),
            aica: Default::default(),
            reg_n: 4,
            serial: Vec::new(),
            onchip: OnChip::default(),
            pvr: Pvr::default(),
            holly: Holly::default(),
            maple: Default::default(),
            mdstar: 0,
            regs: HashMap::new(),
            unmodelled: 0,
            reg_reads: std::collections::HashMap::new(),
            rom_writes: 0,
            access_log: None,
            watch: None,
            watch_hit: None,
            watch_skip: 0,
            watch_writes_only: false,
            watch_writes: Vec::new(),
            dma_src: None,
            dma_span: None,
            watch_pcs: BTreeMap::new(),
            watch_pc: 0,
            ta_dump: None,
            aram_reads: None,
            hot_reads: None,
            sys_reads: None,
            watch_writes_total: 0,
            fetching: false,
        }
    }

    /// Drives the SH-4's IRL lines from Holly's pending interrupts.
    pub fn update_irl(&mut self) {
        let level = self.holly.irl();
        if level != self.onchip.intc.irl {
            self.onchip.intc.irl = level;
            self.onchip.refresh();
        }
    }

    /// Takes `watch_hit` once the watched range has let `watch_skip` accesses pass.
    fn watch_access(&mut self, a: u32, write: Option<u32>) {
        if let Some((lo, hi)) = self.watch
            && (lo..=hi).contains(&a)
            && self.watch_hit.is_none()
            && (write.is_some() || !self.watch_writes_only)
        {
            if self.watch_skip == 0 {
                self.watch_hit = Some((a, write));
            } else {
                self.watch_skip -= 1;
            }
        }
    }

    fn log_access(&mut self, a: u32, write: Option<u32>) {
        self.watch_access(a, write);
        let Some(log) = self.access_log.as_mut() else { return };
        let key = if a >> 26 == 4 { a & 0xFF00_0000 } else { a };
        let e = log.entry(key).or_default();
        match write {
            Some(v) => {
                e.writes += 1;
                e.first_write.get_or_insert(v);
                e.last_write = Some(v);
            }
            None => e.reads += 1,
        }
    }

    #[inline]
    fn decode(addr: u32) -> Target {
        if addr >= 0xE000_0000 {
            return Target::P4(addr);
        }
        let p = addr & 0x1FFF_FFFF;
        match p >> 26 {
            0 if (p as usize) < ROM_SIZE => Target::Rom(p as usize),
            0 if ((p as usize) - ROM_SIZE) < FLASH_SIZE => Target::Flash(p as usize - ROM_SIZE),
            0 if (ARAM_BASE..ARAM_BASE + ARAM_SIZE as u32).contains(&p) => Target::Aram((p - ARAM_BASE) as usize),
            // Address bit 24 picks the 32-bit interface; `vram` is stored in its order (pvr.rs).
            1 if p & 0x0100_0000 != 0 => Target::Vram((p as usize) & (VRAM_SIZE - 1)),
            1 => Target::Vram(pvr::vram64_to_32((p as usize) & (VRAM_SIZE - 1))),
            3 => Target::Ram((p as usize) & (RAM_SIZE - 1)),
            7 => Target::P4(p | 0xE000_0000),
            _ => Target::Other(p),
        }
    }

    fn reg_read(&mut self, a: u32) -> u32 {
        let v = self.reg_read_inner(a);
        self.note_watch_pc(a, v);
        v
    }

    fn note_watch_pc(&mut self, a: u32, v: u32) {
        if let Some((lo, hi)) = self.watch
            && (lo..=hi).contains(&a)
            && (self.watch_pcs.len() < 256 || self.watch_pcs.contains_key(&self.watch_pc))
        {
            let e = self.watch_pcs.entry(self.watch_pc).or_default();
            e.0 += 1;
            e.1 = v;
        }
    }

    fn reg_read_inner(&mut self, a: u32) -> u32 {
        match a {
            SCFSR2 => SCFSR2_READY as u32,
            SCSCR2 => (self.onchip.scif_tie as u32) << 7 | self.onchip.read(a) & !0x80,
            0xFF80_0000..=0xFFFF_FFFF => self.onchip.read(a),
            a if Holly::owns(a) => {
                self.log_access(a, None);
                self.holly.read(a)
            }
            crate::maple::MDSTAR => self.mdstar,
            crate::maple::MDST => 0, // the DMA has always finished
            a if crate::aica::Aica::owns(a) => {
                self.log_access(a, None);
                self.aica.read(a, self.reg_n)
            }
            a if crate::holly::g2dma::G2Dma::owns(a) => {
                self.log_access(a, None);
                self.g2dma.read(a)
            }
            pvr::SPG_STATUS => {
                self.log_access(a, None);
                let into = self.onchip.now % crate::CYCLES_PER_FIELD;
                self.pvr.scanline(into, crate::CYCLES_PER_FIELD)
            }
            0x005F_8000..=0x005F_9FFF => {
                self.log_access(a, None);
                self.pvr.reg(a & !3)
            }
            _ => {
                self.unmodelled += 1;
                self.log_access(a, None);
                match self.reg_reads.get(&a) {
                    Some(&v) => v,
                    None => self.regs.get(&a).copied().unwrap_or(0),
                }
            }
        }
    }

    fn reg_write(&mut self, a: u32, v: u32) {
        self.note_watch_pc(a, v);
        self.reg_write_inner(a, v);
    }

    fn reg_write_inner(&mut self, a: u32, v: u32) {
        match a {
            SCFTDR2 => self.serial.push(v as u8),
            SCFSR2 => {} // flags clear on write; ours are always "ready"
            SCSCR2 => {
                self.onchip.scif_tie = v & 0x80 != 0;
                self.onchip.write(a, v);
            }
            0xFF80_0000..=0xFFFF_FFFF => {
                if let Some(ch) = self.onchip.write(a, v) {
                    self.run_dma(ch);
                }
            }
            a if Holly::owns(a) => {
                self.log_access(a, Some(v));
                self.holly.write(a, v);
                self.update_irl();
            }
            crate::maple::MDSTAR => self.mdstar = v & 0x1FFF_FFE0,
            CH2_DMA_START if v & 1 != 0 => {
                self.log_access(a, Some(v));
                self.ch2_dma();
            }
            crate::maple::MDST => {
                if v & 1 != 0 {
                    let mut m = std::mem::take(&mut self.maple);
                    self.dma_begin("maple");
                    m.dma(self, self.mdstar);
                    self.dma_end(format!("list {:08X}", self.mdstar));
                    self.maple = m;
                }
            }
            a if crate::aica::Aica::owns(a) => {
                self.log_access(a, Some(v));
                if a & !3 == crate::aica::ARM_RESET {
                    self.aica.note(format!("cycle {} sh4 writes 00702C00h = {v:08X}", self.onchip.now));
                }
                self.aica.write(a, v, self.reg_n);
            }
            a if crate::holly::g2dma::G2Dma::owns(a) => {
                self.log_access(a, Some(v));
                if let Some((ch, g2, sys, len)) = self.g2dma.write(a, v) {
                    self.aica.note(format!("cycle {} G2 DMA {sys:08X} -> {g2:08X} length {len:X}", self.onchip.now));
                    self.dma_begin(["g2 ch0", "g2 ch1", "g2 ch2", "g2 ch3"][ch & 3]);
                    for i in (0..len).step_by(4) {
                        let w = self.read32(sys.wrapping_add(i));
                        self.write32(g2.wrapping_add(i), w);
                    }
                    self.dma_end(format!("sys {sys:08X} -> g2 {g2:08X} length {len:X}"));
                    if ch == 0 {
                        self.holly.raise(crate::holly::IST_G2_CH0_END);
                        self.update_irl();
                    }
                }
            }
            0x005F_8000..=0x005F_9FFF => {
                self.log_access(a, Some(v));
                if self.holly.log.is_some() && a < 0x005F_9000 {
                    self.holly.note(format!("pvr write {a:08X} = {v:08X}"));
                }
                self.pvr.set_reg(a & !3, v);
                if a & !3 == pvr::STARTRENDER {
                    // the render is queued for the renderer (Dreamcast::render_hook) and taken as
                    // done at once: its end raises bit 2 (hypothesis, holly::IST_RENDER_DONE)
                    let job = self.pvr.render_job();
                    self.pvr.jobs.push(job);
                    self.holly.raise(crate::holly::IST_RENDER_DONE);
                    self.update_irl();
                }
            }
            a if a >> 26 == 4 => {
                if let Some(d) = self.ta_dump.as_mut() {
                    d.push((a, v));
                }
                match a & 0x01FF_FFFF {
                    // the polygon path (observed: only kinds 0, 4 and 7 arrive here)
                    0..=0x007F_FFFF => {
                        let bits = self.pvr.ta.write(v);
                        if bits != 0 {
                            self.holly.raise(bits);
                            self.update_irl();
                        }
                    }
                    // texture memory, written directly (observed: RE:CV writes its textures at
                    // 11000000h + the address its texture words give); **hypothesis:** through the
                    // 64-bit interface, as the renderer reads textures
                    o @ 0x0100_0000.. => {
                        for (i, b) in v.to_le_bytes().iter().enumerate() {
                            let at = pvr::vram64_to_32((o as usize + i) & (VRAM_SIZE - 1));
                            self.vram[at] = *b;
                        }
                    }
                    _ => {
                        self.unmodelled += 1;
                        self.log_access(a, Some(v));
                    }
                }
            }
            _ => {
                self.unmodelled += 1;
                self.log_access(a, Some(v));
                // Holly's system, G1, G2 and PVR-interface blocks: a DMA we don't model starts
                // here, so it shows in the event log (diagnostics)
                if self.holly.log.is_some() && (0x005F_6800..=0x005F_7FFF).contains(&a) {
                    self.holly.note(format!("unmodelled write {a:08X} = {v:08X}"));
                }
                self.regs.insert(a, v);
            }
        }
    }

    /// Runs a DMAC channel's auto-request transfer to its end at once (14.3), then sets TE.
    fn run_dma(&mut self, ch: usize) {
        let c = self.onchip.dmac.ch[ch].clone();
        let unit: u32 = match (c.chcr >> 4) & 7 {
            0 => 8,
            1 => 1,
            2 => 2,
            3 => 4,
            _ => 32,
        };
        let count = if c.dmatcr == 0 { 1 << 24 } else { c.dmatcr };
        let step = |mode: u32| -> i64 {
            match mode {
                1 => unit as i64,
                2 => -(unit as i64),
                _ => 0,
            }
        };
        let (ds, ss) = (step((c.chcr >> 14) & 3), step((c.chcr >> 12) & 3));
        let (mut s, mut d) = (c.sar, c.dar);
        self.dma_begin(["dmac ch0", "dmac ch1", "dmac ch2", "dmac ch3"][ch & 3]);
        for _ in 0..count {
            match unit {
                1 => {
                    let b = self.read8(s);
                    self.write8(d, b);
                }
                2 => {
                    let h = self.read16(s);
                    self.write16(d, h);
                }
                _ => {
                    for i in (0..unit).step_by(4) {
                        let w = self.read32(s.wrapping_add(i));
                        self.write32(d.wrapping_add(i), w);
                    }
                }
            }
            s = (s as i64 + ss) as u32;
            d = (d as i64 + ds) as u32;
        }
        self.dma_end(format!("sar {:08X} dar {:08X} count {count:X} x {unit} bytes chcr {:08X}", c.sar, c.dar, c.chcr));
        let c = &mut self.onchip.dmac.ch[ch];
        c.sar = s;
        c.dar = d;
        c.dmatcr = 0;
        c.chcr |= 2;
        self.onchip.refresh();
    }

    /// Holly's channel-2 DMA: the SH-4 DMAC's channel 2 (set for an external request) feeds the
    /// destination Holly holds. **Determined by testing (2026-10-19), meanings hypothesised:** a title sets
    /// SAR2 (the source), DMATCR2 and CHCR2, then writes 005F6800h (the destination: 10000000h,
    /// the TA's input), 005F6804h (the length in bytes) and 005F6808h = 1, and polls 6808h. Ours:
    /// the whole transfer at once in 32-byte units, SAR2 advanced, DMATCR2 = 0, CHCR2.TE set,
    /// 6808h back to 0, and Holly status bit 19 raised (`holly::IST_CH2_DMA_END`).
    fn ch2_dma(&mut self) {
        let dst = self.regs.get(&CH2_DMA_DEST).copied().unwrap_or(0);
        let len = self.regs.get(&CH2_DMA_LEN).copied().unwrap_or(0) & !31;
        self.regs.insert(CH2_DMA_START, 0);
        // The DMAC side (hardware manual 14.3.2, external request mode): the request is taken only
        // with DE = 1, DMAOR.DME = 1 and TE, NMIF, AE = 0; TE (CHCR bit 1) is set once DMATCR's
        // count is done, with a DMTE interrupt if IE is set. Ours counts DMATCR in 32-byte units.
        let c = self.onchip.dmac.ch[2].clone();
        let taken = c.chcr & 3 == 1 && self.onchip.dmac.dmaor & 7 == 1;
        if self.holly.log.is_some() {
            let (sar, tcr, chcr, or) = (c.sar, c.dmatcr, c.chcr, self.onchip.dmac.dmaor);
            self.holly.note(format!(
                "ch2 start dst {dst:08X} len {len:X} sar2 {sar:08X} dmatcr2 {tcr:X} chcr2 {chcr:08X} dmaor {or:04X} taken {taken}"
            ));
        }
        if !taken {
            return;
        }
        let units = (len / 32).min(if c.dmatcr == 0 { 1 << 24 } else { c.dmatcr });
        let len = units * 32;
        self.dma_begin("ch2");
        for i in (0..len).step_by(4) {
            let w = self.read32(c.sar.wrapping_add(i));
            self.write32(dst.wrapping_add(i), w);
        }
        self.dma_end(format!("src {:08X} dst {dst:08X} length {len:X}", c.sar));
        let c = &mut self.onchip.dmac.ch[2];
        c.sar = c.sar.wrapping_add(len);
        c.dmatcr = c.dmatcr.wrapping_sub(units) & 0x00FF_FFFF;
        if c.dmatcr == 0 {
            c.chcr |= 2;
        }
        self.onchip.refresh();
        self.holly.raise(crate::holly::IST_CH2_DMA_END);
        self.update_irl();
    }

    /// The diagnostics every RAM write passes, whoever writes it: the CPU, a DMA, or a loader
    /// (`watch`, `sys_reads`, and the span of the DMA running now).
    #[inline]
    fn note_ram_write(&mut self, o: usize, n: usize, v: u32) {
        let p = 0x0C00_0000 | o as u32;
        if let Some((lo, hi)) = self.watch {
            if (lo..=hi).contains(&p) {
                self.watch_writes_total += 1;
                if self.watch_writes.len() < WATCH_WRITES {
                    self.watch_writes.push((self.watch_pc, p, v, self.dma_src.unwrap_or("cpu")));
                }
                // in the event log too, so DMAs and interrupts fall in order around it
                if self.holly.log.is_some() {
                    let pc = self.watch_pc;
                    self.holly.note(format!("watch write {p:08X} = {v:08X} by {pc:08X} ({})", self.dma_src.unwrap_or("cpu")));
                }
            }
            // a RAM write is a hit too, so the PC ring freezes after it
            self.watch_access(p, Some(v));
        }
        if o < SYS_AREA
            && let Some(t) = self.sys_reads.as_mut()
        {
            for i in 0..n {
                t.written[o + i] = true;
            }
        }
        if self.dma_src.is_some() {
            let end = p + n as u32 - 1;
            let s = self.dma_span.get_or_insert((p, end, 0));
            s.0 = s.0.min(p);
            s.1 = s.1.max(end);
            s.2 += n as u64;
        }
    }

    /// Marks the start of a non-CPU writer (`dma_end` closes it); diagnostics only.
    pub fn dma_begin(&mut self, src: &'static str) {
        self.dma_src = Some(src);
        self.dma_span = None;
    }

    /// Closes `dma_begin`, logging the transfer and the RAM it wrote (`--event-log`).
    pub fn dma_end(&mut self, what: String) {
        let src = self.dma_src.take().unwrap_or("?");
        let span = match self.dma_span.take() {
            Some((lo, hi, n)) => format!("RAM {lo:08X}-{hi:08X} ({n:X} bytes)"),
            None => "no RAM".to_string(),
        };
        self.holly.note(format!("dma {src}: {what}; wrote {span}"));
    }

    /// Copies bytes into memory at a CPU address (loaders; RAM, VRAM, ROM and flash only).
    pub fn load(&mut self, addr: u32, data: &[u8]) {
        for (i, &b) in data.iter().enumerate() {
            let a = addr.wrapping_add(i as u32);
            match Self::decode(a) {
                Target::Ram(o) => {
                    self.ram[o] = b;
                    self.note_ram_write(o, 1, b as u32);
                }
                Target::Vram(o) => self.vram[o] = b,
                Target::Aram(o) => self.aram[o] = b,
                Target::Rom(o) => self.rom[o] = b,
                Target::Flash(o) => self.flash[o] = b,
                _ => panic!("load into unmapped address {a:08X}"),
            }
        }
    }

    /// Reads a word at a CPU address (diagnostics, tests).
    pub fn peek32(&mut self, addr: u32) -> u32 {
        self.read32(addr)
    }
}

macro_rules! access {
    ($read:ident, $read_inner:ident, $write:ident, $t:ty, $n:expr) => {
        #[inline]
        pub fn $read(&mut self, addr: u32) -> $t {
            let v = self.$read_inner(addr);
            if !self.fetching
                && let Some(h) = self.hot_reads.as_mut()
            {
                let e = h.entry(addr & 0x1FFF_FFFF).or_default();
                e.0 += 1;
                e.1 = v as u32;
            }
            v
        }
        #[inline]
        fn $read_inner(&mut self, addr: u32) -> $t {
            let get = |m: &[u8], o: usize| <$t>::from_le_bytes(m[o..o + $n].try_into().unwrap());
            match Self::decode(addr) {
                Target::Ram(o) => {
                    // The system area below IP.BIN (vectors, work RAM the boot ROM leaves)
                    if o < 0x8000 && self.access_log.is_some() {
                        self.log_access(0x0C00_0000 | o as u32, None);
                    }
                    let v = get(&self.ram, o);
                    if !self.fetching
                        && o < SYS_AREA
                        && let Some(t) = self.sys_reads.as_mut()
                    {
                        let unwritten = !(0..$n).any(|i| t.written[o + i]);
                        let boot = get(&t.boot, o) as u32;
                        let e = t.words.entry((o as u32, $n)).or_insert(SysWord {
                            reads: 0,
                            first: v as u32,
                            last: 0,
                            boot,
                            read_before_write: unwritten,
                        });
                        e.reads += 1;
                        e.last = v as u32;
                    }
                    if self.watch.is_some() {
                        // a watched RAM read freezes the PC ring too (not counted with `:w`), and
                        // is counted per reading PC (`watch_pcs`), as register accesses are. A watch
                        // over code also counts the CPU's instruction fetches (seen on SA2's
                        // 8C0C10A4h, 2026-10-21): watch data only
                        self.watch_access(0x0C00_0000 | o as u32, None);
                        self.note_watch_pc(0x0C00_0000 | o as u32, v as u32);
                    }
                    v
                }
                Target::Rom(o) => get(&self.rom, o),
                Target::Flash(o) => get(&self.flash, o),
                Target::Vram(o) => get(&self.vram, o),
                Target::Aram(o) => {
                    if let Some(m) = self.aram_reads.as_mut() {
                        *m.entry(ARAM_BASE + o as u32).or_default() += 1;
                    }
                    get(&self.aram, o)
                }
                Target::P4(a) => self.reg_read(a) as $t,
                Target::Other(p) => {
                    self.reg_n = $n;
                    self.reg_read(p) as $t
                }
            }
        }
        #[inline]
        pub fn $write(&mut self, addr: u32, v: $t) {
            let put = |m: &mut [u8], o: usize| m[o..o + $n].copy_from_slice(&v.to_le_bytes());
            match Self::decode(addr) {
                Target::Ram(o) => {
                    put(&mut self.ram, o);
                    self.note_ram_write(o, $n, v as u32);
                }
                Target::Vram(o) => put(&mut self.vram, o),
                Target::Aram(o) => {
                    put(&mut self.aram, o);
                    // CPU (and DMAC) writes into sound RAM, for the AICA timeline
                    if self.aica.cpu_writes == 0 {
                        self.aica.note(format!("cycle {} first CPU write into sound RAM at {:08X}", self.onchip.now, ARAM_BASE + o as u32));
                    }
                    self.aica.cpu_writes += 1;
                }
                Target::Rom(_) => self.rom_writes += 1,
                // Flash writes go through the FLASHROM syscall (M4 models the chip's commands).
                Target::Flash(_) => self.unmodelled += 1,
                Target::P4(a) => self.reg_write(a, v as u32),
                Target::Other(p) => {
                    self.reg_n = $n;
                    self.reg_write(p, v as u32)
                }
            }
        }
    };
}

/// The system area `sys_reads` covers: 8C000000h-8C00FFFFh.
pub const SYS_AREA: usize = 0x1_0000;
/// The most RAM writes inside `watch` kept with their PCs.
pub const WATCH_WRITES: usize = 4096;

/// One system-area word as a title read it (`sys_reads`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SysWord {
    pub reads: u64,
    pub first: u32,
    pub last: u32,
    /// What our HLE boot left there (the snapshot).
    pub boot: u32,
    /// No write by the title touched it before its first read.
    pub read_before_write: bool,
}

/// The system-area read tracker: the boot's snapshot, which bytes the title has written, and the
/// words read by (offset, width).
pub struct SysReads {
    pub boot: Vec<u8>,
    pub written: Vec<bool>,
    pub words: BTreeMap<(u32, usize), SysWord>,
}

impl Machine {
    /// Starts `sys_reads` from RAM as it stands (call before the first instruction).
    pub fn start_sys_reads(&mut self) {
        self.sys_reads =
            Some(Box::new(SysReads { boot: self.ram[..SYS_AREA].to_vec(), written: vec![false; SYS_AREA], words: BTreeMap::new() }));
    }
}

impl Machine {
    access!(read8, read8_inner, write8, u8, 1);
    access!(read16, read16_inner, write16, u16, 2);
    access!(read32, read32_inner, write32, u32, 4);
}

impl Bus for Machine {
    fn read8(&mut self, addr: u32) -> u8 {
        Machine::read8(self, addr)
    }
    fn read16(&mut self, addr: u32) -> u16 {
        Machine::read16(self, addr)
    }
    fn read32(&mut self, addr: u32) -> u32 {
        Machine::read32(self, addr)
    }
    fn write8(&mut self, addr: u32, v: u8) {
        Machine::write8(self, addr, v)
    }
    fn write16(&mut self, addr: u32, v: u16) {
        Machine::write16(self, addr, v)
    }
    fn write32(&mut self, addr: u32, v: u32) {
        Machine::write32(self, addr, v)
    }
    fn fetch16(&mut self, addr: u32) -> u16 {
        self.fetching = true;
        let v = Machine::read16(self, addr);
        self.fetching = false;
        v
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_watch_sees_dma_and_loader_writes_and_tags_them() {
        let mut m = Machine::new();
        m.watch = Some((0x0C00_2000, 0x0C00_200F));
        m.watch_writes_only = true;
        m.holly.log = Some(Vec::new());
        m.holly.log_window = (0, 10);
        m.write32(0x8C00_2000, 1); // the CPU
        m.dma_begin("gd-rom");
        m.load(0x8C00_2004, &[7, 8]); // a loader (the HLE GD-ROM read)
        m.dma_end("test".into());
        // the DMAC, channel 1, auto-request, 4 words of 4 bytes, both sides incrementing
        m.write32(0x8C00_3000, 0xAABB_CCDD);
        let c = &mut m.onchip.dmac.ch[1];
        c.sar = 0x8C00_3000;
        c.dar = 0x8C00_2008;
        c.dmatcr = 1;
        c.chcr = 1 << 14 | 1 << 12 | 3 << 4;
        m.run_dma(1);
        let w: Vec<_> = m.watch_writes.iter().map(|&(_, a, v, s)| (a, v, s)).collect();
        assert_eq!(
            w,
            [(0x0C00_2000, 1, "cpu"), (0x0C00_2004, 7, "gd-rom"), (0x0C00_2005, 8, "gd-rom"), (0x0C00_2008, 0xAABB_CCDD, "dmac ch1")]
        );
        let all: Vec<&str> = m.holly.log.as_ref().unwrap().iter().map(|(_, e)| e.as_str()).collect();
        assert_eq!(all[2], "watch write 0C002005 = 00000008 by 00000000 (gd-rom)", "watched writes are in the log, in order");
        let log: Vec<&str> = all.into_iter().filter(|e| e.starts_with("dma ")).collect();
        assert_eq!(log[0], "dma gd-rom: test; wrote RAM 0C002004-0C002005 (2 bytes)");
        assert!(
            log[1].starts_with("dma dmac ch1: sar 8C003000 dar 8C002008") && log[1].ends_with("wrote RAM 0C002008-0C00200B (4 bytes)"),
            "{}",
            log[1]
        );
    }

    #[test]
    fn sys_reads_compare_with_the_boot_snapshot_and_title_writes() {
        let mut m = Machine::new();
        m.write32(0x8C00_0010, 0x1234);
        m.start_sys_reads();
        m.read32(0x8C00_0010); // boot left 1234h, read before any write
        m.read32(0x8C00_0020); // boot left 0, read before any write: the gap kind
        m.write32(0x8C00_0030, 5);
        m.read32(0x8C00_0030); // written first
        m.fetch16(0x8C00_0040); // a fetch, not counted
        let w = &m.sys_reads.as_ref().unwrap().words;
        assert_eq!(w[&(0x10, 4)], SysWord { reads: 1, first: 0x1234, last: 0x1234, boot: 0x1234, read_before_write: true });
        assert_eq!(w[&(0x20, 4)], SysWord { reads: 1, first: 0, last: 0, boot: 0, read_before_write: true });
        assert_eq!(w[&(0x30, 4)], SysWord { reads: 1, first: 5, last: 5, boot: 0, read_before_write: false });
        assert_eq!(w.len(), 3);
    }

    #[test]
    fn hot_reads_count_data_reads_but_not_instruction_fetches() {
        let mut m = Machine::new();
        m.hot_reads = Some(HashMap::new());
        m.write32(0x8C00_1000, 7);
        m.read32(0x8C00_1000);
        m.read32(0xAC00_1000);
        m.fetch16(0x8C00_1000);
        let h = m.hot_reads.as_ref().unwrap();
        assert_eq!(h.get(&0x0C00_1000), Some(&(2, 7)), "two data reads, the fetch not counted");
    }

    #[test]
    fn a_reg_read_override_answers_an_unmodelled_register() {
        let mut m = Machine::new();
        m.write32(0xA05F_688C, 5);
        assert_eq!(m.read32(0xA05F_688C), 5, "an unmodelled register reads its last write");
        m.reg_reads.insert(0x005F_688C, 0xFFFF_FFFF);
        assert_eq!(m.read32(0xA05F_688C), 0xFFFF_FFFF, "unless overridden");
    }

    #[test]
    fn a_watch_hits_at_the_access_after_the_skipped_ones() {
        // `--watch LO-HI@N[:w]`: the hit is the (N+1)-th access in the range (writes only with
        // `:w`, reads skipped and never counted); later accesses leave the hit as it was
        for (writes_only, want) in [(true, (0x0C05_D774, Some(3))), (false, (0x0C05_D774, Some(2)))] {
            let mut m = Machine::new();
            m.watch = Some((0x0C05_D774, 0x0C05_D777));
            m.watch_writes_only = writes_only;
            m.watch_skip = 2;
            m.write32(0x8C05_D774, 1);
            m.read32(0x8C05_D774);
            m.write32(0x8C05_D770, 9); // outside the range
            m.write32(0xAC05_D774, 2);
            m.read32(0x0C05_D774);
            m.write32(0x8C05_D774, 3);
            m.write32(0x8C05_D774, 4);
            assert_eq!(m.watch_hit, Some(want), "writes only: {writes_only}");
            assert_eq!(m.watch_writes.len(), 4, "every write in the range is logged");
            // both reads are counted under the reading PC (watch_pc), with the last value read
            assert_eq!(m.watch_pcs.get(&m.watch_pc).map(|e| e.0), Some(2), "reads by PC");
        }
    }

    #[test]
    fn a_g2_channel_0_transfer_copies_and_raises_bit_15() {
        // as Soulcalibur does it (observed): addresses, length (bit 31 set), mode, enable, start
        let mut m = Machine::new();
        m.write32(0x8C00_3000, 0x1234_5678);
        let regs = [(0x7800, 0x0080_0100), (0x7804, 0x0C00_3000), (0x7808, 0x8000_0004), (0x780C, 0), (0x7810, 5), (0x7814, 1)];
        for (r, v) in regs {
            m.write32(0xA05F_0000 + r, v);
        }
        assert_eq!(m.holly.status[0] & crate::holly::IST_G2_CH0_END, 0);
        m.write32(0xA05F_7818, 1);
        assert_eq!(m.read32(0xA080_0100), 0x1234_5678, "copied into sound RAM");
        assert_eq!(m.read32(0xA05F_7818), 0, "start clears");
        assert_ne!(m.holly.status[0] & crate::holly::IST_G2_CH0_END, 0, "bit 15");
        // channel 1: copies, raises nothing (not observed)
        m.write32(0xA05F_6900, crate::holly::IST_G2_CH0_END);
        for (r, v) in regs {
            m.write32(0xA05F_0020 + r, v);
        }
        m.write32(0xA05F_7838, 1);
        assert_eq!(m.holly.status[0] & 0x0007_F000, 0);
    }

    #[test]
    fn ch2_dma_feeds_the_ta_and_raises_bit_19() {
        // as RE:CV does it (observed): SAR2, then 6800h/6804h/6808h
        let mut m = Machine::new();
        let packets = [0x8000_0000u32, 0, 0x0080_0400, 0, !0, !0, !0, !0, 0, 0, 0x0080_0400, 0, !0, !0, !0, !0];
        for (i, w) in packets.iter().enumerate() {
            m.write32(0x8C00_2000 + 4 * i as u32, *w);
        }
        m.write32(0xFFA0_0020, 0x0C00_2000);
        m.write32(0xFFA0_0028, 2); // DMATCR2: two 32-byte units
        m.write32(0xFFA0_002C, 0x0000_1241); // CHCR2: source +, RS = 2, 32-byte units, DE
        m.write32(0xFFA0_0040, 1); // DMAOR: DME
        m.write32(0xA05F_6800, 0x1000_0000);
        m.write32(0xA05F_6804, 64);
        m.write32(0xA05F_6808, 1);
        assert_eq!(m.pvr.ta.packets.len(), 2);
        assert_eq!(m.read32(0xA05F_6808), 0, "done");
        assert_eq!(m.onchip.dmac.ch[2].sar, 0x0C00_2040);
        assert_eq!((m.onchip.dmac.ch[2].dmatcr, m.onchip.dmac.ch[2].chcr & 2), (0, 2), "count done: TE");
        // list 0 ended (bit 7) and the DMA ended (bit 19)
        assert_eq!(m.read32(0xA05F_6900) & (1 << 19 | 1 << 7), 1 << 19 | 1 << 7);
    }

    #[test]
    fn ram_mirrors_through_p1_p2_and_area_3() {
        let mut m = Machine::new();
        m.write32(0x8C00_1000, 0xDEAD_BEEF);
        assert_eq!(m.read32(0xAC00_1000), 0xDEAD_BEEF);
        assert_eq!(m.read32(0x0C00_1000), 0xDEAD_BEEF);
        assert_eq!(m.read32(0x8D00_1000), 0xDEAD_BEEF); // 16 MB mirror
    }

    #[test]
    fn scif_collects_text_and_is_always_ready() {
        let mut m = Machine::new();
        assert_eq!(m.read16(SCFSR2) & 0x60, 0x60);
        m.write8(SCFTDR2, b'o');
        m.write8(0x1FE8_000C, b'k'); // area 7 is P4
        assert_eq!(m.serial, b"ok");
    }

    #[test]
    fn rom_is_read_only() {
        let mut m = Machine::new();
        m.rom[0] = 0x12;
        m.write8(0xA000_0000, 0x34);
        assert_eq!(m.read8(0xA000_0000), 0x12);
        assert_eq!(m.rom_writes, 1);
    }
}

// Save states (crate::state): the machine's fields in a fixed order; diagnostics are not kept.
// The memories and devices; the ROM is ours and rebuilt, the flash is the apps' (its own save), and
// Maple holds only host inputs.
crate::fields!(Machine { ram, vram, aram, mdstar, regs, g2dma, aica, onchip, pvr, holly });
