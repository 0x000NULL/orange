//! The SH-4 (the Dreamcast's SH7091): registers, exceptions and the reference interpreter.
//!
//! Source: Renesas "SH-4 Software Manual" REJ09B0318-0600 (Rev. 6.00, 2006), section 9 (instruction
//! descriptions; the C models of DIV1, MAC.L and MAC.W are followed) and section 5 (exceptions);
//! CLEAN-ROOM lists every section used.
//!
//! Every instruction of the manual is here (the FPU in `fpu`), memory goes through `mmu` (address
//! checks, the MMU, store queues, OC RAM, the CCN registers). An instruction not implemented raises
//! the general illegal-instruction exception and is counted in `unimplemented`, so tests can tell
//! the two apart.

mod fpu;
pub mod mmu;
pub mod softfloat;
#[cfg(test)]
mod tests;

pub use fpu::{FPSCR_DN, FPSCR_FR, FPSCR_PR, FPSCR_RM, FPSCR_SZ};
pub use mmu::{Ccn, TlbEntry};

/// The memory interface the CPU runs against (the machine's bus, or a test RAM).
pub trait Bus {
    fn read8(&mut self, addr: u32) -> u8;
    fn read16(&mut self, addr: u32) -> u16;
    fn read32(&mut self, addr: u32) -> u32;
    fn write8(&mut self, addr: u32, v: u8);
    fn write16(&mut self, addr: u32, v: u16);
    fn write32(&mut self, addr: u32, v: u32);
    /// Instruction fetch (the same as `read16` unless a bus wants to tell them apart).
    fn fetch16(&mut self, addr: u32) -> u16 {
        self.read16(addr)
    }
}

pub const SR_T: u32 = 1 << 0;
pub const SR_S: u32 = 1 << 1;
pub const SR_IMASK: u32 = 0xF << 4;
pub const SR_Q: u32 = 1 << 8;
pub const SR_M: u32 = 1 << 9;
pub const SR_FD: u32 = 1 << 15;
pub const SR_BL: u32 = 1 << 28;
pub const SR_RB: u32 = 1 << 29;
pub const SR_MD: u32 = 1 << 30;
/// The bits of SR that exist (manual 2.2.4); the rest read as 0.
const SR_MASK: u32 = 0x7000_83F3;

/// The opcode the HLE boot ROM's stubs use to call into Rust (undefined on the SH-4: see `boot::rom`).
pub const HLE_TRAP: u16 = 0xFFFD;

#[derive(Clone, Debug, Default)]
pub struct Sh4 {
    /// R0-R15 as the program sees them now (the active bank in R0-R7).
    pub r: [u32; 16],
    /// The other bank of R0-R7.
    pub rbank: [u32; 8],
    pub sr: u32,
    pub gbr: u32,
    pub vbr: u32,
    pub ssr: u32,
    pub spc: u32,
    pub sgr: u32,
    pub dbr: u32,
    pub mach: u32,
    pub macl: u32,
    pub pr: u32,
    pub pc: u32,
    pub fpscr: u32,
    pub fpul: u32,
    /// The FPU's register banks (arithmetic is M1).
    pub fr: [u32; 16],
    pub xf: [u32; 16],
    /// Instructions executed (one cycle each until M1's costs).
    pub cycles: u64,
    /// Set when an HLE trap stub executes: the address of the trap. The machine handles it, clears
    /// it, and the CPU carries on after the trap.
    pub hle: Option<u32>,
    /// Instructions hit that are not implemented yet (raised as illegal instructions).
    pub unimplemented: u64,
    /// The last opcode raised as unimplemented, with its address (diagnostics).
    pub last_unimplemented: Option<(u32, u16)>,
    /// SLEEP executed and no interrupt has woken the CPU since.
    pub sleeping: bool,
    /// The first `EXC_LOG_LEN` exceptions and interrupts taken as (EXPEVT/INTEVT code, SPC, VBR
    /// at the time) (diagnostics).
    pub exc_log: Vec<(u32, u32, u32)>,
    /// The cache controller, the MMU, the store queues and the OC RAM.
    pub ccn: Ccn,
    next_pc: u32,
    /// The instruction being executed, and the branch whose slot it is (for exception PCs).
    pub(crate) cur_pc: u32,
    slot_branch: Option<u32>,
}

pub const EXC_LOG_LEN: usize = 32;

/// The FPSCR value after a power-on reset (manual 6.4: H'0004 0001).
pub const FPSCR_RESET: u32 = 0x0004_0001;

impl Sh4 {
    /// The state after a power-on reset (manual table 5.1 / 2.2): SR = MD | RB | BL | IMASK=15,
    /// VBR = 0, PC = A0000000h.
    pub fn new() -> Self {
        Sh4 { sr: SR_MD | SR_RB | SR_BL | SR_IMASK, pc: 0xA000_0000, fpscr: FPSCR_RESET, ..Default::default() }
    }

    fn bank_active(sr: u32) -> bool {
        sr & SR_MD != 0 && sr & SR_RB != 0
    }

    /// Writes SR, switching register banks when the active one changes.
    pub fn set_sr(&mut self, v: u32) {
        let v = v & SR_MASK;
        if Self::bank_active(self.sr) != Self::bank_active(v) {
            for i in 0..8 {
                std::mem::swap(&mut self.r[i], &mut self.rbank[i]);
            }
        }
        self.sr = v;
    }

    #[inline]
    fn t(&self) -> bool {
        self.sr & SR_T != 0
    }
    #[inline]
    fn set_t(&mut self, t: bool) {
        if t { self.sr |= SR_T } else { self.sr &= !SR_T }
    }
    #[inline]
    fn flag(&self, bit: u32) -> bool {
        self.sr & bit != 0
    }
    #[inline]
    fn set_flag(&mut self, bit: u32, on: bool) {
        if on { self.sr |= bit } else { self.sr &= !bit }
    }
    fn privileged(&self) -> bool {
        self.sr & SR_MD != 0
    }

    /// Takes a general exception (manual 5.6.2): SPC = `spc`, SSR = SR, SGR = R15, EXPEVT = `code`,
    /// SR.MD = RB = BL = 1, PC = VBR + 100h.
    fn exception<B: Bus>(&mut self, bus: &mut B, code: u32, spc: u32) {
        self.exception_to(bus, code, spc, 0x100);
    }

    /// The same with the vector offset given (400h for the TLB misses). A TLB multiple hit (140h)
    /// goes to the reset vector instead (manual 3.6.1).
    fn exception_to<B: Bus>(&mut self, _bus: &mut B, code: u32, spc: u32, offset: u32) {
        self.ccn.expevt = code;
        if self.exc_log.len() < EXC_LOG_LEN {
            self.exc_log.push((code, spc, self.vbr));
        }
        if code == 0x140 {
            self.next_pc = 0xA000_0000;
            return;
        }
        self.spc = spc;
        self.ssr = self.sr;
        self.sgr = self.r[15];
        self.set_sr(self.sr | SR_MD | SR_RB | SR_BL);
        self.next_pc = self.vbr.wrapping_add(offset);
    }

    /// Accepts an interrupt (manual 5.6 / SH7750 19.6): SPC = the next instruction, SSR = SR,
    /// SGR = R15, INTEVT = `code`, SR.MD = RB = BL = 1, PC = VBR + 600h; wakes a SLEEP. The caller
    /// has checked SR.BL and the level against SR.IMASK.
    pub fn interrupt(&mut self, code: u32) {
        self.ccn.intevt = code;
        if self.exc_log.len() < EXC_LOG_LEN {
            self.exc_log.push((code, self.pc, self.vbr));
        }
        self.spc = self.pc;
        self.ssr = self.sr;
        self.sgr = self.r[15];
        self.set_sr(self.sr | SR_MD | SR_RB | SR_BL);
        self.pc = self.vbr.wrapping_add(0x600);
        self.sleeping = false;
    }

    /// Whether an interrupt at `level` (1-15) is accepted now.
    pub fn accepts(&self, level: u32) -> bool {
        self.sr & SR_BL == 0 && level > (self.sr >> 4) & 0xF
    }

    fn illegal<B: Bus>(&mut self, bus: &mut B, pc: u32, slot_of: Option<u32>) {
        match slot_of {
            Some(branch) => self.exception(bus, 0x1A0, branch),
            None => self.exception(bus, 0x180, pc),
        }
    }

    /// Runs one instruction (a delayed branch runs together with its slot).
    pub fn step<B: Bus>(&mut self, bus: &mut B) {
        if self.sleeping {
            self.cycles += 1;
            return;
        }
        let pc = self.pc;
        self.cur_pc = pc;
        self.slot_branch = None;
        self.next_pc = pc.wrapping_add(2);
        if let Some(op) = self.fetch(bus, pc) {
            let _ = self.exec(bus, op, pc, None);
        }
        self.pc = self.next_pc;
        self.cycles += 1;
    }

    /// Runs the slot of a delayed branch at `branch`, then goes to `target`.
    fn delay<B: Bus>(&mut self, bus: &mut B, branch: u32, target: u32) {
        let slot = branch.wrapping_add(2);
        self.cur_pc = slot;
        self.slot_branch = Some(branch);
        let Some(op) = self.fetch(bus, slot) else { return };
        if Self::slot_illegal(op) {
            self.exception(bus, 0x1A0, branch);
            return;
        }
        self.next_pc = target;
        let _ = self.exec(bus, op, slot, Some(branch));
        self.cycles += 1;
    }

    /// Instructions that raise the slot-illegal exception in a delay slot (manual 5.6.3): branches,
    /// RTE, TRAPA, and the PC-relative MOV and MOVA.
    fn slot_illegal(op: u16) -> bool {
        match op >> 12 {
            0x0 => matches!(op & 0xFF, 0x03 | 0x23) || matches!(op, 0x000B | 0x002B),
            0x4 => matches!(op & 0xFF, 0x0B | 0x2B),
            0x8 => matches!((op >> 8) & 0xF, 0x9 | 0xB | 0xD | 0xF),
            0x9 | 0xA | 0xB | 0xD => true,
            0xC => matches!((op >> 8) & 0xF, 0x3 | 0x7),
            _ => false,
        }
    }

    fn exec<B: Bus>(&mut self, bus: &mut B, op: u16, pc: u32, slot_of: Option<u32>) -> Option<()> {
        let n = ((op >> 8) & 0xF) as usize;
        let m = ((op >> 4) & 0xF) as usize;
        let i8s = op as u8 as i8 as i32 as u32;
        let d4 = (op & 0xF) as u32;
        let d8 = (op & 0xFF) as u32;
        match op >> 12 {
            0x0 => match op & 0xF {
                0x2 => {
                    // STC SR/GBR/VBR/SSR/SPC/SGR/DBR/Rm_BANK, Rn
                    let sel = m;
                    if sel != 1 && !self.privileged() {
                        self.illegal(bus, pc, slot_of);
                        return Some(());
                    }
                    let v = match sel {
                        0 => self.sr,
                        1 => self.gbr,
                        2 => self.vbr,
                        3 => self.ssr,
                        4 => self.spc,
                        8..=15 => self.rbank[sel - 8],
                        _ => {
                            self.unimpl(bus, op, pc, slot_of);
                            return Some(());
                        }
                    };
                    self.r[n] = v;
                }
                0x3 => match m {
                    0x0 => {
                        // BSRF Rn
                        let target = pc.wrapping_add(4).wrapping_add(self.r[n]);
                        self.pr = pc.wrapping_add(4);
                        self.delay(bus, pc, target);
                    }
                    0x2 => {
                        // BRAF Rn
                        let target = pc.wrapping_add(4).wrapping_add(self.r[n]);
                        self.delay(bus, pc, target);
                    }
                    0x8 => self.pref(bus, self.r[n])?,            // PREF @Rn (the store queues)
                    0x9..=0xB => {}                               // OCBI, OCBP, OCBWB: no cache model
                    0xC => self.wr32(bus, self.r[n], self.r[0])?, // MOVCA.L R0,@Rn
                    _ => self.unimpl(bus, op, pc, slot_of),
                },
                0x4 => self.wr8(bus, self.r[n].wrapping_add(self.r[0]), self.r[m] as u8)?,
                0x5 => self.wr16(bus, self.r[n].wrapping_add(self.r[0]), self.r[m] as u16)?,
                0x6 => self.wr32(bus, self.r[n].wrapping_add(self.r[0]), self.r[m])?,
                0x7 => self.macl = self.r[n].wrapping_mul(self.r[m]), // MUL.L
                0x8 => match op {
                    0x0008 => self.set_t(false),               // CLRT
                    0x0018 => self.set_t(true),                // SETT
                    0x0028 => (self.mach, self.macl) = (0, 0), // CLRMAC
                    0x0038 => {
                        // LDTLB
                        if !self.privileged() {
                            self.illegal(bus, pc, slot_of);
                            return Some(());
                        }
                        self.ldtlb();
                    }
                    0x0048 => self.set_flag(SR_S, false), // CLRS
                    0x0058 => self.set_flag(SR_S, true),  // SETS
                    _ => self.unimpl(bus, op, pc, slot_of),
                },
                0x9 => match op & 0xFF {
                    0x09 if n == 0 => {} // NOP
                    0x19 if n == 0 => {
                        // DIV0U
                        self.sr &= !(SR_M | SR_Q | SR_T);
                    }
                    0x29 => self.r[n] = self.t() as u32, // MOVT
                    _ => self.unimpl(bus, op, pc, slot_of),
                },
                0xA => match m {
                    0x0 => self.r[n] = self.mach,
                    0x1 => self.r[n] = self.macl,
                    0x2 => self.r[n] = self.pr,
                    0x3 => {
                        // STC SGR,Rn
                        if !self.privileged() {
                            self.illegal(bus, pc, slot_of);
                            return Some(());
                        }
                        self.r[n] = self.sgr;
                    }
                    0x5 | 0x6 => {
                        // STS FPUL/FPSCR,Rn (FPU instructions: SR.FD applies)
                        if self.fpu_disabled(bus, pc, slot_of) {
                            return Some(());
                        }
                        self.r[n] = if m == 5 { self.fpul } else { self.fpscr };
                    }
                    0xF => {
                        // STC DBR,Rn
                        if !self.privileged() {
                            self.illegal(bus, pc, slot_of);
                            return Some(());
                        }
                        self.r[n] = self.dbr;
                    }
                    _ => self.unimpl(bus, op, pc, slot_of),
                },
                0xB => match op {
                    0x000B => {
                        // RTS
                        let target = self.pr;
                        self.delay(bus, pc, target);
                    }
                    0x001B => {
                        // SLEEP
                        if !self.privileged() {
                            self.illegal(bus, pc, slot_of);
                            return Some(());
                        }
                        self.sleeping = true;
                    }
                    0x002B => {
                        // RTE: SR = SSR first; the slot sees the restored SR (manual 9.79)
                        if !self.privileged() {
                            self.illegal(bus, pc, slot_of);
                            return Some(());
                        }
                        let target = self.spc;
                        self.set_sr(self.ssr);
                        self.delay(bus, pc, target);
                    }
                    _ => self.unimpl(bus, op, pc, slot_of),
                },
                0xC => self.r[n] = self.rd8(bus, self.r[m].wrapping_add(self.r[0]))? as i8 as i32 as u32,
                0xD => self.r[n] = self.rd16(bus, self.r[m].wrapping_add(self.r[0]))? as i16 as i32 as u32,
                0xE => self.r[n] = self.rd32(bus, self.r[m].wrapping_add(self.r[0]))?,
                0xF => self.mac_l(bus, n, m)?,
                _ => self.unimpl(bus, op, pc, slot_of),
            },
            0x1 => self.wr32(bus, self.r[n].wrapping_add(d4 * 4), self.r[m])?, // MOV.L Rm,@(disp,Rn)
            0x2 => match op & 0xF {
                0x0 => self.wr8(bus, self.r[n], self.r[m] as u8)?,
                0x1 => self.wr16(bus, self.r[n], self.r[m] as u16)?,
                0x2 => self.wr32(bus, self.r[n], self.r[m])?,
                0x4 => {
                    let a = self.r[n].wrapping_sub(1);
                    self.wr8(bus, a, self.r[m] as u8)?;
                    self.r[n] = a;
                }
                0x5 => {
                    let a = self.r[n].wrapping_sub(2);
                    self.wr16(bus, a, self.r[m] as u16)?;
                    self.r[n] = a;
                }
                0x6 => {
                    let a = self.r[n].wrapping_sub(4);
                    self.wr32(bus, a, self.r[m])?;
                    self.r[n] = a;
                }
                0x7 => {
                    // DIV0S
                    let q = self.r[n] >> 31 != 0;
                    let mm = self.r[m] >> 31 != 0;
                    self.set_flag(SR_Q, q);
                    self.set_flag(SR_M, mm);
                    self.set_t(q != mm);
                }
                0x8 => self.set_t(self.r[n] & self.r[m] == 0), // TST
                0x9 => self.r[n] &= self.r[m],
                0xA => self.r[n] ^= self.r[m],
                0xB => self.r[n] |= self.r[m],
                0xC => {
                    // CMP/STR
                    let x = self.r[n] ^ self.r[m];
                    let eq = x & 0xFF == 0 || x & 0xFF00 == 0 || x & 0xFF_0000 == 0 || x & 0xFF00_0000 == 0;
                    self.set_t(eq);
                }
                0xD => self.r[n] = (self.r[m] << 16) | (self.r[n] >> 16), // XTRCT
                0xE => self.macl = (self.r[n] as u16 as u32).wrapping_mul(self.r[m] as u16 as u32), // MULU.W
                0xF => self.macl = ((self.r[n] as i16 as i32).wrapping_mul(self.r[m] as i16 as i32)) as u32, // MULS.W
                _ => self.unimpl(bus, op, pc, slot_of),
            },
            0x3 => {
                let (rn, rm) = (self.r[n], self.r[m]);
                match op & 0xF {
                    0x0 => self.set_t(rn == rm),
                    0x2 => self.set_t(rn >= rm),
                    0x3 => self.set_t(rn as i32 >= rm as i32),
                    0x4 => self.div1(n, m),
                    0x5 => {
                        let p = rn as u64 * rm as u64;
                        (self.mach, self.macl) = ((p >> 32) as u32, p as u32);
                    }
                    0x6 => self.set_t(rn > rm),
                    0x7 => self.set_t(rn as i32 > rm as i32),
                    0x8 => self.r[n] = rn.wrapping_sub(rm),
                    0xA => {
                        // SUBC
                        let (a, b1) = rn.overflowing_sub(rm);
                        let (a, b2) = a.overflowing_sub(self.t() as u32);
                        self.r[n] = a;
                        self.set_t(b1 || b2);
                    }
                    0xB => {
                        let (a, o) = (rn as i32).overflowing_sub(rm as i32);
                        self.r[n] = a as u32;
                        self.set_t(o);
                    }
                    0xC => self.r[n] = rn.wrapping_add(rm),
                    0xD => {
                        let p = (rn as i32 as i64) * (rm as i32 as i64);
                        (self.mach, self.macl) = ((p >> 32) as u32, p as u32);
                    }
                    0xE => {
                        // ADDC
                        let (a, c1) = rn.overflowing_add(rm);
                        let (a, c2) = a.overflowing_add(self.t() as u32);
                        self.r[n] = a;
                        self.set_t(c1 || c2);
                    }
                    0xF => {
                        let (a, o) = (rn as i32).overflowing_add(rm as i32);
                        self.r[n] = a as u32;
                        self.set_t(o);
                    }
                    _ => self.unimpl(bus, op, pc, slot_of),
                }
            }
            0x4 => self.exec4(bus, op, pc, slot_of, n, m)?,
            0x5 => self.r[n] = self.rd32(bus, self.r[m].wrapping_add(d4 * 4))?, // MOV.L @(disp,Rm),Rn
            0x6 => {
                let rm = self.r[m];
                match op & 0xF {
                    0x0 => self.r[n] = self.rd8(bus, rm)? as i8 as i32 as u32,
                    0x1 => self.r[n] = self.rd16(bus, rm)? as i16 as i32 as u32,
                    0x2 => self.r[n] = self.rd32(bus, rm)?,
                    0x3 => self.r[n] = rm,
                    0x4 => {
                        let v = self.rd8(bus, rm)? as i8 as i32 as u32;
                        if n != m {
                            self.r[m] = rm.wrapping_add(1);
                        }
                        self.r[n] = v;
                    }
                    0x5 => {
                        let v = self.rd16(bus, rm)? as i16 as i32 as u32;
                        if n != m {
                            self.r[m] = rm.wrapping_add(2);
                        }
                        self.r[n] = v;
                    }
                    0x6 => {
                        let v = self.rd32(bus, rm)?;
                        if n != m {
                            self.r[m] = rm.wrapping_add(4);
                        }
                        self.r[n] = v;
                    }
                    0x7 => self.r[n] = !rm,
                    0x8 => self.r[n] = (rm & 0xFFFF_0000) | ((rm & 0xFF) << 8) | ((rm >> 8) & 0xFF), // SWAP.B
                    0x9 => self.r[n] = rm.rotate_left(16),                                           // SWAP.W
                    0xA => {
                        // NEGC
                        let t = self.t() as u32;
                        let tmp = 0u32.wrapping_sub(rm);
                        self.r[n] = tmp.wrapping_sub(t);
                        self.set_t(tmp != 0 || tmp < t);
                    }
                    0xB => self.r[n] = 0u32.wrapping_sub(rm),
                    0xC => self.r[n] = rm & 0xFF,
                    0xD => self.r[n] = rm & 0xFFFF,
                    0xE => self.r[n] = rm as i8 as i32 as u32,
                    0xF => self.r[n] = rm as i16 as i32 as u32,
                    _ => unreachable!(),
                }
            }
            0x7 => self.r[n] = self.r[n].wrapping_add(i8s), // ADD #imm,Rn
            0x8 => match n {
                0x0 => self.wr8(bus, self.r[m].wrapping_add(d4), self.r[0] as u8)?,
                0x1 => self.wr16(bus, self.r[m].wrapping_add(d4 * 2), self.r[0] as u16)?,
                0x4 => self.r[0] = self.rd8(bus, self.r[m].wrapping_add(d4))? as i8 as i32 as u32,
                0x5 => self.r[0] = self.rd16(bus, self.r[m].wrapping_add(d4 * 2))? as i16 as i32 as u32,
                0x8 => self.set_t(self.r[0] == i8s), // CMP/EQ #imm,R0
                0x9 | 0xB | 0xD | 0xF => {
                    // BT, BF, BT/S, BF/S
                    let target = pc.wrapping_add(4).wrapping_add(i8s << 1);
                    let want = n == 0x9 || n == 0xD;
                    let taken = self.t() == want;
                    match (n >= 0xD, taken) {
                        (false, true) => self.next_pc = target,
                        (true, true) => self.delay(bus, pc, target),
                        (true, false) => {
                            // The slot runs either way.
                            let next = pc.wrapping_add(4);
                            self.delay(bus, pc, next);
                        }
                        (false, false) => {}
                    }
                }
                _ => self.unimpl(bus, op, pc, slot_of),
            },
            0x9 => {
                // MOV.W @(disp,PC),Rn
                let a = pc.wrapping_add(4).wrapping_add(d8 * 2);
                self.r[n] = self.rd16(bus, a)? as i16 as i32 as u32;
            }
            0xA | 0xB => {
                // BRA, BSR
                let disp = (((op & 0xFFF) as i32) << 20 >> 19) as u32;
                let target = pc.wrapping_add(4).wrapping_add(disp);
                if op >> 12 == 0xB {
                    self.pr = pc.wrapping_add(4);
                }
                self.delay(bus, pc, target);
            }
            0xC => self.execc(bus, op, pc, slot_of, d8, i8s)?,
            0xD => {
                // MOV.L @(disp,PC),Rn
                let a = (pc & !3).wrapping_add(4).wrapping_add(d8 * 4);
                self.r[n] = self.rd32(bus, a)?;
            }
            0xE => self.r[n] = i8s, // MOV #imm,Rn
            0xF => {
                if op == HLE_TRAP {
                    self.hle = Some(pc);
                } else {
                    self.exec_fpu(bus, op, pc, slot_of)?;
                }
            }
            _ => unreachable!(),
        }
        Some(())
    }

    fn exec4<B: Bus>(&mut self, bus: &mut B, op: u16, pc: u32, slot_of: Option<u32>, n: usize, m: usize) -> Option<()> {
        let lo = op & 0xFF;
        match op & 0xF {
            0xC => {
                // SHAD Rm,Rn
                let s = self.r[m] as i32;
                let v = self.r[n];
                self.r[n] = if s >= 0 {
                    v << (s & 0x1F)
                } else if s & 0x1F == 0 {
                    ((v as i32) >> 31) as u32
                } else {
                    ((v as i32) >> ((!s & 0x1F) + 1)) as u32
                };
                return Some(());
            }
            0xD => {
                // SHLD Rm,Rn
                let s = self.r[m] as i32;
                let v = self.r[n];
                self.r[n] = if s >= 0 {
                    v << (s & 0x1F)
                } else if s & 0x1F == 0 {
                    0
                } else {
                    v >> ((!s & 0x1F) + 1)
                };
                return Some(());
            }
            0xF => {
                self.mac_w(bus, n, m)?;
                return Some(());
            }
            _ => {}
        }
        if op & 0x8F == 0x8E || op & 0x8F == 0x87 {
            // LDC Rm,Rn_BANK / LDC.L @Rm+,Rn_BANK (n here is Rm, bits 4-6 the bank register)
            if !self.privileged() {
                self.illegal(bus, pc, slot_of);
                return Some(());
            }
            let b = m & 7;
            if op & 0xF == 0xE {
                self.rbank[b] = self.r[n];
            } else {
                self.rbank[b] = self.rd32(bus, self.r[n])?;
                self.r[n] = self.r[n].wrapping_add(4);
            }
            return Some(());
        }
        if op & 0x8F == 0x83 {
            // STC.L Rm_BANK,@-Rn
            if !self.privileged() {
                self.illegal(bus, pc, slot_of);
                return Some(());
            }
            let a = self.r[n].wrapping_sub(4);
            self.wr32(bus, a, self.rbank[m & 7])?;
            self.r[n] = a;
            return Some(());
        }
        let rn = self.r[n];
        match lo {
            0x00 => {
                self.set_t(rn >> 31 != 0);
                self.r[n] = rn << 1;
            } // SHLL
            0x01 => {
                self.set_t(rn & 1 != 0);
                self.r[n] = rn >> 1;
            } // SHLR
            0x04 => {
                self.set_t(rn >> 31 != 0);
                self.r[n] = rn.rotate_left(1);
            } // ROTL
            0x05 => {
                self.set_t(rn & 1 != 0);
                self.r[n] = rn.rotate_right(1);
            } // ROTR
            0x08 => self.r[n] = rn << 2,
            0x09 => self.r[n] = rn >> 2,
            0x10 => {
                // DT
                let v = rn.wrapping_sub(1);
                self.r[n] = v;
                self.set_t(v == 0);
            }
            0x11 => self.set_t(rn as i32 >= 0), // CMP/PZ
            0x15 => self.set_t(rn as i32 > 0),  // CMP/PL
            0x18 => self.r[n] = rn << 8,
            0x19 => self.r[n] = rn >> 8,
            0x1B => {
                // TAS.B @Rn
                let v = self.rd8(bus, rn)?;
                self.set_t(v == 0);
                self.wr8(bus, rn, v | 0x80)?;
            }
            0x20 => {
                self.set_t(rn >> 31 != 0);
                self.r[n] = rn << 1;
            } // SHAL
            0x21 => {
                self.set_t(rn & 1 != 0);
                self.r[n] = ((rn as i32) >> 1) as u32;
            } // SHAR
            0x24 => {
                let t = self.t() as u32;
                self.set_t(rn >> 31 != 0);
                self.r[n] = (rn << 1) | t;
            } // ROTCL
            0x25 => {
                let t = self.t() as u32;
                self.set_t(rn & 1 != 0);
                self.r[n] = (rn >> 1) | (t << 31);
            } // ROTCR
            0x28 => self.r[n] = rn << 16,
            0x29 => self.r[n] = rn >> 16,
            0x0B => {
                // JSR @Rn
                self.pr = pc.wrapping_add(4);
                self.delay(bus, pc, rn);
            }
            0x2B => self.delay(bus, pc, rn), // JMP @Rn
            // LDS Rm,MACH/MACL/PR/FPUL/FPSCR
            0x0A => self.mach = rn,
            0x1A => self.macl = rn,
            0x2A => self.pr = rn,
            0x5A | 0x6A => {
                if self.fpu_disabled(bus, pc, slot_of) {
                    return Some(());
                }
                if lo == 0x5A {
                    self.fpul = rn;
                } else {
                    self.set_fpscr(rn);
                }
            }
            // LDS.L @Rm+,...
            0x06 | 0x16 | 0x26 | 0x56 | 0x66 => {
                if lo >= 0x56 && self.fpu_disabled(bus, pc, slot_of) {
                    return Some(());
                }
                let v = self.rd32(bus, rn)?;
                self.r[n] = rn.wrapping_add(4);
                match lo {
                    0x06 => self.mach = v,
                    0x16 => self.macl = v,
                    0x26 => self.pr = v,
                    0x56 => self.fpul = v,
                    _ => self.set_fpscr(v),
                }
            }
            // STS.L ...,@-Rn
            0x02 | 0x12 | 0x22 | 0x52 | 0x62 => {
                if lo >= 0x52 && self.fpu_disabled(bus, pc, slot_of) {
                    return Some(());
                }
                let v = match lo {
                    0x02 => self.mach,
                    0x12 => self.macl,
                    0x22 => self.pr,
                    0x52 => self.fpul,
                    _ => self.fpscr,
                };
                let a = rn.wrapping_sub(4);
                self.wr32(bus, a, v)?;
                self.r[n] = a;
            }
            // LDC Rm,SR/GBR/VBR/SSR/SPC/DBR
            0x0E | 0x1E | 0x2E | 0x3E | 0x4E | 0xFA => {
                if lo != 0x1E && !self.privileged() {
                    self.illegal(bus, pc, slot_of);
                    return Some(());
                }
                self.ldc(lo >> 4, rn);
            }
            // LDC.L @Rm+,SR/GBR/VBR/SSR/SPC/DBR
            0x07 | 0x17 | 0x27 | 0x37 | 0x47 | 0xF6 => {
                if lo != 0x17 && !self.privileged() {
                    self.illegal(bus, pc, slot_of);
                    return Some(());
                }
                let v = self.rd32(bus, rn)?;
                self.r[n] = rn.wrapping_add(4);
                self.ldc(if lo == 0xF6 { 0xF } else { lo >> 4 }, v);
            }
            // STC.L SR/GBR/VBR/SSR/SPC/SGR/DBR,@-Rn
            0x03 | 0x13 | 0x23 | 0x33 | 0x43 | 0x32 | 0xF2 => {
                if lo != 0x13 && !self.privileged() {
                    self.illegal(bus, pc, slot_of);
                    return Some(());
                }
                let v = match lo {
                    0x03 => self.sr,
                    0x13 => self.gbr,
                    0x23 => self.vbr,
                    0x33 => self.ssr,
                    0x43 => self.spc,
                    0x32 => self.sgr,
                    _ => self.dbr,
                };
                let a = rn.wrapping_sub(4);
                self.wr32(bus, a, v)?;
                self.r[n] = a;
            }
            _ => self.unimpl(bus, op, pc, slot_of),
        }
        Some(())
    }

    fn ldc(&mut self, sel: u16, v: u32) {
        match sel {
            0x0 => self.set_sr(v),
            0x1 => self.gbr = v,
            0x2 => self.vbr = v,
            0x3 => self.ssr = v,
            0x4 => self.spc = v,
            _ => self.dbr = v,
        }
    }

    fn execc<B: Bus>(&mut self, bus: &mut B, op: u16, pc: u32, slot_of: Option<u32>, d8: u32, i8s: u32) -> Option<()> {
        let gbr = self.gbr;
        match (op >> 8) & 0xF {
            0x0 => self.wr8(bus, gbr.wrapping_add(d8), self.r[0] as u8)?,
            0x1 => self.wr16(bus, gbr.wrapping_add(d8 * 2), self.r[0] as u16)?,
            0x2 => self.wr32(bus, gbr.wrapping_add(d8 * 4), self.r[0])?,
            0x3 => {
                // TRAPA #imm (manual 5.6.2: SPC = the next instruction)
                self.ccn.tra = d8 << 2;
                self.exception(bus, 0x160, pc.wrapping_add(2));
            }
            0x4 => self.r[0] = self.rd8(bus, gbr.wrapping_add(d8))? as i8 as i32 as u32,
            0x5 => self.r[0] = self.rd16(bus, gbr.wrapping_add(d8 * 2))? as i16 as i32 as u32,
            0x6 => self.r[0] = self.rd32(bus, gbr.wrapping_add(d8 * 4))?,
            0x7 => self.r[0] = (pc & !3).wrapping_add(4).wrapping_add(d8 * 4), // MOVA
            0x8 => self.set_t(self.r[0] & d8 == 0),
            0x9 => self.r[0] &= d8,
            0xA => self.r[0] ^= d8,
            0xB => self.r[0] |= d8,
            0xC..=0xF => {
                let a = gbr.wrapping_add(self.r[0]);
                let v = self.rd8(bus, a)? as u32;
                match (op >> 8) & 0xF {
                    0xC => self.set_t(v & d8 == 0),
                    0xD => self.wr8(bus, a, (v & d8) as u8)?,
                    0xE => self.wr8(bus, a, (v ^ d8) as u8)?,
                    _ => self.wr8(bus, a, (v | d8) as u8)?,
                }
            }
            _ => {
                let _ = i8s;
                self.unimpl(bus, op, pc, slot_of)
            }
        }
        Some(())
    }

    fn unimpl<B: Bus>(&mut self, bus: &mut B, op: u16, pc: u32, slot_of: Option<u32>) {
        self.unimplemented += 1;
        self.last_unimplemented = Some((pc, op));
        self.illegal(bus, pc, slot_of);
    }

    /// DIV1 Rm,Rn: the manual's C model (section 9, DIV1).
    fn div1(&mut self, n: usize, m: usize) {
        let old_q = self.flag(SR_Q);
        let mm = self.flag(SR_M);
        let mut q = self.r[n] & 0x8000_0000 != 0;
        let tmp2 = self.r[m];
        let mut rn = (self.r[n] << 1) | self.t() as u32;
        let tmp0 = rn;
        let tmp1 = if old_q == mm {
            rn = rn.wrapping_sub(tmp2);
            rn > tmp0
        } else {
            rn = rn.wrapping_add(tmp2);
            rn < tmp0
        };
        // The manual's four (old Q, M) cases reduce to: M = 0, Q = Q != tmp1; M = 1, Q = Q == tmp1.
        q = if mm { q == tmp1 } else { q != tmp1 };
        self.r[n] = rn;
        self.set_flag(SR_Q, q);
        self.set_t(q == mm);
    }

    /// MAC.L @Rm+,@Rn+ (Rn is read first). With S, the sum saturates to 48 bits and MACH's upper
    /// half is kept, as the manual's model does.
    fn mac_l<B: Bus>(&mut self, bus: &mut B, n: usize, m: usize) -> Option<()> {
        let vn = self.rd32(bus, self.r[n])? as i32 as i64;
        self.r[n] = self.r[n].wrapping_add(4);
        let vm = self.rd32(bus, self.r[m])? as i32 as i64;
        self.r[m] = self.r[m].wrapping_add(4);
        let prod = vn * vm;
        if self.flag(SR_S) {
            let acc = ((((self.mach as u64 & 0xFFFF) << 32) | self.macl as u64) << 16) as i64 >> 16;
            let sum = (acc + prod).clamp(-(1i64 << 47), (1i64 << 47) - 1);
            self.mach = (self.mach & 0xFFFF_0000) | ((sum >> 32) as u32 & 0xFFFF);
            self.macl = sum as u32;
        } else {
            let acc = (((self.mach as u64) << 32) | self.macl as u64) as i64;
            let sum = acc.wrapping_add(prod);
            (self.mach, self.macl) = ((sum >> 32) as u32, sum as u32);
        }
        Some(())
    }

    /// MAC.W @Rm+,@Rn+: the manual's C model (with S, MACL saturates to 32 bits, MACH unchanged).
    fn mac_w<B: Bus>(&mut self, bus: &mut B, n: usize, m: usize) -> Option<()> {
        let vn = self.rd16(bus, self.r[n])? as i16 as i32;
        self.r[n] = self.r[n].wrapping_add(2);
        let vm = self.rd16(bus, self.r[m])? as i16 as i32;
        self.r[m] = self.r[m].wrapping_add(2);
        let prod = vn.wrapping_mul(vm);
        if self.flag(SR_S) {
            self.macl = (self.macl as i32).saturating_add(prod) as u32;
        } else {
            let acc = (((self.mach as u64) << 32) | self.macl as u64) as i64;
            let sum = acc.wrapping_add(prod as i64);
            (self.mach, self.macl) = ((sum >> 32) as u32, sum as u32);
        }
        Some(())
    }
}

// Save states (crate::state): the machine's fields in a fixed order; diagnostics are not kept.
crate::fields!(Sh4 {
    r,
    rbank,
    sr,
    gbr,
    vbr,
    ssr,
    spc,
    sgr,
    dbr,
    mach,
    macl,
    pr,
    pc,
    fpscr,
    fpul,
    fr,
    xf,
    cycles,
    sleeping,
    ccn,
    next_pc,
    cur_pc,
    slot_branch
});
