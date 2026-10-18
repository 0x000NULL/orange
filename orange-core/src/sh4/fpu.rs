//! The SH-4 FPU: FPSCR, the register banks, and every FPU instruction of the SH-4 software manual
//! (REJ09B0318-0600): section 6 (formats, FPSCR, rounding, exceptions, the graphics instructions)
//! and section 9's C models, which this file follows case by case:
//!
//! - operands are classified as the manual's `data_type_of` does: with FPSCR.DN = 1 a denormal is a
//!   zero; the SH-4's NaNs are inverted against IEEE 754-2008 (fraction MSB 1 = signaling);
//! - an sNaN operand is invalid (V); a qNaN gives the default qNaN (7FBFFFFFh / 7FF7FFFF_FFFFFFFFh),
//!   never a propagated payload; a denormal operand with DN = 0 is an FPU error (E), which always
//!   traps;
//! - the arithmetic is exact (softfloat: one rounding, RN or RZ); `check` is the manual's
//!   `check_single_exception`/`check_double_exception`: overflow sets O and I; a result that is tiny
//!   *after* rounding is flushed to zero with I under DN, and sets U only together with I (6.7.1);
//!   and if any of the O/U/I enables is set the instruction traps whether or not anything happened,
//!   leaving the destination unchanged (the note on FADD, FMUL, FDIV, FMAC);
//! - FIPR and FTRV follow the manual's published model (products truncated, a sum truncated, I
//!   always set). Renesas say the model is "simplified, and differs from the hardware" in low bits:
//!   CLEAN-ROOM records that the silicon's exact bits are unknown.
//!
//! FSCA and FSRRA are not in this manual. They follow Renesas's SH-4A software manual
//! (REJ09B0003-0150Z, Rev. 1.50, 2004-10, sections 10.3.19 and 10.3.22; allowed
//! for these two only, 2026-10-18): encodings, operation, special cases and the 2^-21 error bound.
//! Where the SH7091 differs from the SH-4A is provisional until a title shows it.

use super::softfloat::{self as sf, Env, Flags, Fmt, Round};
use super::{Bus, SR_FD, Sh4};

pub const FPSCR_RM: u32 = 3;
pub const FPSCR_DN: u32 = 1 << 18;
pub const FPSCR_PR: u32 = 1 << 19;
pub const FPSCR_SZ: u32 = 1 << 20;
pub const FPSCR_FR: u32 = 1 << 21;
const FPSCR_MASK: u32 = 0x003F_FFFF;
const CAUSE: u32 = 0x3F << 12;
const CAUSE_E: u32 = 1 << 17;
/// Exception kinds, by their bit within the cause/enable/flag fields.
const I: u32 = 0;
const U: u32 = 1;
const O: u32 = 2;
const Z: u32 = 3;
const V: u32 = 4;
const ENABLE_OUI: u32 = 0x7 << 7;
const ENABLE_VOUI: u32 = 0xB80;
const QNAN32: u32 = 0x7FBF_FFFF;
const QNAN64: u64 = 0x7FF7_FFFF_FFFF_FFFF;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kind {
    Norm,
    Zero,
    Inf,
    Denorm,
    QNan,
    SNan,
}

fn kind32(x: u32, dn: bool) -> Kind {
    let abs = x & 0x7FFF_FFFF;
    if abs < 0x0080_0000 {
        if abs == 0 || dn { Kind::Zero } else { Kind::Denorm }
    } else if abs < 0x7F80_0000 {
        Kind::Norm
    } else if abs == 0x7F80_0000 {
        Kind::Inf
    } else if abs < 0x7FC0_0000 {
        Kind::QNan
    } else {
        Kind::SNan
    }
}

fn kind64(x: u64, dn: bool) -> Kind {
    let abs = x & 0x7FFF_FFFF_FFFF_FFFF;
    let exp = abs >> 52;
    if exp == 0 {
        if abs == 0 || dn { Kind::Zero } else { Kind::Denorm }
    } else if exp < 0x7FF {
        Kind::Norm
    } else if abs & 0x000F_FFFF_FFFF_FFFF == 0 {
        Kind::Inf
    } else if abs & 0x0008_0000_0000_0000 == 0 {
        Kind::QNan
    } else {
        Kind::SNan
    }
}

/// What an arithmetic step decided: a value to write, or a trap (the destination unchanged).
type Outcome = Option<u64>;

impl Sh4 {
    /// Writes FPSCR, swapping the register banks when FR changes.
    pub fn set_fpscr(&mut self, v: u32) {
        let v = v & FPSCR_MASK;
        if (v ^ self.fpscr) & FPSCR_FR != 0 {
            std::mem::swap(&mut self.fr, &mut self.xf);
        }
        self.fpscr = v;
    }

    fn dn(&self) -> bool {
        self.fpscr & FPSCR_DN != 0
    }
    fn env(&self) -> Env {
        Env { round: if self.fpscr & FPSCR_RM == 1 { Round::Zero } else { Round::Nearest }, oe: false, ue: false }
    }
    fn raise(&mut self, k: u32) {
        self.fpscr |= (1 << (12 + k)) | (1 << (2 + k));
    }
    fn enabled(&self, k: u32) -> bool {
        self.fpscr & (1 << (7 + k)) != 0
    }
    fn cause_i(&self) -> bool {
        self.fpscr & (1 << 12) != 0
    }

    pub(crate) fn dr(&self, n: usize) -> u64 {
        ((self.fr[n] as u64) << 32) | self.fr[n + 1] as u64
    }
    fn set_dr(&mut self, n: usize, v: u64) {
        self.fr[n] = (v >> 32) as u32;
        self.fr[n + 1] = v as u32;
    }
    /// A 64-bit pair register for SZ = 1 moves: DRn for an even field, XDn (n & ~1) for an odd one.
    fn pair(&self, field: usize) -> u64 {
        let r = if field & 1 == 0 { &self.fr } else { &self.xf };
        let n = field & !1;
        ((r[n] as u64) << 32) | r[n + 1] as u64
    }
    fn set_pair(&mut self, field: usize, v: u64) {
        let n = field & !1;
        let r = if field & 1 == 0 { &mut self.fr } else { &mut self.xf };
        r[n] = (v >> 32) as u32;
        r[n + 1] = v as u32;
    }

    /// The manual's `invalid`: V, then the default qNaN, or a trap when V is enabled.
    fn invalid(&mut self, double: bool) -> Outcome {
        self.raise(V);
        if self.enabled(V) { None } else { Some(if double { QNAN64 } else { QNAN32 as u64 }) }
    }

    /// An operand as the double softfloat works on (denormals flushed under DN).
    fn operand(&self, raw: u64, double: bool) -> u64 {
        let dn = self.dn();
        if double {
            if kind64(raw, dn) == Kind::Zero { raw & (1 << 63) } else { raw }
        } else {
            let x = raw as u32;
            if kind32(x, dn) == Kind::Zero { ((x >> 31) as u64) << 63 } else { (f32::from_bits(x) as f64).to_bits() }
        }
    }

    /// A softfloat result as the destination's raw bits.
    fn to_raw(r: u64, double: bool) -> u64 {
        if double { r } else { (f64::from_bits(r) as f32).to_bits() as u64 }
    }

    /// Turns a softfloat result into an outcome. `check` runs the manual's check_*_exception (the
    /// path both operands normal take), `traps` the enables that trap regardless when it does.
    fn finish(&mut self, r: u64, f: Flags, double: bool, check: bool, traps: u32) -> Outcome {
        if f.invalid != 0 {
            return self.invalid(double);
        }
        if f.zero_divide {
            self.raise(Z);
            return if self.enabled(Z) { None } else { Some(Self::to_raw(r, double)) };
        }
        let mut raw = Self::to_raw(r, double);
        if check {
            if f.overflow {
                self.raise(O);
                self.raise(I);
            }
            if f.inexact {
                self.raise(I);
            }
            let (tiny, sign) = if double {
                (raw & 0x7FF0_0000_0000_0000 == 0 && raw & 0x7FFF_FFFF_FFFF_FFFF != 0, raw & (1 << 63))
            } else {
                (raw & 0x7F80_0000 == 0 && raw & 0x7FFF_FFFF != 0, raw & 0x8000_0000)
            };
            if tiny && self.dn() {
                self.raise(I);
                raw = sign;
            }
            if raw_is_tiny_or_zero(r, double) && self.cause_i() {
                self.raise(U);
            }
            if self.fpscr & traps != 0 {
                return None;
            }
        }
        Some(raw)
    }

    /// Raises the FPU exception (EXPEVT 120h) for a trapped instruction.
    fn fpu_trap<B: Bus>(&mut self, bus: &mut B, pc: u32, slot_of: Option<u32>) {
        self.exception(bus, 0x120, slot_of.unwrap_or(pc));
    }

    /// Whether SR.FD makes this FPU instruction raise the FPU-disable exception (manual 5.6 (11),
    /// (12)); if so it has been raised.
    pub(super) fn fpu_disabled<B: Bus>(&mut self, bus: &mut B, pc: u32, slot_of: Option<u32>) -> bool {
        if self.sr & SR_FD == 0 {
            return false;
        }
        match slot_of {
            Some(branch) => self.exception(bus, 0x820, branch),
            None => self.exception(bus, 0x800, pc),
        }
        true
    }

    /// The 1111 group.
    pub(super) fn exec_fpu<B: Bus>(&mut self, bus: &mut B, op: u16, pc: u32, slot_of: Option<u32>) -> Option<()> {
        if self.fpu_disabled(bus, pc, slot_of) {
            return Some(());
        }
        let n = ((op >> 8) & 0xF) as usize;
        let m = ((op >> 4) & 0xF) as usize;
        let pr = self.fpscr & FPSCR_PR != 0;
        let sz = self.fpscr & FPSCR_SZ != 0;
        match op & 0xF {
            0x0..=0x3 => {
                if pr && (n | m) & 1 != 0 {
                    self.unimpl(bus, op, pc, slot_of);
                    return Some(());
                }
                let out = self.binop((op & 0xF) as u8, n, m, pr);
                self.write_or_trap(bus, out, n, pr, pc, slot_of);
            }
            0x4 | 0x5 => {
                if pr && (n | m) & 1 != 0 {
                    self.unimpl(bus, op, pc, slot_of);
                    return Some(());
                }
                if !self.fcmp(op & 0xF == 0x5, n, m, pr) {
                    self.fpu_trap(bus, pc, slot_of);
                }
            }
            0x6 => {
                let a = self.r[0].wrapping_add(self.r[m]);
                self.fload(bus, a, n, sz)?;
            }
            0x7 => {
                let a = self.r[0].wrapping_add(self.r[n]);
                self.fstore(bus, a, m, sz)?;
            }
            0x8 => {
                let a = self.r[m];
                self.fload(bus, a, n, sz)?;
            }
            0x9 => {
                let a = self.r[m];
                self.fload(bus, a, n, sz)?;
                self.r[m] = a.wrapping_add(if sz { 8 } else { 4 });
            }
            0xA => {
                let a = self.r[n];
                self.fstore(bus, a, m, sz)?;
            }
            0xB => {
                let a = self.r[n].wrapping_sub(if sz { 8 } else { 4 });
                self.fstore(bus, a, m, sz)?;
                self.r[n] = a;
            }
            0xC => {
                if sz {
                    let v = self.pair(m);
                    self.set_pair(n, v);
                } else {
                    self.fr[n] = self.fr[m];
                }
            }
            0xD => self.exec_fpu_d(bus, op, pc, slot_of, n, m, pr),
            0xE => {
                // FMAC FR0,FRm,FRn (single only)
                if pr {
                    self.unimpl(bus, op, pc, slot_of);
                    return Some(());
                }
                let out = self.fmac(n, m);
                self.write_or_trap(bus, out, n, false, pc, slot_of);
            }
            _ => self.unimpl(bus, op, pc, slot_of),
        }
        Some(())
    }

    fn write_or_trap<B: Bus>(&mut self, bus: &mut B, out: Outcome, n: usize, double: bool, pc: u32, slot_of: Option<u32>) {
        match out {
            Some(v) if double => self.set_dr(n, v),
            Some(v) => self.fr[n] = v as u32,
            None => self.fpu_trap(bus, pc, slot_of),
        }
    }

    fn fload<B: Bus>(&mut self, bus: &mut B, a: u32, n: usize, sz: bool) -> Option<()> {
        if sz {
            // A pair: FR(2n) at the lower address (manual 2.5 note: the halves of a 64-bit access are
            // reversed in little-endian mode).
            let hi = self.rd32(bus, a)?;
            let lo = self.rd32(bus, a.wrapping_add(4))?;
            self.set_pair(n, ((hi as u64) << 32) | lo as u64);
        } else {
            self.fr[n] = self.rd32(bus, a)?;
        }
        Some(())
    }

    fn fstore<B: Bus>(&mut self, bus: &mut B, a: u32, m: usize, sz: bool) -> Option<()> {
        if sz {
            let v = self.pair(m);
            self.wr32(bus, a, (v >> 32) as u32)?;
            self.wr32(bus, a.wrapping_add(4), v as u32)?;
        } else {
            self.wr32(bus, a, self.fr[m])?;
        }
        Some(())
    }

    /// FADD (0), FSUB (1), FMUL (2), FDIV (3): FRn op FRm.
    fn binop(&mut self, kind: u8, n: usize, m: usize, double: bool) -> Outcome {
        self.fpscr &= !CAUSE;
        let dn = self.dn();
        let (rn, rm) = if double { (self.dr(n), self.dr(m)) } else { (self.fr[n] as u64, self.fr[m] as u64) };
        let (kn, km) = if double { (kind64(rn, dn), kind64(rm, dn)) } else { (kind32(rn as u32, dn), kind32(rm as u32, dn)) };
        if kn == Kind::SNan || km == Kind::SNan {
            return self.invalid(double);
        }
        if kn == Kind::QNan || km == Kind::QNan {
            return Some(if double { QNAN64 } else { QNAN32 as u64 });
        }
        if kn == Kind::Denorm || km == Kind::Denorm {
            self.fpscr |= CAUSE_E;
            return None;
        }
        let (a, b) = (self.operand(rn, double), self.operand(rm, double));
        let fmt = if double { Fmt::Double } else { Fmt::Single };
        let env = self.env();
        let (r, f) = match kind {
            0 => sf::add(a, b, false, fmt, env),
            1 => sf::add(a, b, true, fmt, env),
            2 => sf::mul(a, b, fmt, env),
            _ => sf::div(a, b, fmt, env),
        };
        let check = kn == Kind::Norm && km == Kind::Norm;
        self.finish(r, f, double, check, ENABLE_OUI)
    }

    /// FMAC FR0,FRm,FRn: FR0 * FRm + FRn, one rounding.
    fn fmac(&mut self, n: usize, m: usize) -> Outcome {
        self.fpscr &= !CAUSE;
        let dn = self.dn();
        let (r0, rm, rn) = (self.fr[0], self.fr[m], self.fr[n]);
        let (k0, km, kn) = (kind32(r0, dn), kind32(rm, dn), kind32(rn, dn));
        if [k0, km, kn].contains(&Kind::SNan) {
            return self.invalid(false);
        }
        if k0 == Kind::QNan || km == Kind::QNan {
            return Some(QNAN32 as u64);
        }
        if k0 == Kind::Denorm || km == Kind::Denorm {
            self.fpscr |= CAUSE_E;
            return None;
        }
        // An invalid product (0 x inf) wins over the addend's own kind (the manual's table).
        let prod_invalid = (k0 == Kind::Zero && km == Kind::Inf) || (k0 == Kind::Inf && km == Kind::Zero);
        if prod_invalid {
            return self.invalid(false);
        }
        if kn == Kind::Denorm {
            self.fpscr |= CAUSE_E;
            return None;
        }
        if kn == Kind::QNan {
            return Some(QNAN32 as u64);
        }
        let (a, c, b) = (self.operand(r0 as u64, false), self.operand(rm as u64, false), self.operand(rn as u64, false));
        let (r, f) = sf::mul_add(a, c, b, Fmt::Single, self.env());
        let check = k0 == Kind::Norm && km == Kind::Norm && (kn == Kind::Norm || kn == Kind::Zero);
        self.finish(r, f, false, check, ENABLE_OUI)
    }

    /// FCMP/EQ (gt = false) and FCMP/GT. False when the instruction traps.
    fn fcmp(&mut self, gt: bool, n: usize, m: usize, double: bool) -> bool {
        self.fpscr &= !CAUSE;
        let dn = self.dn();
        let (rn, rm) = if double { (self.dr(n), self.dr(m)) } else { (self.fr[n] as u64, self.fr[m] as u64) };
        let (kn, km) = if double { (kind64(rn, dn), kind64(rm, dn)) } else { (kind32(rn as u32, dn), kind32(rm as u32, dn)) };
        let invalid = kn == Kind::SNan || km == Kind::SNan || (gt && (kn == Kind::QNan || km == Kind::QNan));
        if invalid {
            self.raise(V);
            if self.enabled(V) {
                return false;
            }
            self.set_t(false);
            return true;
        }
        if kn == Kind::QNan || km == Kind::QNan {
            self.set_t(false);
            return true;
        }
        let ord = sf::compare(self.operand(rn, double), self.operand(rm, double));
        self.set_t(if gt { ord == std::cmp::Ordering::Greater } else { ord == std::cmp::Ordering::Equal });
        true
    }

    #[allow(clippy::too_many_arguments)]
    fn exec_fpu_d<B: Bus>(&mut self, bus: &mut B, op: u16, pc: u32, slot_of: Option<u32>, n: usize, m: usize, pr: bool) {
        match m {
            0x0 => self.fr[n] = self.fpul, // FSTS FPUL,FRn
            0x1 => self.fpul = self.fr[n], // FLDS FRm,FPUL
            0x2 => {
                // FLOAT FPUL,FRn/DRn
                self.fpscr &= !CAUSE;
                let d = (self.fpul as i32 as f64).to_bits();
                if pr {
                    if n & 1 != 0 {
                        return self.unimpl(bus, op, pc, slot_of);
                    }
                    self.set_dr(n, d);
                } else {
                    let (r, f) = sf::round_value(d, Fmt::Single, self.env());
                    if f.inexact {
                        self.raise(I);
                        if self.enabled(I) {
                            return self.fpu_trap(bus, pc, slot_of);
                        }
                    }
                    self.fr[n] = Self::to_raw(r, false) as u32;
                }
            }
            0x3 => {
                // FTRC FRm/DRm,FPUL
                self.fpscr &= !CAUSE;
                if pr && n & 1 != 0 {
                    return self.unimpl(bus, op, pc, slot_of);
                }
                match self.ftrc(n, pr) {
                    Some(v) => self.fpul = v,
                    None => self.fpu_trap(bus, pc, slot_of),
                }
            }
            0x4 => {
                // FNEG
                if pr {
                    self.fr[n & !1] ^= 0x8000_0000;
                } else {
                    self.fr[n] ^= 0x8000_0000;
                }
            }
            0x5 => {
                // FABS
                if pr {
                    self.fr[n & !1] &= 0x7FFF_FFFF;
                } else {
                    self.fr[n] &= 0x7FFF_FFFF;
                }
            }
            0x6 => {
                // FSQRT
                if pr && n & 1 != 0 {
                    return self.unimpl(bus, op, pc, slot_of);
                }
                let out = self.fsqrt(n, pr);
                self.write_or_trap(bus, out, n, pr, pc, slot_of);
            }
            0x8 | 0x9 => {
                // FLDI0, FLDI1 (single only)
                if pr {
                    return self.unimpl(bus, op, pc, slot_of);
                }
                self.fr[n] = if m == 8 { 0 } else { 0x3F80_0000 };
            }
            0xA => {
                // FCNVSD FPUL,DRn
                if !pr || n & 1 != 0 {
                    return self.unimpl(bus, op, pc, slot_of);
                }
                self.fpscr &= !CAUSE;
                let x = self.fpul;
                let out = match kind32(x, self.dn()) {
                    Kind::SNan => self.invalid(true),
                    Kind::QNan => Some(QNAN64),
                    Kind::Denorm => {
                        self.fpscr |= CAUSE_E;
                        None
                    }
                    _ => Some(self.operand(x as u64, false)),
                };
                self.write_or_trap(bus, out, n, true, pc, slot_of);
            }
            0xB => {
                // FCNVDS DRm,FPUL
                if !pr || n & 1 != 0 {
                    return self.unimpl(bus, op, pc, slot_of);
                }
                self.fpscr &= !CAUSE;
                let x = self.dr(n);
                let out = match kind64(x, self.dn()) {
                    Kind::SNan => self.invalid(false),
                    Kind::QNan => Some(QNAN32 as u64),
                    Kind::Inf => Some(Self::to_raw(x, false)),
                    Kind::Denorm => {
                        self.fpscr |= CAUSE_E;
                        None
                    }
                    _ => {
                        let (r, f) = sf::round_value(self.operand(x, true), Fmt::Single, self.env());
                        self.finish(r, f, false, true, ENABLE_OUI)
                    }
                };
                match out {
                    Some(v) => self.fpul = v as u32,
                    None => self.fpu_trap(bus, pc, slot_of),
                }
            }
            0xE => {
                // FIPR FVm,FVn: n field bits 11-10 = n, 9-8 = m
                if pr {
                    return self.unimpl(bus, op, pc, slot_of);
                }
                let (vn, vm) = ((n >> 2) * 4, (n & 3) * 4);
                self.fpscr &= !CAUSE;
                let a: [u32; 4] = std::array::from_fn(|i| self.fr[vm + i]);
                let b: [u32; 4] = std::array::from_fn(|i| self.fr[vn + i]);
                if self.fpscr & ENABLE_OUI == 0
                    && let Some(v) = fipr_fast(&a, &b)
                {
                    self.raise(I);
                    self.fr[vn + 3] = v;
                    return;
                }
                let out = self.fipr(a, b).and_then(|v| self.fipr_check(v));
                match out {
                    Some(v) => self.fr[vn + 3] = v,
                    None => self.fpu_trap(bus, pc, slot_of),
                }
            }
            0xF => match op {
                0xF3FD => {
                    // FSCHG
                    if pr {
                        return self.unimpl(bus, op, pc, slot_of);
                    }
                    self.fpscr ^= FPSCR_SZ;
                }
                0xFBFD => {
                    // FRCHG
                    if pr {
                        return self.unimpl(bus, op, pc, slot_of);
                    }
                    self.set_fpscr(self.fpscr ^ FPSCR_FR);
                }
                _ if op & 0x0300 == 0x0100 => {
                    // FTRV XMTRX,FVn
                    if pr {
                        return self.unimpl(bus, op, pc, slot_of);
                    }
                    self.ftrv(bus, (n >> 2) * 4, pc, slot_of);
                }
                _ if op & 0x0100 == 0 => {
                    // FSCA FPUL,DRn (1111nnn011111101; PR = 1 reserved)
                    if pr {
                        return self.unimpl(bus, op, pc, slot_of);
                    }
                    self.fpscr &= !CAUSE;
                    self.raise(I);
                    if self.enabled(I) {
                        return self.fpu_trap(bus, pc, slot_of);
                    }
                    let (s, c) = fsca(self.fpul);
                    self.fr[n & !1] = s;
                    self.fr[(n & !1) + 1] = c;
                }
                _ => self.unimpl(bus, op, pc, slot_of),
            },
            0x7 => {
                // FSRRA FRn (PR = 1 reserved)
                if pr {
                    return self.unimpl(bus, op, pc, slot_of);
                }
                self.fpscr &= !CAUSE;
                let x = self.fr[n];
                let neg = x >> 31 != 0;
                let out = match kind32(x, self.dn()) {
                    Kind::Norm if !neg => {
                        self.raise(I);
                        if self.enabled(I) { None } else { Some(fsrra(x) as u64) }
                    }
                    Kind::Denorm if !neg => {
                        self.fpscr |= CAUSE_E;
                        None
                    }
                    Kind::Zero => {
                        self.raise(Z);
                        if self.enabled(Z) { None } else { Some((x & 0x8000_0000 | 0x7F80_0000) as u64) }
                    }
                    Kind::Inf if !neg => Some(0),
                    Kind::QNan => Some(QNAN32 as u64),
                    _ => self.invalid(false), // a negative normal, denormal or infinity; an sNaN
                };
                self.write_or_trap(bus, out, n, false, pc, slot_of);
            }
            _ => self.unimpl(bus, op, pc, slot_of),
        }
    }

    /// FTRC: truncation to a signed 32-bit integer, with the manual's ranges (P_INT_*/N_INT_*); a
    /// NaN is treated as negative out of range (80000000h).
    fn ftrc(&mut self, n: usize, double: bool) -> Option<u32> {
        let invalid = |s: &mut Sh4, neg: bool| -> Option<u32> {
            s.raise(V);
            if s.enabled(V) { None } else { Some(if neg { 0x8000_0000 } else { 0x7FFF_FFFF }) }
        };
        let trunc = |d: f64| -> u32 { d.trunc() as i64 as i32 as u32 };
        if double {
            let x = self.dr(n);
            if x >> 63 == 0 {
                if x > 0x7FF0_0000_0000_0000 {
                    return invalid(self, true);
                }
                if x >= 0x41E0_0000_0000_0000 {
                    return invalid(self, false);
                }
            } else if x & 0x7FFF_FFFF_FFFF_FFFF >= 0x41E0_0000_0020_0000 {
                return invalid(self, true);
            }
            Some(trunc(f64::from_bits(x)))
        } else {
            let x = self.fr[n];
            if x >> 31 == 0 {
                if x > 0x7F80_0000 {
                    return invalid(self, true);
                }
                if x > 0x4EFF_FFFF {
                    return invalid(self, false);
                }
            } else if x & 0x7FFF_FFFF > 0x4F00_0000 {
                return invalid(self, true);
            }
            Some(trunc(f32::from_bits(x) as f64))
        }
    }

    fn fsqrt(&mut self, n: usize, double: bool) -> Outcome {
        self.fpscr &= !CAUSE;
        let dn = self.dn();
        let raw = if double { self.dr(n) } else { self.fr[n] as u64 };
        let k = if double { kind64(raw, dn) } else { kind32(raw as u32, dn) };
        let neg = if double { raw >> 63 != 0 } else { raw >> 31 & 1 != 0 };
        match k {
            Kind::SNan => self.invalid(double),
            Kind::QNan => Some(if double { QNAN64 } else { QNAN32 as u64 }),
            // A zero (or a denormal under DN, which the manual's data_type_of zeroes) stays a signed zero.
            Kind::Zero => Some(if double { raw & (1 << 63) } else { raw & 0x8000_0000 }),
            Kind::Inf if !neg => Some(raw),
            Kind::Inf => self.invalid(double),
            Kind::Denorm if neg => self.invalid(double),
            Kind::Denorm => {
                self.fpscr |= CAUSE_E;
                None
            }
            Kind::Norm if neg => self.invalid(double),
            Kind::Norm => {
                let fmt = if double { Fmt::Double } else { Fmt::Single };
                let (r, f) = sf::sqrt(self.operand(raw, double), fmt, self.env());
                if f.inexact {
                    self.raise(I);
                }
                // FSQRT traps on the I enable only (its model has no overflow or underflow).
                if self.enabled(I) { None } else { Some(Self::to_raw(r, double)) }
            }
        }
    }

    /// The manual's `fipr` up to the final rounding check: the inner product of two single vectors.
    /// Returns None for a trap (V enabled), else the raw single result before `fipr_check`
    /// (special results carry a marker in the high half: see `fipr_check`).
    fn fipr(&mut self, a: [u32; 4], b: [u32; 4]) -> Option<u64> {
        let dn = self.dn();
        let ka: [Kind; 4] = std::array::from_fn(|i| kind32(a[i], dn));
        let kb: [Kind; 4] = std::array::from_fn(|i| kind32(b[i], dn));
        let inf_prod = |i: usize| ka[i] == Kind::Inf || kb[i] == Kind::Inf;
        let zero_prod = |i: usize| ka[i] == Kind::Zero || kb[i] == Kind::Zero;
        let neg = |i: usize| (a[i] ^ b[i]) >> 31 != 0;
        const SPECIAL: u64 = 1 << 32;
        if (0..4).any(|i| ka[i] == Kind::SNan || kb[i] == Kind::SNan || (inf_prod(i) && zero_prod(i))) {
            return self.invalid(false).map(|v| v | SPECIAL);
        }
        if (0..4).any(|i| ka[i] == Kind::QNan || kb[i] == Kind::QNan) {
            return Some(QNAN32 as u64 | SPECIAL);
        }
        let pinf = (0..4).any(|i| inf_prod(i) && !neg(i));
        let ninf = (0..4).any(|i| inf_prod(i) && neg(i));
        if pinf && ninf {
            return self.invalid(false).map(|v| v | SPECIAL);
        }
        if pinf || ninf {
            return Some(if pinf { 0x7F80_0000 } else { 0xFF80_0000 } | SPECIAL);
        }
        let mut mlt = [0f64; 4];
        for i in 0..4 {
            let x = |v: u32, k: Kind| if k == Kind::Zero { f32::from_bits(v & 0x8000_0000) } else { f32::from_bits(v) };
            let p = (x(a[i], ka[i]) as f64 * x(b[i], kb[i]) as f64).to_bits();
            // "the lower bits are discarded": keep the high word and the top 8 bits of the low word,
            // then set the next bit.
            mlt[i] = f64::from_bits((p & 0xFFFF_FFFF_FF00_0000) | 0x0080_0000);
        }
        let sum = (mlt[0] + (mlt[1] + mlt[2] + mlt[3])).to_bits() & 0xFFFF_FFFF_FF80_0000;
        let dst = f64::from_bits(sum) as f32;
        Some(dst.to_bits() as u64)
    }

    /// The end of the manual's `fipr`: set I, then check_single_exception (whose O/U/I enables trap).
    fn fipr_check(&mut self, v: u64) -> Option<u32> {
        if v >> 32 != 0 {
            return Some(v as u32);
        }
        self.raise(I);
        let mut v = v;
        let overflow = f32::from_bits(v as u32).is_infinite();
        if overflow && self.fpscr & FPSCR_RM == 1 {
            v = (v & 0x8000_0000) | 0x7F7F_FFFF; // RZ: the largest normal (check_single_exception)
        }
        let r = (f32::from_bits(v as u32) as f64).to_bits();
        let f = Flags { inexact: true, overflow, ..Flags::default() };
        self.finish(r, f, false, true, ENABLE_OUI).map(|x| x as u32)
    }

    /// FTRV XMTRX,FVn: four FIPRs of the back bank's rows, the enables masked; then a trap if any of
    /// V/O/U/I is enabled, else the four results (the manual's model).
    fn ftrv<B: Bus>(&mut self, bus: &mut B, vn: usize, pc: u32, slot_of: Option<u32>) {
        self.fpscr &= !CAUSE;
        let v: [u32; 4] = std::array::from_fn(|i| self.fr[vn + i]);
        if self.fpscr & ENABLE_VOUI == 0 {
            let rows: [[u32; 4]; 4] = std::array::from_fn(|i| std::array::from_fn(|j| self.xf[i + 4 * j]));
            if let (Some(r0), Some(r1), Some(r2), Some(r3)) =
                (fipr_fast(&v, &rows[0]), fipr_fast(&v, &rows[1]), fipr_fast(&v, &rows[2]), fipr_fast(&v, &rows[3]))
            {
                // What the model leaves: I raised by each row, nothing else.
                self.raise(I);
                self.fr[vn..vn + 4].copy_from_slice(&[r0, r1, r2, r3]);
                return;
            }
        }
        let saved = self.fpscr;
        self.fpscr &= !ENABLE_VOUI;
        let mut out = [0u32; 4];
        let mut acc = saved;
        for (i, o) in out.iter_mut().enumerate() {
            let row: [u32; 4] = std::array::from_fn(|j| self.xf[i + 4 * j]);
            self.fpscr &= !CAUSE;
            let r = self.fipr(v, row).and_then(|x| self.fipr_check(x));
            acc |= self.fpscr & (CAUSE | 0x7C);
            *o = r.unwrap_or(QNAN32);
        }
        self.fpscr = acc;
        if self.fpscr & ENABLE_VOUI != 0 {
            return self.fpu_trap(bus, pc, slot_of);
        }
        self.fr[vn..vn + 4].copy_from_slice(&out);
    }
}

/// FSCA's results (SH-4A software manual 10.3.19): the angle is FPUL's low 16 bits as a fraction of a
/// turn; sin and cos as singles. The manual bounds the hardware's error at 2^-21 and does not give
/// its bits: ours are the correctly rounded values (provisional, CLEAN-ROOM).
fn fsca(fpul: u32) -> (u32, u32) {
    let angle = (fpul & 0xFFFF) as f64 * std::f64::consts::TAU / 65536.0;
    ((angle.sin() as f32).to_bits(), (angle.cos() as f32).to_bits())
}

/// FSRRA's result for a positive normal (10.3.22): 1/sqrt(x) as a single; the same provisional note
/// as `fsca`.
fn fsrra(x: u32) -> u32 {
    ((1.0 / (f32::from_bits(x) as f64).sqrt()) as f32).to_bits()
}

#[cfg(test)]
thread_local! {
    /// Tests set this to run the model alone, to compare it with the fast paths.
    pub(super) static MODEL_ONLY: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// FIPR's fast path, exactly the manual's model where it applies: every operand a normal number or
/// a true zero (no denormal, infinity or NaN), and a normal result. Then the model's only effect
/// besides the result is raising I (`fipr_check`: no overflow, not tiny, not zero). None sends the
/// caller to the model. `fast_paths_match_the_model` checks the equality.
#[inline]
fn fipr_fast(a: &[u32; 4], b: &[u32; 4]) -> Option<u32> {
    #[cfg(test)]
    if MODEL_ONLY.with(|m| m.get()) {
        return None;
    }
    let plain = |x: u32| {
        let e = (x >> 23) & 0xFF;
        (e != 0 && e != 0xFF) || x & 0x7FFF_FFFF == 0
    };
    if !(a.iter().all(|&x| plain(x)) && b.iter().all(|&x| plain(x))) {
        return None;
    }
    let mlt: [f64; 4] = std::array::from_fn(|i| {
        let p = (f32::from_bits(a[i]) as f64 * f32::from_bits(b[i]) as f64).to_bits();
        f64::from_bits((p & 0xFFFF_FFFF_FF00_0000) | 0x0080_0000)
    });
    let sum = (mlt[0] + (mlt[1] + mlt[2] + mlt[3])).to_bits() & 0xFFFF_FFFF_FF80_0000;
    let dst = (f64::from_bits(sum) as f32).to_bits();
    let e = (dst >> 23) & 0xFF;
    (e != 0 && e != 0xFF).then_some(dst)
}

/// Whether a softfloat result's magnitude is below the format's smallest normal (zero included).
fn raw_is_tiny_or_zero(r: u64, double: bool) -> bool {
    let a = f64::from_bits(r).abs();
    if double { a < f64::MIN_POSITIVE } else { a < f32::MIN_POSITIVE as f64 }
}
