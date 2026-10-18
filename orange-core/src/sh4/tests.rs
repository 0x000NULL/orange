//! Instruction checks against the manual's descriptions (section 9). The homebrew cputest (M1) and
//! TestFloat cover the rest on the whole machine.

use super::*;

/// 64 KB of RAM at 8C000000h (any address is taken modulo its size).
struct Ram {
    mem: Vec<u8>,
}

impl Ram {
    fn new(code: &[u16]) -> Self {
        let mut mem = vec![0u8; 0x10000];
        for (i, w) in code.iter().enumerate() {
            mem[i * 2..i * 2 + 2].copy_from_slice(&w.to_le_bytes());
        }
        Ram { mem }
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
        let i = self.at(a);
        self.mem[i..i + 4].copy_from_slice(&v.to_le_bytes());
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
    let (c, _) = run(&[0xA000, 0xD100], 1, |c| c.vbr = 0x8C00_1000);
    assert_eq!(c.ccn.expevt, 0x1A0);
    assert_eq!(c.spc, 0x8C00_0000);
    assert_eq!(c.pc, 0x8C00_1100);
}

#[test]
fn trapa_enters_vbr_plus_100() {
    let (c, _) = run(&[0xC312], 1, |c| c.vbr = 0x8C00_2000);
    assert_eq!((c.ccn.tra, c.ccn.expevt), (0x48, 0x160));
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
    let (c, _) = run(&[0xF7FD], 1, |c| c.vbr = 0x8C00_3000); // FxFD with 0111: no instruction
    assert_eq!(c.unimplemented, 1);
    assert_eq!(c.ccn.expevt, 0x180);
}

#[test]
fn hle_trap_is_reported() {
    let (c, _) = run(&[HLE_TRAP], 1, |_| {});
    assert_eq!(c.hle, Some(0x8C00_0000));
    assert_eq!(c.unimplemented, 0);
}

// --- FPU (section 6 and section 9's models) ---

fn fpu_run(code: &[u16], steps: usize, setup: impl FnOnce(&mut Sh4)) -> (Sh4, Ram) {
    run(code, steps, |c| {
        c.vbr = 0x8C00_4000;
        setup(c)
    })
}

#[test]
fn snan_is_fraction_msb_set_and_gives_the_default_qnan() {
    // FADD FR1,FR2: FR1 = 7FC00000 (signaling on the SH-4) -> V, FR2 = 7FBFFFFF
    let (c, _) = fpu_run(&[0xF210], 1, |c| {
        c.fr[1] = 0x7FC0_0000;
        c.fr[2] = 0x3F80_0000;
    });
    assert_eq!(c.fr[2], 0x7FBF_FFFF);
    assert!(c.fpscr & (1 << 16) != 0, "cause V");
    // A qNaN (7F800001) gives the default qNaN with no exception
    let (c, _) = fpu_run(&[0xF210], 1, |c| {
        c.fr[1] = 0x7F80_0001;
        c.fr[2] = 0x3F80_0000;
    });
    assert_eq!(c.fr[2], 0x7FBF_FFFF);
    assert_eq!(c.fpscr & (0x3F << 12), 0);
}

#[test]
fn denormal_with_dn_0_is_an_fpu_error_trap() {
    let (c, _) = fpu_run(&[0xF210], 1, |c| {
        c.set_fpscr(0); // DN = 0
        c.fr[1] = 0x0000_0001;
        c.fr[2] = 0x3F80_0000;
    });
    assert_eq!(c.ccn.expevt, 0x120);
    assert!(c.fpscr & (1 << 17) != 0, "cause E");
    assert_eq!(c.fr[2], 0x3F80_0000, "destination unchanged");
    assert_eq!(c.pc, 0x8C00_4100);
}

#[test]
fn denormal_with_dn_1_is_zero() {
    // FPSCR's reset value has DN = 1: 1.0 + denormal = 1.0 exactly
    let (c, _) = fpu_run(&[0xF210], 1, |c| {
        c.fr[1] = 0x0000_0001;
        c.fr[2] = 0x3F80_0000;
    });
    assert_eq!(c.fr[2], 0x3F80_0000);
    assert_eq!(c.fpscr & (0x3F << 12), 0);
}

#[test]
fn an_oui_enable_traps_even_when_exact() {
    // FADD 1 + 1 with EN.I set: traps, FR2 unchanged (the note on FADD)
    let (c, _) = fpu_run(&[0xF210], 1, |c| {
        c.set_fpscr(FPSCR_RESET | (1 << 7));
        c.fr[1] = 0x3F80_0000;
        c.fr[2] = 0x3F80_0000;
    });
    assert_eq!(c.ccn.expevt, 0x120);
    assert_eq!(c.fr[2], 0x3F80_0000);
}

#[test]
fn round_to_zero_and_overflow_to_max() {
    // FMUL FR1,FR2: 3e38 * 10 with RZ -> 7F7FFFFF, O and I
    let (c, _) = fpu_run(&[0xF212], 1, |c| {
        c.set_fpscr(FPSCR_RESET | 1);
        c.fr[1] = 10.0f32.to_bits();
        c.fr[2] = 3.0e38f32.to_bits();
    });
    assert_eq!(c.fr[2], 0x7F7F_FFFF);
    assert_eq!((c.fpscr >> 12) & 0x1F, 0b00101);
}

#[test]
fn frchg_swaps_banks_and_fschg_moves_pairs_high_word_first() {
    // FRCHG; then FR0 is the old XF0
    let (c, _) = fpu_run(&[0xFBFD], 1, |c| {
        c.fr[0] = 1;
        c.xf[0] = 2;
    });
    assert_eq!((c.fr[0], c.xf[0], c.fpscr & FPSCR_FR != 0), (2, 1, true));
    // FSCHG; FMOV DR2,@R1 -> FR2 at the lower address, FR3 above
    let (_, mut ram) = fpu_run(&[0xF3FD, 0xF12A], 2, |c| {
        c.r[1] = 0x8C00_0800;
        c.fr[2] = 0x1111_1111;
        c.fr[3] = 0x2222_2222;
    });
    assert_eq!((ram.read32(0x8C00_0800), ram.read32(0x8C00_0804)), (0x1111_1111, 0x2222_2222));
}

#[test]
fn fipr_and_ftrv() {
    // FIPR FV0,FV4 (1111 0100 1110 1101... n = FV4, m = FV0): (1,2,3,4).(5,6,7,8) = 70 -> FR7
    let (c, _) = fpu_run(&[0xF4ED], 1, |c| {
        for i in 0..4 {
            c.fr[i] = (i as f32 + 1.0).to_bits();
            c.fr[4 + i] = (i as f32 + 5.0).to_bits();
        }
    });
    assert_eq!(f32::from_bits(c.fr[7]), 70.0);
    assert!(c.fpscr & (1 << 12) != 0, "FIPR always sets I");
    // FTRV XMTRX,FV0 with XMTRX = 2 * identity: FV0 doubles
    let (c, _) = fpu_run(&[0xF1FD], 1, |c| {
        for i in 0..4 {
            c.fr[i] = (i as f32 + 1.0).to_bits();
            c.xf[i * 5] = 2.0f32.to_bits();
        }
    });
    let v: Vec<f32> = (0..4).map(|i| f32::from_bits(c.fr[i])).collect();
    assert_eq!(v, [2.0, 4.0, 6.0, 8.0]);
}

#[test]
fn fd_raises_fpu_disable() {
    let (c, _) = fpu_run(&[0xF210], 1, |c| c.set_sr(SR_MD | SR_FD));
    assert_eq!(c.ccn.expevt, 0x800);
    assert_eq!(c.pc, 0x8C00_4100);
    // in a delay slot: 820h with SPC at the branch
    let (c, _) = fpu_run(&[0xA000, 0xF210], 1, |c| c.set_sr(SR_MD | SR_FD));
    assert_eq!((c.ccn.expevt, c.spc), (0x820, 0x8C00_0000));
}

#[test]
fn ftrc_saturates_and_nan_is_negative() {
    // FTRC FR1,FPUL
    let (c, _) = fpu_run(&[0xF13D], 1, |c| c.fr[1] = 3.0e9f32.to_bits());
    assert_eq!(c.fpul, 0x7FFF_FFFF);
    let (c, _) = fpu_run(&[0xF13D], 1, |c| c.fr[1] = 0x7FC0_0000);
    assert_eq!(c.fpul, 0x8000_0000);
    let (c, _) = fpu_run(&[0xF13D], 1, |c| c.fr[1] = (-2.75f32).to_bits());
    assert_eq!(c.fpul as i32, -2);
}

// --- MMU, store queues, OC RAM, interrupts (SH7750 hardware manual sections 3, 4, 19) ---

/// MOV.L @R1,R2 with the MMU on and one 4 KB page: VA 00401000h -> PA 0C002000h.
fn mapped(setup: impl FnOnce(&mut Sh4)) -> (Sh4, Ram) {
    run(&[0x6212], 1, |c| {
        c.vbr = 0x8C00_5000;
        c.ccn.mmucr = 1; // AT
        c.ccn.pteh = 0x0040_1000 | 7; // ASID 7
        c.ccn.ptel = 0x0C00_2000 | (1 << 8) | (1 << 4) | (3 << 5) | (1 << 2); // V, 4 KB, PR=11, D
        c.ldtlb();
        c.r[1] = 0x0040_1234;
        setup(c)
    })
}

#[test]
fn mmu_translates_through_the_utlb() {
    let (c, _) = mapped(|_| {});
    // Ram is 64 KB and takes PA 0C003234h modulo its size: 3234h, which holds 0 here; check the
    // path by mapping onto our code instead.
    assert_eq!(c.ccn.expevt, 0);
    let (c, _) = run(&[0x6212, 0x0009], 1, |c| {
        c.ccn.mmucr = 1;
        c.ccn.pteh = 0x0040_0000;
        c.ccn.ptel = 0x0C00_0000 | (1 << 8) | (1 << 4) | (3 << 5) | (1 << 2);
        c.ldtlb();
        c.r[1] = 0x0040_0000; // -> PA 0C000000h: our code, 6212h then 0009h
    });
    assert_eq!(c.r[2], 0x0009_6212);
}

#[test]
fn a_tlb_miss_goes_to_vbr_plus_400() {
    let (c, _) = mapped(|c| c.r[1] = 0x0050_0000);
    assert_eq!(c.ccn.expevt, 0x040);
    assert_eq!(c.pc, 0x8C00_5400);
    assert_eq!(c.ccn.tea, 0x0050_0000);
    assert_eq!(c.ccn.pteh, 0x0050_0000 | 7);
}

#[test]
fn asid_mismatch_misses_and_shared_pages_hit() {
    let (c, _) = mapped(|c| c.ccn.pteh = (c.ccn.pteh & !0xFF) | 8);
    assert_eq!(c.ccn.expevt, 0x040);
    let (c, _) = mapped(|c| {
        c.ccn.utlb[0].sh = true;
        c.ccn.pteh = (c.ccn.pteh & !0xFF) | 8;
    });
    assert_eq!(c.ccn.expevt, 0);
}

#[test]
fn protection_and_initial_page_write() {
    // MOV.L R2,@R1 to a read-only page (PR = 00, privileged): 0C0h
    let (c, _) = run(&[0x2122], 1, |c| {
        c.vbr = 0x8C00_5000;
        c.ccn.mmucr = 1;
        c.ccn.pteh = 0x0040_0000;
        c.ccn.ptel = 0x0C00_2000 | (1 << 8) | (1 << 4) | (1 << 2);
        c.ldtlb();
        c.r[1] = 0x0040_0010;
    });
    assert_eq!(c.ccn.expevt, 0x0C0);
    // a writable page with D = 0: initial page write 080h
    let (c, _) = run(&[0x2122], 1, |c| {
        c.vbr = 0x8C00_5000;
        c.ccn.mmucr = 1;
        c.ccn.pteh = 0x0040_0000;
        c.ccn.ptel = 0x0C00_2000 | (1 << 8) | (1 << 4) | (1 << 5);
        c.ldtlb();
        c.r[1] = 0x0040_0010;
    });
    assert_eq!(c.ccn.expevt, 0x080);
}

#[test]
fn unaligned_and_user_mode_address_errors() {
    // MOV.L @R1,R2 at an odd address: 0E0h; nothing written
    let (c, _) = run(&[0x6212], 1, |c| {
        c.r[1] = 0x8C00_0101;
        c.r[2] = 0x55;
    });
    // the exception switched to bank 1: the program's R0-R7 are in rbank now
    assert_eq!((c.ccn.expevt, c.rbank[2]), (0x0E0, 0x55));
    assert_eq!(c.ccn.tea, 0x8C00_0101);
}

#[test]
fn a_faulting_post_increment_changes_nothing() {
    // MOV.L @R1+,R2 with R1 unaligned: R1 and R2 unchanged
    let (c, _) = run(&[0x6216], 1, |c| {
        c.r[1] = 0x8C00_0102;
        c.r[2] = 0x55;
    });
    assert_eq!((c.rbank[1], c.rbank[2]), (0x8C00_0102, 0x55));
}

#[test]
fn store_queue_burst_lands_where_qacr_says() {
    // MOV.L R2,@R1 (SQ0 word 1), then PREF @R1: 32 bytes to (QACR0[4:2] << 26) | addr[25:5]
    let (_, mut ram) = run(&[0x2122, 0x0183], 2, |c| {
        c.ccn.qacr[0] = 3 << 2; // area 3: 0C000000h
        c.r[1] = 0xE000_0804; // SQ0, longword 1; external bits [25:5] = 800h
        c.r[2] = 0xCAFE_F00D;
    });
    assert_eq!(ram.read32(0x0C00_0804), 0xCAFE_F00D);
}

#[test]
fn oc_ram_mode_maps_7c000000() {
    // CCR = OCE | ORA; MOV.L R2,@R1 at 7C001000h, then MOV.L @R3,R4 from 7C005000h (the same RAM
    // area 1 slot, 8 KB later)
    let (c, _) = run(&[0x2122, 0x6432], 2, |c| {
        c.ccn.ccr = 1 | (1 << 5);
        c.r[1] = 0x7C00_1000;
        c.r[2] = 0x1234_5678;
        c.r[3] = 0x7C00_5000;
    });
    assert_eq!(c.r[4], 0x1234_5678);
}

#[test]
fn interrupts_enter_vbr_plus_600_with_the_next_pc() {
    let mut c = cpu();
    c.vbr = 0x8C00_6000;
    c.set_sr(SR_MD); // IMASK 0, BL 0
    c.pc = 0x8C00_0010;
    assert!(c.accepts(5));
    c.interrupt(0x400);
    assert_eq!((c.spc, c.pc, c.ccn.intevt), (0x8C00_0010, 0x8C00_6600, 0x400));
    assert!(!c.accepts(15), "BL masks everything");
    let mut c = cpu();
    c.set_sr(SR_MD | (6 << 4));
    assert!(!c.accepts(6) && c.accepts(7));
}

#[test]
fn ldtlb_uses_urc_and_ti_invalidates() {
    let mut c = cpu();
    c.ccn.mmucr = 5 << 10; // URC = 5
    c.ccn.pteh = 0x0100_0000;
    c.ccn.ptel = 1 << 8;
    c.ldtlb();
    assert!(c.ccn.utlb[5].v && c.ccn.utlb[5].vpn == 0x0100_0000);
}

#[test]
fn fast_paths_match_the_model() {
    // FIPR FV0,FV4 and FTRV XMTRX,FV0 over random operand mixes: the fast paths on and off must
    // leave the same registers, FPSCR and exception state.
    let mut seed = 0x9E37_79B9_7F4A_7C15u64;
    let mut rnd = move || {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        seed
    };
    let value = |r: u64| -> u32 {
        let sign = ((r >> 40) as u32 & 1) << 31;
        let frac = (r >> 8) as u32 & 0x7F_FFFF;
        sign | match r % 16 {
            0 => 0,
            1 => frac.max(1),                                     // denormal
            2 => 0x7F80_0000,                                     // infinity
            3 => 0x7F80_0000 | frac.max(1),                       // NaN (either kind)
            4..=6 => (((r >> 32) as u32 % 254 + 1) << 23) | frac, // any normal exponent
            _ => ((((r >> 32) as u32 % 40) + 107) << 23) | frac,  // ordinary magnitudes
        }
    };
    for case in 0..200_000u32 {
        let fr: [u32; 16] = std::array::from_fn(|_| value(rnd()));
        let xf: [u32; 16] = std::array::from_fn(|_| value(rnd()));
        let r = rnd();
        let mut fpscr = 0x0004_0001 & if r & 1 != 0 { !0 } else { !fpu::FPSCR_DN };
        fpscr = (fpscr & !3) | ((r >> 1) as u32 & 1);
        if r % 8 == 0 {
            fpscr |= (r >> 8) as u32 & 0xF80; // some enables
        }
        let op = if case % 2 == 0 { 0xF4ED } else { 0xF1FD };
        let mut outs = Vec::new();
        for model_only in [true, false] {
            fpu::MODEL_ONLY.with(|m| m.set(model_only));
            let mut ram = Ram::new(&[]);
            let mut c = cpu();
            c.fr = fr;
            c.xf = xf;
            c.fpscr = fpscr;
            c.next_pc = c.pc.wrapping_add(2);
            let pc = c.pc;
            let _ = c.exec(&mut ram, op, pc, None);
            outs.push((c.fr, c.fpscr, c.next_pc, c.ccn.expevt));
        }
        fpu::MODEL_ONLY.with(|m| m.set(false));
        assert_eq!(outs[0], outs[1], "case {case}: op {op:04X} fr {fr:08X?} xf {xf:08X?} fpscr {fpscr:08X}");
    }
}

/// Runs one FPU instruction with the given FPSCR, FR registers and FPUL; returns the CPU.
fn fpu_op(op: u16, fpscr: u32, setup: impl FnOnce(&mut Sh4)) -> Sh4 {
    let mut ram = Ram::new(&[]);
    let mut c = cpu();
    c.fpscr = fpscr;
    setup(&mut c);
    c.next_pc = c.pc.wrapping_add(2);
    let pc = c.pc;
    let _ = c.exec(&mut ram, op, pc, None);
    c
}

#[test]
fn fsca_takes_a_fraction_of_a_turn() {
    // SH-4A software manual 10.3.19: FPUL's low 16 bits are the angle; I is always raised.
    let c = fpu_op(0xF2FD, 0, |c| c.fpul = 0x0001_0000); // a whole turn: the low bits are 0
    assert_eq!((c.fr[2], c.fr[3]), (0, 0x3F80_0000));
    assert_eq!(c.fpscr & 0x1004, 0x1004, "I cause and flag");
    let c = fpu_op(0xF2FD, 0, |c| c.fpul = 0x8000); // half a turn
    assert_eq!(f32::from_bits(c.fr[3]), -1.0);
    assert!(f32::from_bits(c.fr[2]).abs() < 1e-6);
    // the I enable traps and leaves the registers alone
    let c = fpu_op(0xF2FD, 1 << 7, |c| c.fr[2] = 0x1234);
    assert_eq!((c.fr[2], c.ccn.expevt), (0x1234, 0x120));
}

#[test]
fn fsrra_follows_the_special_cases() {
    // 10.3.22's table: +norm 1/sqrt with I; +0/-0 divide by zero; +inf +0; -norm, -inf, sNaN invalid
    let c = fpu_op(0xF37D, 0, |c| c.fr[3] = 4.0f32.to_bits());
    assert_eq!((f32::from_bits(c.fr[3]), c.fpscr & 0x1000), (0.5, 0x1000));
    let c = fpu_op(0xF37D, 0, |c| c.fr[3] = 0x8000_0000);
    assert_eq!((c.fr[3], c.fpscr & (1 << 15)), (0xFF80_0000, 1 << 15));
    let c = fpu_op(0xF37D, 0, |c| c.fr[3] = 0x7F80_0000);
    assert_eq!(c.fr[3], 0);
    let c = fpu_op(0xF37D, 0, |c| c.fr[3] = (-1.0f32).to_bits());
    assert_eq!((c.fr[3], c.fpscr & (1 << 16)), (0x7FBF_FFFF, 1 << 16));
    // a positive denormal with DN = 0 is an FPU error: E, a trap
    let c = fpu_op(0xF37D, 0, |c| c.fr[3] = 1);
    assert_eq!((c.fr[3], c.ccn.expevt), (1, 0x120));
}
