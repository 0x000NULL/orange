//! ARMv5TE (the ARM9): the new instructions and the behaviour changes from ARMv4T.
//! Source: GBATEK "ARM Opcodes" (ARMv5 / ARMv5TE rows), "THUMB Opcodes", "Block Data Transfer".

use super::*;
use crate::aica::arm::cpu::decode::{ArmOp, decode_arm, decode_arm_v5};
use crate::aica::arm::cpu::{Arch, VEC_PREFETCH_ABORT, VEC_UNDEFINED};

fn v5(mut cpu: Cpu) -> Cpu {
    cpu.arch = Arch::V5TE;
    cpu
}

fn arm5(op: u32, setup: impl FnOnce(&mut Cpu, &mut TestBus)) -> (Cpu, TestBus) {
    let mut cpu = v5(arm_cpu());
    let mut bus = TestBus::new();
    setup(&mut cpu, &mut bus);
    run_arm(&mut cpu, &mut bus, &[op], 1);
    (cpu, bus)
}

fn q(cpu: &Cpu) -> bool {
    cpu.regs.cpsr & FLAG_Q != 0
}

#[test]
fn v5_encodings_decode_only_on_v5() {
    for (op, want) in [
        (0xE16F_0F11, ArmOp::Clz),
        (0xE102_0051, ArmOp::QArith),
        (0xE100_3281, ArmOp::MulHalf),
        (0xE12F_FF31, ArmOp::BlxReg),
        (0xE120_0070, ArmOp::Bkpt),
        (0xE1C0_20D0, ArmOp::DoubleTransfer),
    ] {
        assert_eq!(decode_arm_v5(op), want, "{op:08X}");
        assert_ne!(decode_arm(op), want, "{op:08X} must not decode as v5 on the ARM7");
    }
}

#[test]
fn clz() {
    let (cpu, _) = arm5(0xE16F_0F11, |c, _| c.regs.r[1] = 0x0001_0000);
    assert_eq!(cpu.regs.r[0], 15);
    let (cpu, _) = arm5(0xE16F_0F11, |c, _| c.regs.r[1] = 0);
    assert_eq!(cpu.regs.r[0], 32);
}

#[test]
fn saturating_arithmetic_and_sticky_q() {
    // qadd r0, r1, r2
    let (cpu, _) = arm5(0xE102_0051, |c, _| (c.regs.r[1], c.regs.r[2]) = (0x7FFF_FFFF, 1));
    assert_eq!((cpu.regs.r[0], q(&cpu)), (0x7FFF_FFFF, true));
    let (cpu, _) = arm5(0xE102_0051, |c, _| (c.regs.r[1], c.regs.r[2]) = (5, 6));
    assert_eq!((cpu.regs.r[0], q(&cpu)), (11, false));
    // Q is sticky: a non-saturating QADD leaves it set.
    let (cpu, _) = arm5(0xE102_0051, |c, _| {
        (c.regs.r[1], c.regs.r[2]) = (5, 6);
        c.regs.cpsr |= FLAG_Q;
    });
    assert!(q(&cpu));
    // qsub r0, r1, r2
    let (cpu, _) = arm5(0xE122_0051, |c, _| (c.regs.r[1], c.regs.r[2]) = (0x8000_0000, 1));
    assert_eq!((cpu.regs.r[0], q(&cpu)), (0x8000_0000, true));
    // qdadd r0, r1, r2: Rn doubled saturates first
    let (cpu, _) = arm5(0xE142_0051, |c, _| (c.regs.r[1], c.regs.r[2]) = (1, 0x4000_0000));
    assert_eq!((cpu.regs.r[0], q(&cpu)), (0x7FFF_FFFF, true));
    // qdsub r0, r1, r2
    let (cpu, _) = arm5(0xE162_0051, |c, _| (c.regs.r[1], c.regs.r[2]) = (0, 0x1000));
    assert_eq!((cpu.regs.r[0], q(&cpu)), (0xFFFF_E000, false));
}

#[test]
fn halfword_multiplies() {
    // smlabb r0, r1, r2, r3: 3 * -2 + 10
    let (cpu, _) = arm5(0xE100_3281, |c, _| {
        (c.regs.r[1], c.regs.r[2], c.regs.r[3]) = (0xFFFF_0003, 0x0005_FFFE, 10);
    });
    assert_eq!((cpu.regs.r[0], q(&cpu)), (4, false));
    // smlatt r0, r1, r2, r3: -1 * 5 + 10
    let (cpu, _) = arm5(0xE100_32E1, |c, _| {
        (c.regs.r[1], c.regs.r[2], c.regs.r[3]) = (0xFFFF_0003, 0x0005_FFFE, 10);
    });
    assert_eq!(cpu.regs.r[0], 5);
    // smlabb overflow in the accumulation sets Q and wraps
    let (cpu, _) = arm5(0xE100_3281, |c, _| {
        (c.regs.r[1], c.regs.r[2], c.regs.r[3]) = (0x7FFF, 0x7FFF, 0x7FFF_FFFF);
    });
    assert_eq!((cpu.regs.r[0], q(&cpu)), (0x3FFF_0001u32.wrapping_add(0x7FFF_FFFF), true));
    // smulwb r0, r1, r2: (0x20000 * 3) >> 16
    let (cpu, _) = arm5(0xE120_02A1, |c, _| (c.regs.r[1], c.regs.r[2]) = (0x0002_0000, 3));
    assert_eq!(cpu.regs.r[0], 6);
    // smlawb r0, r1, r2, r3
    let (cpu, _) = arm5(0xE120_3281, |c, _| (c.regs.r[1], c.regs.r[2], c.regs.r[3]) = (0x0002_0000, 3, 100));
    assert_eq!(cpu.regs.r[0], 106);
    // smlalbb r3, r4, r1, r2: 0:5 + (-2 * 3) = -1
    let (cpu, _) = arm5(0xE144_3281, |c, _| {
        (c.regs.r[1], c.regs.r[2], c.regs.r[3], c.regs.r[4]) = (0xFFFE, 3, 5, 0);
    });
    assert_eq!((cpu.regs.r[3], cpu.regs.r[4]), (0xFFFF_FFFF, 0xFFFF_FFFF));
    // smulbt r0, r1, r2: bottom(r1) * top(r2)
    let (cpu, _) = arm5(0xE160_02C1, |c, _| (c.regs.r[1], c.regs.r[2]) = (0xFFFF_FFFD, 0x0007_0000));
    assert_eq!(cpu.regs.r[0], (-21i32) as u32);
}

#[test]
fn blx_register_and_immediate() {
    let (cpu, _) = arm5(0xE12F_FF31, |c, _| c.regs.r[1] = 0x2001);
    assert!(cpu.regs.thumb());
    assert_eq!((cpu.pc(), cpu.regs.r[14]), (0x2000, CODE + 4));
    // blx +8 words, H = 0 / 1
    let (cpu, _) = arm5(0xFA00_0002, |_, _| {});
    assert!(cpu.regs.thumb());
    assert_eq!((cpu.pc(), cpu.regs.r[14]), (CODE + 0x10, CODE + 4));
    let (cpu, _) = arm5(0xFB00_0002, |_, _| {});
    assert_eq!(cpu.pc(), CODE + 0x12);
}

#[test]
fn thumb_blx_forms() {
    // bl prefix (offset 0), then blx suffix 4: to ARM at (CODE+4 + 8) & !3
    let mut cpu = v5(thumb_cpu());
    let mut bus = TestBus::new();
    run_thumb(&mut cpu, &mut bus, &[0xF000, 0xE804], 2);
    assert!(!cpu.regs.thumb());
    assert_eq!((cpu.pc(), cpu.regs.r[14]), (CODE + 0xC, (CODE + 4) | 1));
    // blx r1
    let mut cpu = v5(thumb_cpu());
    let mut bus = TestBus::new();
    cpu.regs.r[1] = 0x5000;
    run_thumb(&mut cpu, &mut bus, &[0x4788], 1);
    assert!(!cpu.regs.thumb());
    assert_eq!((cpu.pc(), cpu.regs.r[14]), (0x5000, (CODE + 2) | 1));
}

#[test]
fn loads_into_pc_interwork_on_v5_only() {
    // ldr pc, [r0]
    let setup = |c: &mut Cpu, b: &mut TestBus| {
        c.regs.r[0] = DATA;
        b.poke32(DATA, 0x3001);
    };
    let (cpu, _) = arm5(0xE590_F000, setup);
    assert!(cpu.regs.thumb());
    assert_eq!(cpu.pc(), 0x3000);
    let (cpu, _) = arm1(0xE590_F000, setup);
    assert!(!cpu.regs.thumb(), "ARMv4 keeps the state");
    // ldmia r0, {pc}
    let (cpu, _) = arm5(0xE890_8000, setup);
    assert!(cpu.regs.thumb());
    // pop {pc} from Thumb to ARM
    let mut cpu = v5(thumb_cpu());
    let mut bus = TestBus::new();
    cpu.regs.r[13] = DATA;
    bus.poke32(DATA, 0x4000);
    run_thumb(&mut cpu, &mut bus, &[0xBD00], 1);
    assert!(!cpu.regs.thumb());
    assert_eq!((cpu.pc(), cpu.regs.r[13]), (0x4000, DATA + 4));
}

#[test]
fn ldm_stm_base_in_list_rules() {
    let setup = |c: &mut Cpu, b: &mut TestBus| {
        c.regs.r[0] = DATA;
        c.regs.r[1] = DATA;
        b.poke32(DATA, 0x1111);
        b.poke32(DATA + 4, 0x2222);
    };
    // ldmia r0!, {r0, r1}: base not last -> writeback wins
    let (cpu, _) = arm5(0xE8B0_0003, setup);
    assert_eq!((cpu.regs.r[0], cpu.regs.r[1]), (DATA + 8, 0x2222));
    // ldmia r1!, {r0, r1}: base last (not only) -> loaded value
    let (cpu, _) = arm5(0xE8B1_0003, setup);
    assert_eq!((cpu.regs.r[0], cpu.regs.r[1]), (0x1111, 0x2222));
    // ldmia r0!, {r0}: base only -> writeback
    let (cpu, _) = arm5(0xE8B0_0001, setup);
    assert_eq!(cpu.regs.r[0], DATA + 4);
    // ARMv4: loaded value always
    let (cpu, _) = arm1(0xE8B0_0003, setup);
    assert_eq!(cpu.regs.r[0], 0x1111);
    // stmia r1!, {r0, r1}: v5 stores the OLD base, v4 the new one (base not first)
    let (cpu, bus) = arm5(0xE8A1_0003, |c, _| (c.regs.r[0], c.regs.r[1]) = (7, DATA));
    assert_eq!((bus.peek32(DATA + 4), cpu.regs.r[1]), (DATA, DATA + 8));
    let (_, bus) = arm1(0xE8A1_0003, |c, _| (c.regs.r[0], c.regs.r[1]) = (7, DATA));
    assert_eq!(bus.peek32(DATA + 4), DATA + 8);
    // Thumb ldmia r0!, {r0, r1}: no writeback on either architecture
    let mut cpu = v5(thumb_cpu());
    let mut bus = TestBus::new();
    setup(&mut cpu, &mut bus);
    run_thumb(&mut cpu, &mut bus, &[0xC803], 1);
    assert_eq!(cpu.regs.r[0], 0x1111);
}

#[test]
fn empty_register_list() {
    // ldmia r0!, {}: v5 transfers nothing, the base still moves by 40h
    let (cpu, bus) = arm5(0xE8B0_0000, |c, b| {
        c.regs.r[0] = DATA;
        b.poke32(DATA, 0x9000);
    });
    assert_eq!((cpu.regs.r[0], cpu.pc()), (DATA + 0x40, CODE + 4));
    assert!(bus.accesses.is_empty());
    // ARMv4 loads PC from it
    let (cpu, _) = arm1(0xE8B0_0000, |c, b| {
        c.regs.r[0] = DATA;
        b.poke32(DATA, 0x9000);
    });
    assert_eq!(cpu.pc(), 0x9000);
}

#[test]
fn multiply_leaves_carry_on_v5() {
    // muls r0, r1, r2 with C set
    let (cpu, _) = arm5(0xE010_0291, |c, _| {
        (c.regs.r[1], c.regs.r[2]) = (0x8000_0001, 0x7FFF_FFFF);
        c.regs.cpsr |= FLAG_C;
    });
    assert!(cpu.regs.flag_c());
    // umulls r0, r3, r1, r2 with C clear stays clear
    let (cpu, _) = arm5(0xE093_0291, |c, _| (c.regs.r[1], c.regs.r[2]) = (0xFFFF_FFFF, 0xFFFF_FFFF));
    assert!(!cpu.regs.flag_c());
}

#[test]
fn ldrd_strd() {
    // ldrd r2, [r0]
    let (cpu, _) = arm5(0xE1C0_20D0, |c, b| {
        c.regs.r[0] = DATA;
        b.poke32(DATA, 0xAAAA);
        b.poke32(DATA + 4, 0xBBBB);
    });
    assert_eq!((cpu.regs.r[2], cpu.regs.r[3]), (0xAAAA, 0xBBBB));
    // strd r2, [r0, #8]!
    let (cpu, bus) = arm5(0xE1E0_20F8, |c, _| (c.regs.r[0], c.regs.r[2], c.regs.r[3]) = (DATA, 1, 2));
    assert_eq!((bus.peek32(DATA + 8), bus.peek32(DATA + 12), cpu.regs.r[0]), (1, 2, DATA + 8));
    // odd Rd is Undefined
    let (cpu, _) = arm5(0xE1C0_10D0, |c, _| c.regs.r[0] = DATA);
    assert_eq!(cpu.regs.mode(), MODE_UND);
}

#[test]
fn bkpt_takes_prefetch_abort() {
    let (cpu, _) = arm5(0xE120_0070, |_, _| {});
    assert_eq!(cpu.regs.mode(), MODE_ABT);
    assert_eq!((cpu.pc(), cpu.regs.r[14]), (VEC_PREFETCH_ABORT, CODE + 4));
    let mut cpu = v5(thumb_cpu());
    let mut bus = TestBus::new();
    run_thumb(&mut cpu, &mut bus, &[0xBE01], 1);
    assert_eq!(cpu.regs.mode(), MODE_ABT);
}

#[test]
fn cond_nv_space() {
    // pld [r0]: nothing happens
    let (cpu, bus) = arm5(0xF5D0_F000, |c, _| c.regs.r[0] = DATA);
    assert_eq!((cpu.pc(), cpu.regs.mode()), (CODE + 4, MODE_SYS));
    assert!(bus.accesses.is_empty());
    // anything else with cond 1111 is Undefined on v5 ...
    let (cpu, _) = arm5(0xF000_0000, |_, _| {});
    assert_eq!((cpu.regs.mode(), cpu.pc()), (MODE_UND, VEC_UNDEFINED));
    // ... and never executes on v4
    let (cpu, _) = arm1(0xF000_0000, |_, _| {});
    assert_eq!((cpu.regs.mode(), cpu.pc()), (MODE_SYS, CODE + 4));
}

#[test]
fn mcr_mrc_reach_the_coprocessor() {
    // mcr p15,0,r0,c1,c0,0 then mrc p15,0,r1,c1,c0,0
    let mut cpu = v5(arm_cpu());
    let mut bus = TestBus::new();
    bus.cp15 = Some(Default::default());
    cpu.regs.r[0] = 0x0005_2078;
    run_arm(&mut cpu, &mut bus, &[0xEE01_0F10, 0xEE11_1F10], 2);
    assert_eq!(cpu.regs.r[1], 0x0005_2078);
    // mrc to r15 sets the flags from bits 31-28
    let (cpu, _) = arm5(0xEE11_FF10, |c, b| {
        let mut regs = std::collections::HashMap::new();
        regs.insert((0, 1, 0, 0), 0x6000_0000u32);
        b.cp15 = Some(regs);
        c.regs.cpsr &= 0x0FFF_FFFF;
    });
    assert!(cpu.regs.flag_z() && cpu.regs.flag_c() && !cpu.regs.flag_n());
    // no coprocessor: Undefined
    let (cpu, _) = arm5(0xEE11_1F10, |_, _| {});
    assert_eq!(cpu.regs.mode(), MODE_UND);
}
