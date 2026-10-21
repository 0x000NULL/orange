//! The CPU side of memory: address checks, the MMU (UTLB, ITLB, LDTLB, the memory-mapped TLB
//! arrays), the store queues, the operand cache's RAM mode, and the CCN registers.
//!
//! Source: SH7750 hardware manual (REJ09B0366): section 3 (MMUCR, PTEH/PTEL/PTEA/TTB/TEA, the
//! UTLB/ITLB entry formats, figures 3.10/3.11 for translation and protection, the LRUI tables, 3.6
//! for the exceptions, 3.7 for the memory-mapped arrays), section 4 (CCR, QACR0/1, 4.3.6 RAM mode,
//! 4.7 store queues), and the SH-4 software manual's section 5 for exception codes and vectors.
//!
//! Every CPU access goes through `rd*`/`wr*`/`fetch`, which return None after raising the
//! exception, so an instruction that faults stops before it changes anything else.
//! The caches themselves are not modelled (accesses go straight to memory); only their RAM mode and
//! control bits are.

use super::{Bus, SR_MD, Sh4};

pub const PTEH: u32 = 0xFF00_0000;
pub const PTEL: u32 = 0xFF00_0004;
pub const TTB: u32 = 0xFF00_0008;
pub const TEA: u32 = 0xFF00_000C;
pub const MMUCR: u32 = 0xFF00_0010;
pub const CCR: u32 = 0xFF00_001C;
pub const TRA: u32 = 0xFF00_0020;
pub const EXPEVT: u32 = 0xFF00_0024;
pub const INTEVT: u32 = 0xFF00_0028;
pub const PTEA: u32 = 0xFF00_0034;
pub const QACR0: u32 = 0xFF00_0038;
pub const QACR1: u32 = 0xFF00_003C;

const MMUCR_AT: u32 = 1 << 0;
const MMUCR_TI: u32 = 1 << 2;
const MMUCR_SV: u32 = 1 << 8;
const MMUCR_SQMD: u32 = 1 << 9;
const CCR_OCE: u32 = 1 << 0;
const CCR_ORA: u32 = 1 << 5;
const CCR_OIX: u32 = 1 << 7;
/// CCR's writable bits (ICI and OCI read as 0).
const CCR_MASK: u32 = 0x0000_89AF & !((1 << 11) | (1 << 3));

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct TlbEntry {
    pub vpn: u32,
    pub asid: u8,
    pub v: bool,
    pub ppn: u32,
    /// Page size: 0 = 1 KB, 1 = 4 KB, 2 = 64 KB, 3 = 1 MB.
    pub sz: u8,
    pub sh: bool,
    pub c: bool,
    /// PR (UTLB: 2 bits; ITLB: the upper one, as 0/2).
    pub pr: u8,
    pub d: bool,
    pub wt: bool,
    pub sa: u8,
    pub tc: bool,
}

impl TlbEntry {
    fn mask(&self) -> u32 {
        match self.sz {
            0 => 0xFFFF_FC00,
            1 => 0xFFFF_F000,
            2 => 0xFFFF_0000,
            _ => 0xFFF0_0000,
        }
    }
    /// PTEL / data-array-1 layout: PPN 28:10, V 8, SZ1 7, PR 6:5, SZ0 4, C 3, D 2, SH 1, WT 0.
    fn data1(&self) -> u32 {
        (self.ppn & 0x1FFF_FC00)
            | (self.v as u32) << 8
            | ((self.sz as u32 >> 1) & 1) << 7
            | (self.pr as u32 & 3) << 5
            | (self.sz as u32 & 1) << 4
            | (self.c as u32) << 3
            | (self.d as u32) << 2
            | (self.sh as u32) << 1
            | self.wt as u32
    }
    fn set_data1(&mut self, v: u32) {
        self.ppn = v & 0x1FFF_FC00;
        self.v = v & (1 << 8) != 0;
        self.sz = (((v >> 7) & 1) << 1 | ((v >> 4) & 1)) as u8;
        self.pr = ((v >> 5) & 3) as u8;
        self.c = v & 8 != 0;
        self.d = v & 4 != 0;
        self.sh = v & 2 != 0;
        self.wt = v & 1 != 0;
    }
}

/// The cache controller and MMU registers, the TLBs, the store queues and the OC RAM.
#[derive(Clone, Debug)]
pub struct Ccn {
    pub pteh: u32,
    pub ptel: u32,
    pub ptea: u32,
    pub ttb: u32,
    pub tea: u32,
    pub mmucr: u32,
    pub ccr: u32,
    pub qacr: [u32; 2],
    pub tra: u32,
    pub expevt: u32,
    pub intevt: u32,
    pub utlb: [TlbEntry; 64],
    pub itlb: [TlbEntry; 4],
    pub sq: [[u32; 8]; 2],
    pub ocram: Vec<u8>,
    /// A TLB multiple hit (the manual's reset-class exception): the machine stops on it.
    pub multihit: Option<u32>,
}

impl Default for Ccn {
    fn default() -> Self {
        Ccn {
            pteh: 0,
            ptel: 0,
            ptea: 0,
            ttb: 0,
            tea: 0,
            mmucr: 0,
            ccr: 0,
            qacr: [0; 2],
            tra: 0,
            expevt: 0,
            intevt: 0,
            utlb: [TlbEntry::default(); 64],
            itlb: [TlbEntry::default(); 4],
            sq: [[0; 8]; 2],
            ocram: vec![0; 8192],
            multihit: None,
        }
    }
}

/// Where a data access lands.
enum Target {
    /// A physical address (29-bit external space, or a P4 address of an on-chip module): the bus.
    Bus(u32),
    Ccn(u32),
    Sq(usize, usize),
    OcRam(usize),
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Access {
    Read,
    Write,
}

impl Sh4 {
    fn privileged_now(&self) -> bool {
        self.sr & SR_MD != 0
    }
    fn at(&self) -> bool {
        self.ccn.mmucr & MMUCR_AT != 0
    }

    /// An MMU or address-error exception: TEA and PTEH.VPN get the address (manual 3.6), then the
    /// exception at VBR + `offset`.
    fn mmu_fault<B: Bus>(&mut self, bus: &mut B, code: u32, va: u32, offset: u32) {
        self.ccn.tea = va;
        self.ccn.pteh = (va & 0xFFFF_FC00) | (self.ccn.pteh & 0xFF);
        let spc = self.slot_branch.unwrap_or(self.cur_pc);
        self.exception_to(bus, code, spc, offset);
    }

    /// Searches the UTLB for `va` (figure 3.10's comparison); bumps URC as every UTLB access does.
    fn utlb_find(&mut self, va: u32) -> Result<Option<usize>, ()> {
        self.bump_urc();
        let asid = (self.ccn.pteh & 0xFF) as u8;
        let check_asid = self.ccn.mmucr & MMUCR_SV == 0 || !self.privileged_now();
        let mut hit = None;
        for (i, e) in self.ccn.utlb.iter().enumerate() {
            if e.v && (va ^ e.vpn) & e.mask() == 0 && (e.sh || !check_asid || e.asid == asid) {
                if hit.is_some() {
                    return Err(());
                }
                hit = Some(i);
            }
        }
        Ok(hit)
    }

    fn bump_urc(&mut self) {
        let m = self.ccn.mmucr;
        let urb = (m >> 18) & 0x3F;
        let mut urc = ((m >> 10) & 0x3F) + 1;
        if urc == 64 || (urb > 0 && urc == urb) {
            urc = 0;
        }
        self.ccn.mmucr = (m & !(0x3F << 10)) | (urc << 10);
    }

    /// Translates a data access in P0/U0/P3 with the MMU on.
    fn translate_data<B: Bus>(&mut self, bus: &mut B, va: u32, acc: Access) -> Option<u32> {
        let i = match self.utlb_find(va) {
            Err(()) => {
                self.ccn.tea = va;
                self.ccn.multihit = Some(va);
                self.mmu_fault(bus, 0x140, va, 0x100);
                return None;
            }
            Ok(None) => {
                self.mmu_fault(bus, if acc == Access::Write { 0x060 } else { 0x040 }, va, 0x400);
                return None;
            }
            Ok(Some(i)) => i,
        };
        let e = self.ccn.utlb[i];
        let user = !self.privileged_now();
        let violation = match (user, acc) {
            (true, Access::Read) => e.pr < 2,
            (true, Access::Write) => e.pr != 3,
            (false, Access::Read) => false,
            (false, Access::Write) => e.pr & 1 == 0,
        };
        if violation {
            self.mmu_fault(bus, if acc == Access::Write { 0x0C0 } else { 0x0A0 }, va, 0x100);
            return None;
        }
        if acc == Access::Write && !e.d {
            self.mmu_fault(bus, 0x080, va, 0x100);
            return None;
        }
        Some((e.ppn & e.mask()) | (va & !e.mask() & 0x1FFF_FFFF))
    }

    /// Resolves a data access (address error checks, the MMU, the special areas).
    fn data_target<B: Bus>(&mut self, bus: &mut B, va: u32, acc: Access) -> Option<Target> {
        let user = !self.privileged_now();
        let is_sq = (0xE000_0000..0xE400_0000).contains(&va);
        if user && va >= 0x8000_0000 && !(is_sq && self.ccn.mmucr & MMUCR_SQMD == 0) {
            self.mmu_fault(bus, if acc == Access::Write { 0x100 } else { 0x0E0 }, va, 0x100);
            return None;
        }
        if va >= 0xE000_0000 {
            if is_sq {
                if self.at() {
                    // Store-queue writes are judged as writes against the UTLB (4.7.4).
                    self.translate_data(bus, va, Access::Write)?;
                }
                return Some(Target::Sq(((va >> 5) & 1) as usize, ((va >> 2) & 7) as usize));
            }
            return Some(self.p4_target(va));
        }
        if va < 0x8000_0000 && (0x7C00_0000..0x8000_0000).contains(&va) && self.ccn.ccr & (CCR_OCE | CCR_ORA) == CCR_OCE | CCR_ORA {
            let bit = if self.ccn.ccr & CCR_OIX != 0 { (va >> 25) & 1 } else { (va >> 13) & 1 };
            return Some(Target::OcRam(((bit << 12) | (va & 0xFFF)) as usize));
        }
        let pa = if !(0x8000_0000..0xC000_0000).contains(&va) && self.at() { self.translate_data(bus, va, acc)? } else { va & 0x1FFF_FFFF };
        if pa >> 26 == 7 {
            return Some(self.p4_target(pa | 0xE000_0000));
        }
        Some(Target::Bus(pa))
    }

    fn p4_target(&self, a: u32) -> Target {
        if (0xFF00_0000..0xFF00_0040).contains(&a) || (0xF000_0000..0xF800_0000).contains(&a) { Target::Ccn(a) } else { Target::Bus(a) }
    }

    fn unaligned<B: Bus>(&mut self, bus: &mut B, va: u32, size: u32, acc: Access) -> bool {
        if va & (size - 1) != 0 {
            self.mmu_fault(bus, if acc == Access::Write { 0x100 } else { 0x0E0 }, va, 0x100);
            return true;
        }
        false
    }

    pub(crate) fn rd8<B: Bus>(&mut self, bus: &mut B, va: u32) -> Option<u8> {
        Some(match self.data_target(bus, va, Access::Read)? {
            Target::Bus(a) => bus.read8(a),
            Target::OcRam(o) => self.ccn.ocram[o],
            Target::Ccn(a) => self.ccn_read(a) as u8,
            Target::Sq(..) => 0,
        })
    }
    pub(crate) fn rd16<B: Bus>(&mut self, bus: &mut B, va: u32) -> Option<u16> {
        if self.unaligned(bus, va, 2, Access::Read) {
            return None;
        }
        Some(match self.data_target(bus, va, Access::Read)? {
            Target::Bus(a) => bus.read16(a),
            Target::OcRam(o) => u16::from_le_bytes([self.ccn.ocram[o], self.ccn.ocram[o + 1]]),
            Target::Ccn(a) => self.ccn_read(a) as u16,
            Target::Sq(..) => 0,
        })
    }
    pub(crate) fn rd32<B: Bus>(&mut self, bus: &mut B, va: u32) -> Option<u32> {
        if self.unaligned(bus, va, 4, Access::Read) {
            return None;
        }
        Some(match self.data_target(bus, va, Access::Read)? {
            Target::Bus(a) => bus.read32(a),
            Target::OcRam(o) => u32::from_le_bytes(self.ccn.ocram[o..o + 4].try_into().unwrap()),
            Target::Ccn(a) => self.ccn_read(a),
            Target::Sq(..) => 0,
        })
    }
    pub(crate) fn wr8<B: Bus>(&mut self, bus: &mut B, va: u32, v: u8) -> Option<()> {
        match self.data_target(bus, va, Access::Write)? {
            Target::Bus(a) => bus.write8(a, v),
            Target::OcRam(o) => self.ccn.ocram[o] = v,
            Target::Ccn(a) => self.ccn_write(a, v as u32),
            Target::Sq(..) => {}
        }
        Some(())
    }
    pub(crate) fn wr16<B: Bus>(&mut self, bus: &mut B, va: u32, v: u16) -> Option<()> {
        if self.unaligned(bus, va, 2, Access::Write) {
            return None;
        }
        match self.data_target(bus, va, Access::Write)? {
            Target::Bus(a) => bus.write16(a, v),
            Target::OcRam(o) => self.ccn.ocram[o..o + 2].copy_from_slice(&v.to_le_bytes()),
            Target::Ccn(a) => self.ccn_write(a, v as u32),
            Target::Sq(..) => {}
        }
        Some(())
    }
    pub(crate) fn wr32<B: Bus>(&mut self, bus: &mut B, va: u32, v: u32) -> Option<()> {
        if self.unaligned(bus, va, 4, Access::Write) {
            return None;
        }
        match self.data_target(bus, va, Access::Write)? {
            Target::Bus(a) => bus.write32(a, v),
            Target::OcRam(o) => self.ccn.ocram[o..o + 4].copy_from_slice(&v.to_le_bytes()),
            Target::Ccn(a) => self.ccn_write(a, v),
            Target::Sq(q, i) => self.ccn.sq[q][i] = v,
        }
        Some(())
    }

    /// An instruction fetch (figure 3.11; the ITLB filled from the UTLB by hardware).
    pub(crate) fn fetch<B: Bus>(&mut self, bus: &mut B, va: u32) -> Option<u16> {
        let user = !self.privileged_now();
        if va & 1 != 0 || (user && va >= 0x8000_0000) || va >= 0xE000_0000 {
            self.mmu_fault(bus, 0x0E0, va, 0x100);
            return None;
        }
        let pa = if !(0x8000_0000..0xC000_0000).contains(&va) && self.at() { self.translate_fetch(bus, va)? } else { va & 0x1FFF_FFFF };
        Some(bus.fetch16(pa))
    }

    fn itlb_find(&self, va: u32) -> Result<Option<usize>, ()> {
        let asid = (self.ccn.pteh & 0xFF) as u8;
        let check_asid = self.ccn.mmucr & MMUCR_SV == 0 || !self.privileged_now();
        let mut hit = None;
        for (i, e) in self.ccn.itlb.iter().enumerate() {
            if e.v && (va ^ e.vpn) & e.mask() == 0 && (e.sh || !check_asid || e.asid == asid) {
                if hit.is_some() {
                    return Err(());
                }
                hit = Some(i);
            }
        }
        Ok(hit)
    }

    fn translate_fetch<B: Bus>(&mut self, bus: &mut B, va: u32) -> Option<u32> {
        let i = match self.itlb_find(va) {
            Err(()) => {
                self.ccn.multihit = Some(va);
                self.mmu_fault(bus, 0x140, va, 0x100);
                return None;
            }
            Ok(Some(i)) => i,
            Ok(None) => match self.utlb_find(va) {
                Err(()) => {
                    self.ccn.multihit = Some(va);
                    self.mmu_fault(bus, 0x140, va, 0x100);
                    return None;
                }
                Ok(None) => {
                    self.mmu_fault(bus, 0x040, va, 0x400);
                    return None;
                }
                Ok(Some(u)) => {
                    let slot = self.lrui_victim();
                    let mut e = self.ccn.utlb[u];
                    e.pr &= 2;
                    e.d = false;
                    e.wt = false;
                    self.ccn.itlb[slot] = e;
                    slot
                }
            },
        };
        self.lrui_use(i);
        let e = self.ccn.itlb[i];
        if !self.privileged_now() && e.pr & 2 == 0 {
            self.mmu_fault(bus, 0x0A0, va, 0x100);
            return None;
        }
        Some((e.ppn & e.mask()) | (va & !e.mask() & 0x1FFF_FFFF))
    }

    /// MMUCR.LRUI: the entry to replace (the manual's second LRUI table).
    fn lrui_victim(&self) -> usize {
        let l = self.ccn.mmucr >> 26;
        let b = |n: u32| (l >> n) & 1;
        if b(5) == 1 && b(4) == 1 && b(3) == 1 {
            0
        } else if b(5) == 0 && b(2) == 1 && b(1) == 1 {
            1
        } else if b(4) == 0 && b(2) == 0 && b(0) == 1 {
            2
        } else {
            3
        }
    }

    /// MMUCR.LRUI after entry `i` is used (the manual's first LRUI table).
    fn lrui_use(&mut self, i: usize) {
        let mut l = self.ccn.mmucr >> 26;
        let (set, clear): (u32, u32) = match i {
            0 => (0, 0b111000),
            1 => (0b100000, 0b000110),
            2 => (0b010100, 0b000001),
            _ => (0b001011, 0),
        };
        l = (l | set) & !clear;
        self.ccn.mmucr = (self.ccn.mmucr & 0x03FF_FFFF) | (l << 26);
    }

    /// LDTLB: PTEH, PTEL and PTEA into the UTLB entry MMUCR.URC selects (figure 3.12).
    pub(crate) fn ldtlb(&mut self) {
        let urc = ((self.ccn.mmucr >> 10) & 0x3F) as usize;
        let mut e = TlbEntry { vpn: self.ccn.pteh & 0xFFFF_FC00, asid: self.ccn.pteh as u8, ..TlbEntry::default() };
        e.set_data1(self.ccn.ptel);
        e.sa = (self.ccn.ptea & 7) as u8;
        e.tc = self.ccn.ptea & 8 != 0;
        self.ccn.utlb[urc] = e;
    }

    /// PREF @Rn: to the store-queue area it starts the 32-byte burst (4.7.3); elsewhere it is a hint.
    pub(crate) fn pref<B: Bus>(&mut self, bus: &mut B, va: u32) -> Option<()> {
        if !(0xE000_0000..0xE400_0000).contains(&va) {
            return Some(());
        }
        if !self.privileged_now() && self.ccn.mmucr & MMUCR_SQMD != 0 {
            self.mmu_fault(bus, 0x0E0, va, 0x100);
            return None;
        }
        let q = ((va >> 5) & 1) as usize;
        let dest = if self.at() {
            let pa = self.translate_data(bus, va, Access::Read)?;
            (pa & !0x3FF) | (va & 0x3E0)
        } else {
            (((self.ccn.qacr[q] >> 2) & 7) << 26) | (va & 0x03FF_FFE0)
        };
        for i in 0..8 {
            bus.write32(dest + 4 * i as u32, self.ccn.sq[q][i]);
        }
        Some(())
    }

    fn ccn_read(&self, a: u32) -> u32 {
        let c = &self.ccn;
        match a {
            PTEH => c.pteh,
            PTEL => c.ptel,
            TTB => c.ttb,
            TEA => c.tea,
            MMUCR => c.mmucr,
            CCR => c.ccr,
            TRA => c.tra,
            EXPEVT => c.expevt,
            INTEVT => c.intevt,
            PTEA => c.ptea,
            QACR0 => c.qacr[0],
            QACR1 => c.qacr[1],
            _ => match a >> 24 {
                0xF2 => {
                    let e = &c.itlb[((a >> 8) & 3) as usize];
                    e.vpn | (e.v as u32) << 8 | e.asid as u32
                }
                0xF3 if a & (1 << 23) == 0 => c.itlb[((a >> 8) & 3) as usize].data1() & !0x5,
                0xF3 => {
                    let e = &c.itlb[((a >> 8) & 3) as usize];
                    (e.tc as u32) << 3 | e.sa as u32
                }
                0xF6 => {
                    let e = &c.utlb[((a >> 8) & 0x3F) as usize];
                    e.vpn | (e.d as u32) << 9 | (e.v as u32) << 8 | e.asid as u32
                }
                0xF7 if a & (1 << 23) == 0 => c.utlb[((a >> 8) & 0x3F) as usize].data1(),
                0xF7 => {
                    let e = &c.utlb[((a >> 8) & 0x3F) as usize];
                    (e.tc as u32) << 3 | e.sa as u32
                }
                _ => 0, // the cache arrays (F0, F1, F4, F5): not modelled
            },
        }
    }

    fn ccn_write(&mut self, a: u32, v: u32) {
        match a {
            PTEH => self.ccn.pteh = v & 0xFFFF_FCFF,
            PTEL => self.ccn.ptel = v & 0x1FFF_FDFF,
            TTB => self.ccn.ttb = v,
            TEA => self.ccn.tea = v,
            MMUCR => {
                if v & MMUCR_TI != 0 {
                    for e in self.ccn.utlb.iter_mut().chain(self.ccn.itlb.iter_mut()) {
                        e.v = false;
                    }
                }
                self.ccn.mmucr = v & 0xFCFC_FF05 & !MMUCR_TI;
            }
            CCR => self.ccn.ccr = v & CCR_MASK,
            TRA => self.ccn.tra = v & 0x3FC,
            EXPEVT => self.ccn.expevt = v & 0xFFF,
            INTEVT => self.ccn.intevt = v & 0xFFF,
            PTEA => self.ccn.ptea = v & 0xF,
            QACR0 => self.ccn.qacr[0] = v & 0x1C,
            QACR1 => self.ccn.qacr[1] = v & 0x1C,
            _ => match a >> 24 {
                0xF2 => {
                    let e = &mut self.ccn.itlb[((a >> 8) & 3) as usize];
                    e.vpn = v & 0xFFFF_FC00;
                    e.v = v & (1 << 8) != 0;
                    e.asid = v as u8;
                }
                0xF3 if a & (1 << 23) == 0 => {
                    let e = &mut self.ccn.itlb[((a >> 8) & 3) as usize];
                    e.set_data1(v & !0x5);
                    e.pr &= 2;
                }
                0xF3 => {
                    let e = &mut self.ccn.itlb[((a >> 8) & 3) as usize];
                    e.sa = (v & 7) as u8;
                    e.tc = v & 8 != 0;
                }
                0xF6 if a & 0x80 != 0 => self.utlb_assoc_write(v),
                0xF6 => {
                    let e = &mut self.ccn.utlb[((a >> 8) & 0x3F) as usize];
                    e.vpn = v & 0xFFFF_FC00;
                    e.d = v & (1 << 9) != 0;
                    e.v = v & (1 << 8) != 0;
                    e.asid = v as u8;
                }
                0xF7 if a & (1 << 23) == 0 => self.ccn.utlb[((a >> 8) & 0x3F) as usize].set_data1(v),
                0xF7 => {
                    let e = &mut self.ccn.utlb[((a >> 8) & 0x3F) as usize];
                    e.sa = (v & 7) as u8;
                    e.tc = v & 8 != 0;
                }
                _ => {}
            },
        }
    }

    /// The associative UTLB address-array write (3.7.4): V and D to the entry matching the data's
    /// VPN and PTEH.ASID; V to a matching ITLB entry too. A miss does nothing.
    fn utlb_assoc_write(&mut self, v: u32) {
        let va = v & 0xFFFF_FC00;
        let (d, valid) = (v & (1 << 9) != 0, v & (1 << 8) != 0);
        if let Ok(Some(i)) = self.utlb_find(va) {
            self.ccn.utlb[i].d = d;
            self.ccn.utlb[i].v = valid;
        }
        if let Ok(Some(i)) = self.itlb_find(va) {
            self.ccn.itlb[i].v = valid;
        }
    }
}

// Save states (crate::state): the machine's fields in a fixed order; diagnostics are not kept.
crate::fields!(TlbEntry { vpn, asid, v, ppn, sz, sh, c, pr, d, wt, sa, tc });
crate::fields!(Ccn { pteh, ptel, ptea, ttb, tea, mmucr, ccr, qacr, tra, expevt, intevt, utlb, itlb, sq, ocram, multihit });
