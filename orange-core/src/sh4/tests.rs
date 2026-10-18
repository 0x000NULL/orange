//! Instruction checks against the manual's descriptions (section 9). The homebrew cputest (M1) and
//! TestFloat cover the rest on the whole machine.

use super::*;

/// 64 KB of RAM at 8C000000h (any address is taken modulo its size), plus the CCN registers.
struct Ram {
    mem: Vec<u8>,
    expevt: u32,
    tra: u32,
}

impl Ram {
    fn new(code: &[u16]) -> Self {
        let mut mem = vec![0u8; 0x10000];
        for (i, w) in code.iter().enumerate() {
            mem[i * 2..i * 2 + 2].copy_from_slice(&w.to_le_bytes());
        }
        Ram { mem, expevt: 0, tra: 0 }
    }
    fn at(&self, a: u32) -> usize {
        (a & 0xFFFF) as usize
    }
}

impl Bus for Ram {
    fn read8(&mut self, a: u32) -> u8 {
        self.mem[self.at(a)]
    }
    fn read16(&mut self, a: u32) -> u16 {
        let i = self.at(a);
        u16::from_le_bytes([self.mem[i], self.mem[i + 1]])
    }
    fn read32(&mut self, a: u32) -> u32 {
        let i = self.at(a);
        u32::from_le_bytes(self.mem[i..i + 4].try_into().unwrap())
    }
    fn write8(&mut self, a: u32, v: u8) {
        let i = self.at(a);
        self.mem[i] = v;
    }
    fn write16(&mut self, a: u32, v: u16) {
        let i = self.at(a);
        self.mem[i..i + 2].copy_from_slice(&v.to_le_bytes());
    }
    fn write32(&mut self, a: u32, v: u32) {
        match a {
            EXPEVT => self.expevt = v,
            TRA => self.tra = v,
            _ => {
                let i = self.at(a);
                self.mem[i..i + 4].copy_from_slice(&v.to_le_bytes());
            }
        }
    }
}

fn cpu() -> Sh4 {
    let mut c = Sh4::new();
    c.pc = 0x8C00_0000;
    c.set_sr(SR_MD);
    c
}

fn run(code: &[u16], steps: usize, setup: impl FnOnce(&mut Sh4)) -> (Sh4, Ram) {
    let mut ram = Ram::new(code);
    let mut c = cpu();
    setup(&mut c);
    for _ in 0..steps {
        c.step(&mut ram);
    }
    (c, ram)
}

#[test]
fn mov_imm_sign_extends_and_add() {
    // MOV #-1,R1; ADD #3,R1
    let (c, _) = run(&[0xE1FF, 0x7103], 2, |_| {});
    assert_eq!(c.r[1], 2);
}

#[test]
fn addc_and_subc_carry() {
    // SETT; ADDC R2,R1
    let (c, _) = run(&[0x0018, 0x312E], 2, |c| {
        c.r[1] = 0xFFFF_FFFF;
        c.r[2] = 0;
    });
    assert_eq!((c.r[1], c.t()), (0, true));
    // CLRT; SUBC R2,R1 (0 - 1 borrows)
    let (c, _) = run(&[0x0008, 0x312A], 2, |c| {
        c.r[1] = 0;
        c.r[2] = 1;
    });
    assert_eq!((c.r[1], c.t()), (0xFFFF_FFFF, true));
}

#[test]
fn negc_matches_the_manuals_example() {
    // CLRT; NEGC R1,R1; NEGC R0,R0 (R0:R1 = 0:1 -> FFFFFFFF:FFFFFFFF, T = 1)
    let (c, _) = run(&[0x0008, 0x611A, 0x600A], 3, |c| {
        c.r[1] = 1;
        c.r[0] = 0;
    });
    assert_eq!((c.r[0], c.r[1], c.t()), (0xFFFF_FFFF, 0xFFFF_FFFF, true));
}

#[test]
fn div1_unsigned_16_by_16_example() {
    // The manual's example 1: R1 / R0 with the divisor in R0's upper half.
    // SHLL16 R0; DIV0U; 16 x DIV1 R0,R1; ROTCL R1; EXTU.W R1,R1
    let mut code = vec![0x4028, 0x0019];
    code.extend(std::iter::repeat_n(0x3104, 16));
    code.extend([0x4124, 0x611D]);
    let (c, _) = run(&code, code.len(), |c| {
        c.r[0] = 7;
        c.r[1] = 1000;
    });
    assert_eq!(c.r[1], 1000 / 7);
}

#[test]
fn shad_and_shld() {
    // SHAD R2,R1 with R2 = -4; SHLD R4,R3 with R4 = -4
    let (c, _) = run(&[0x412C, 0x434D], 2, |c| {
        c.r[1] = 0x8000_0000;
        c.r[2] = (-4i32) as u32;
        c.r[3] = 0x8000_0000;
        c.r[4] = (-4i32) as u32;
    });
    assert_eq!(c.r[1], 0xF800_0000);
    assert_eq!(c.r[3], 0x0800_0000);
}

#[test]
fn bra_runs_its_slot() {
    // BRA +2 (to 8C000008h); ADD #1,R1 (slot); ADD #10,R1 (skipped); ADD #10,R1; ADD #100,R1
    let (c, _) = run(&[0xA002, 0x7101, 0x710A, 0x710A, 0x7164], 2, |_| {});
    assert_eq!(c.r[1], 101);
    assert_eq!(c.pc, 0x8C00_000A);
}

#[test]
fn bsr_and_rts() {
    // 0: BSR +2 -> 8; 2: NOP (slot); 4: ADD #1,R2; 6: NOP; 8: RTS; A: ADD #5,R1 (slot)
    let (c, _) = run(&[0xB002, 0x0009, 0x7201, 0x0009, 0x000B, 0x7105], 3, |_| {});
    assert_eq!(c.pr, 0x8C00_0004);
    assert_eq!(c.r[1], 5);
    assert_eq!(c.r[2], 1);
}

#[test]
fn bfs_runs_its_slot_when_not_taken() {
    // SETT; BF/S +4; ADD #1,R1 (slot); ADD #2,R1
    let (c, _) = run(&[0x0018, 0x8F04, 0x7101, 0x7102], 3, |_| {});
    assert_eq!(c.r[1], 3);
}

#[test]
fn mov_l_pc_relative_aligns() {
    // 0: NOP; 2: MOV.L @(1,PC),R3 -> (2 & ~3) + 4 + 4 = 8
    let mut code = vec![0x0009, 0xD301, 0x0009, 0x0009];
    code.extend([0x5678, 0x1234]);
    let (c, _) = run(&code, 2, |_| {});
    assert_eq!(c.r[3], 0x1234_5678);
}

#[test]
fn pc_relative_load_in_a_slot_is_slot_illegal() {
    // BRA +0; MOV.L @(0,PC),R1 in the slot
    let (c, ram) = run(&[0xA000, 0xD100], 1, |c| c.vbr = 0x8C00_1000);
    assert_eq!(ram.expevt, 0x1A0);
    assert_eq!(c.spc, 0x8C00_0000);
    assert_eq!(c.pc, 0x8C00_1100);
}

#[test]
fn trapa_enters_vbr_plus_100() {
    let (c, ram) = run(&[0xC312], 1, |c| c.vbr = 0x8C00_2000);
    assert_eq!((ram.tra, ram.expevt), (0x48, 0x160));
    assert_eq!(c.spc, 0x8C00_0002);
    assert_eq!(c.pc, 0x8C00_2100);
    assert!(c.sr & SR_BL != 0 && c.sr & SR_RB != 0);
}

#[test]
fn banks_switch_with_sr_rb() {
    let mut c = cpu();
    c.r[0] = 1;
    c.rbank[0] = 2;
    c.set_sr(SR_MD | SR_RB);
    assert_eq!((c.r[0], c.rbank[0]), (2, 1));
    c.set_sr(SR_MD);
    assert_eq!((c.r[0], c.rbank[0]), (1, 2));
}

#[test]
fn rte_slot_sees_the_restored_sr() {
    // RTE; STC SR,R1 (slot). SSR has T set.
    let (c, _) = run(&[0x002B, 0x0102], 1, |c| {
        c.ssr = SR_MD | SR_T;
        c.spc = 0x8C00_0100;
    });
    assert_eq!(c.r[1], SR_MD | SR_T);
    assert_eq!(c.pc, 0x8C00_0100);
}

#[test]
fn mac_w_saturates_with_s() {
    // SETS; MAC.W @R1+,@R2+ with MACL near the top
    let mut code = vec![0x0058, 0x412F, 0, 0];
    code.extend([0x7FFF, 0x7FFF]);
    let (c, _) = run(&code, 2, |c| {
        c.r[1] = 0x8C00_0008;
        c.r[2] = 0x8C00_000A;
        c.macl = 0x7FFF_0000;
    });
    assert_eq!(c.macl, 0x7FFF_FFFF);
}

#[test]
fn mac_l_without_s_is_64_bit() {
    let mut code = vec![0x010F, 0, 0, 0];
    code.extend([0xFFFF, 0xFFFF, 3, 0]); // -1 and 3
    let (c, _) = run(&code, 1, |c| {
        c.r[0] = 0x8C00_0008;
        c.r[1] = 0x8C00_000C;
        c.mach = 0;
        c.macl = 1;
    });
    assert_eq!((c.mach, c.macl), (0xFFFF_FFFF, 0xFFFF_FFFE));
}

#[test]
fn unimplemented_fpu_op_is_counted() {
    let (c, ram) = run(&[0xF12C], 1, |c| c.vbr = 0x8C00_3000); // FMOV
    assert_eq!(c.unimplemented, 1);
    assert_eq!(ram.expevt, 0x180);
}

#[test]
fn hle_trap_is_reported() {
    let (c, _) = run(&[HLE_TRAP], 1, |_| {});
    assert_eq!(c.hle, Some(0x8C00_0000));
    assert_eq!(c.unimplemented, 0);
}
