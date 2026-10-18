//! The SH-4 FPU against Berkeley TestFloat 3e (BSD-3-Clause; scripts/fetch-tests.sh writes the
//! vectors into ORANGE_TESTS_DIR/testfloat/vectors). Every case runs through the real instruction
//! (FADD, FSUB, FMUL, FDIV, FSQRT, FMAC, FCNVDS, FCNVSD, FLOAT, FTRC, FCMP) with FPSCR's rounding
//! mode set (RN or RZ, DN = 0, no enables) and its cause field read back as TestFloat's flags.
//! Documented exclusions (docs/COMPAT.md, "FPU vs TestFloat"):
//! - cases with a NaN operand: the SH-4's NaN encoding is the inverse of TestFloat's (fraction MSB 1
//!   is signaling), and a qNaN operand gives the default qNaN; our unit tests cover NaNs;
//! - cases with a denormal operand where the instruction raises the FPU error (E) with DN = 0, which
//!   always traps (FADD/FSUB/FMUL/FDIV/FSQRT/FMAC/FCNVDS/FCNVSD);
//! - NaN results are compared as NaN only; FTRC's invalid cases on their flags only (the SH-4's
//!   saturated values are its own: 7FFFFFFFh / 80000000h);
//! - the SH-4 does not flag underflow when a tiny result rounds up to the smallest normal (only
//!   inexact): manual 6.7.1, "Notice about FPU Instructions Issues". Those cases must give the
//!   smallest normal with I set and U clear; they are counted, not failed.
//!
//! Missing vectors skip, or fail under ORANGE_TESTS_REQUIRED=1 (CI).

use orange_core::sh4::{Bus, FPSCR_PR, SR_MD, Sh4};
use std::path::Path;

struct Ram(Vec<u8>);

impl Bus for Ram {
    fn read8(&mut self, a: u32) -> u8 {
        self.0[(a & 0xFFF) as usize]
    }
    fn read16(&mut self, a: u32) -> u16 {
        let i = (a & 0xFFF) as usize;
        u16::from_le_bytes([self.0[i], self.0[i + 1]])
    }
    fn read32(&mut self, a: u32) -> u32 {
        let i = (a & 0xFFF) as usize;
        u32::from_le_bytes(self.0[i..i + 4].try_into().unwrap())
    }
    fn write8(&mut self, a: u32, v: u8) {
        self.0[(a & 0xFFF) as usize] = v;
    }
    fn write16(&mut self, a: u32, v: u16) {
        let i = (a & 0xFFF) as usize;
        self.0[i..i + 2].copy_from_slice(&v.to_le_bytes());
    }
    fn write32(&mut self, a: u32, v: u32) {
        let i = (a & 0xFFF) as usize;
        self.0[i..i + 4].copy_from_slice(&v.to_le_bytes());
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Fmt {
    F32,
    F64,
    I32,
}

#[derive(Clone, Copy)]
struct Op {
    file: &'static str,
    opcode: u16,
    args: &'static [Fmt],
    result: Fmt,
    /// Run with FPSCR.PR = 1.
    pr: bool,
    /// The instruction raises the FPU error for a denormal operand.
    e_on_denormal: bool,
    /// A compare: the result is T.
    compare: bool,
}

const F32: Fmt = Fmt::F32;
const F64: Fmt = Fmt::F64;
const I32: Fmt = Fmt::I32;

// Operands go to FR2/DR2 (first) and FR4/DR4 (second): the opcodes below name FRn = 2, FRm = 4.
// f32_mulAdd(a, b, c) = a * b + c runs as FMAC FR0,FR4,FR2 with FR0 = a, FR4 = b, FR2 = c.
// f32_lt(a, b) runs as FCMP/GT FR4,FR2 (FR2 > FR4) with FR2 = b, FR4 = a.
const OPS: &[Op] = &[
    Op { file: "f32_add", opcode: 0xF240, args: &[F32, F32], result: F32, pr: false, e_on_denormal: true, compare: false },
    Op { file: "f32_sub", opcode: 0xF241, args: &[F32, F32], result: F32, pr: false, e_on_denormal: true, compare: false },
    Op { file: "f32_mul", opcode: 0xF242, args: &[F32, F32], result: F32, pr: false, e_on_denormal: true, compare: false },
    Op { file: "f32_div", opcode: 0xF243, args: &[F32, F32], result: F32, pr: false, e_on_denormal: true, compare: false },
    Op { file: "f32_sqrt", opcode: 0xF26D, args: &[F32], result: F32, pr: false, e_on_denormal: true, compare: false },
    Op { file: "f32_mulAdd", opcode: 0xF24E, args: &[F32, F32, F32], result: F32, pr: false, e_on_denormal: true, compare: false },
    Op { file: "f64_add", opcode: 0xF240, args: &[F64, F64], result: F64, pr: true, e_on_denormal: true, compare: false },
    Op { file: "f64_sub", opcode: 0xF241, args: &[F64, F64], result: F64, pr: true, e_on_denormal: true, compare: false },
    Op { file: "f64_mul", opcode: 0xF242, args: &[F64, F64], result: F64, pr: true, e_on_denormal: true, compare: false },
    Op { file: "f64_div", opcode: 0xF243, args: &[F64, F64], result: F64, pr: true, e_on_denormal: true, compare: false },
    Op { file: "f64_sqrt", opcode: 0xF26D, args: &[F64], result: F64, pr: true, e_on_denormal: true, compare: false },
    Op { file: "f64_to_f32", opcode: 0xF2BD, args: &[F64], result: F32, pr: true, e_on_denormal: true, compare: false },
    Op { file: "f32_to_f64", opcode: 0xF2AD, args: &[F32], result: F64, pr: true, e_on_denormal: true, compare: false },
    Op { file: "i32_to_f32", opcode: 0xF22D, args: &[I32], result: F32, pr: false, e_on_denormal: false, compare: false },
    Op { file: "i32_to_f64", opcode: 0xF22D, args: &[I32], result: F64, pr: true, e_on_denormal: false, compare: false },
    Op { file: "f32_to_i32", opcode: 0xF23D, args: &[F32], result: I32, pr: false, e_on_denormal: false, compare: false },
    Op { file: "f64_to_i32", opcode: 0xF23D, args: &[F64], result: I32, pr: true, e_on_denormal: false, compare: false },
    Op { file: "f32_eq", opcode: 0xF244, args: &[F32, F32], result: I32, pr: false, e_on_denormal: false, compare: true },
    Op { file: "f32_lt", opcode: 0xF245, args: &[F32, F32], result: I32, pr: false, e_on_denormal: false, compare: true },
    Op { file: "f64_eq", opcode: 0xF244, args: &[F64, F64], result: I32, pr: true, e_on_denormal: false, compare: true },
    Op { file: "f64_lt", opcode: 0xF245, args: &[F64, F64], result: I32, pr: true, e_on_denormal: false, compare: true },
];

fn nan(v: u64, f: Fmt) -> bool {
    match f {
        F32 => f32::from_bits(v as u32).is_nan(),
        F64 => f64::from_bits(v).is_nan(),
        I32 => false,
    }
}

fn denormal(v: u64, f: Fmt) -> bool {
    match f {
        F32 => (v as u32) & 0x7F80_0000 == 0 && (v as u32) & 0x007F_FFFF != 0,
        F64 => v & 0x7FF0_0000_0000_0000 == 0 && v & 0x000F_FFFF_FFFF_FFFF != 0,
        I32 => false,
    }
}

/// Places an operand in register slot `slot` (0: FR2/DR2, 1: FR4/DR4, 2: FR0 for FMAC's a), or in
/// FPUL for the conversions that read it.
fn place(cpu: &mut Sh4, op: &Op, slot: usize, v: u64) {
    let fpul_source = matches!(op.file, "f32_to_f64" | "i32_to_f32" | "i32_to_f64");
    if fpul_source {
        cpu.fpul = v as u32;
        return;
    }
    let reg = [2usize, 4, 0][slot];
    match op.args[slot] {
        F64 => {
            cpu.fr[reg] = (v >> 32) as u32;
            cpu.fr[reg + 1] = v as u32;
        }
        _ => cpu.fr[reg] = v as u32,
    }
}

fn run_file(dir: &Path, op: &Op, mode: Option<&str>) -> (usize, usize, Vec<String>, usize) {
    let name = match mode {
        Some(m) => format!("{}-{m}.txt", op.file),
        None => format!("{}.txt", op.file),
    };
    let text = std::fs::read_to_string(dir.join(&name)).unwrap_or_else(|e| panic!("{name}: {e}"));
    let rm = if mode == Some("minMag") { 1 } else { 0 };
    let mut ram = Ram(vec![0; 0x1000]);
    ram.write16(0x100, op.opcode);
    let (mut ran, mut skipped, mut fails, mut documented) = (0, 0, Vec::new(), 0);
    for line in text.lines() {
        let w: Vec<&str> = line.split_whitespace().collect();
        let n = op.args.len();
        let args: Vec<u64> = w[..n].iter().map(|s| u64::from_str_radix(s, 16).unwrap()).collect();
        let want = u64::from_str_radix(w[n], 16).unwrap();
        let want_flags = u32::from_str_radix(w[n + 1], 16).unwrap();
        if args.iter().zip(op.args).any(|(&v, &f)| nan(v, f) || (op.e_on_denormal && denormal(v, f))) {
            skipped += 1;
            continue;
        }
        let mut cpu = Sh4::new();
        cpu.set_sr(SR_MD);
        cpu.set_fpscr(rm | if op.pr { FPSCR_PR } else { 0 });
        cpu.pc = 0x8C00_0100;
        match (op.file, n) {
            ("f32_mulAdd", _) => {
                place(&mut cpu, op, 2, args[0]);
                place(&mut cpu, op, 1, args[1]);
                place(&mut cpu, op, 0, args[2]);
            }
            (f, 2) if f.ends_with("_lt") => {
                place(&mut cpu, op, 0, args[1]);
                place(&mut cpu, op, 1, args[0]);
            }
            (_, 2) => {
                place(&mut cpu, op, 0, args[0]);
                place(&mut cpu, op, 1, args[1]);
            }
            _ => place(&mut cpu, op, 0, args[0]),
        }
        cpu.step(&mut ram);
        ran += 1;
        if cpu.pc != 0x8C00_0102 {
            fails.push(format!("{name}: {line}: trapped (FPSCR {:08X})", cpu.fpscr));
            continue;
        }
        let got = if op.compare {
            (cpu.sr & 1) as u64
        } else if op.result == I32 || op.file == "f64_to_f32" {
            cpu.fpul as u64
        } else if op.result == F64 {
            ((cpu.fr[2] as u64) << 32) | cpu.fr[3] as u64
        } else {
            cpu.fr[2] as u64
        };
        let flags = (cpu.fpscr >> 12) & 0x1F;
        let value_ok = if op.result == I32 && want_flags & 0x10 != 0 && !op.compare {
            true
        } else if nan(want, op.result) {
            nan(got, op.result)
        } else {
            got == want
        };
        let min_normal = match op.result {
            F64 => got & 0x7FFF_FFFF_FFFF_FFFF == 0x0010_0000_0000_0000,
            _ => got & 0x7FFF_FFFF == 0x0080_0000,
        };
        if value_ok && min_normal && want_flags & 2 != 0 && flags == want_flags & !2 {
            documented += 1;
            continue;
        }
        if !value_ok || flags != want_flags {
            fails.push(format!("{name}: {line}: got {got:X} flags {flags:02X}"));
        }
    }
    (ran, skipped, fails, documented)
}

#[test]
fn fpu_against_testfloat() {
    let Some(dir) = orange_test::env_dir("ORANGE_TESTS_DIR") else {
        eprintln!("ORANGE_TESTS_DIR unset: skipped");
        return;
    };
    let dir = dir.join("testfloat/vectors");
    let mut all_fails = Vec::new();
    let (mut total, mut total_skipped, mut total_documented) = (0, 0, 0);
    for op in OPS {
        let modes: &[Option<&str>] = match op.file {
            "f32_to_i32" | "f64_to_i32" => &[Some("minMag")],
            "f32_to_f64" | "i32_to_f64" | "f32_eq" | "f32_lt" | "f64_eq" | "f64_lt" => &[None],
            _ => &[Some("near_even"), Some("minMag")],
        };
        for &mode in modes {
            let (ran, skipped, fails, documented) = run_file(&dir, op, mode);
            eprintln!("{} {:?}: {ran} run, {skipped} skipped, {documented} manual 6.7.1, {} failed", op.file, mode, fails.len());
            total_documented += documented;
            total += ran;
            total_skipped += skipped;
            all_fails.extend(fails);
        }
    }
    eprintln!("total: {total} run, {total_skipped} skipped, {total_documented} manual 6.7.1, {} failed", all_fails.len());
    for f in all_fails.iter().take(40) {
        eprintln!("{f}");
    }
    assert!(all_fails.is_empty(), "{} TestFloat cases failed", all_fails.len());
}
