//! The AICA (M2 part: its ARM running the titles' uploaded drivers; the channels, the DSP and
//! sound output are M5).
//!
//! **Observed from the exit titles (2026-10-18), meanings held as hypotheses until a driver shows
//! otherwise:**
//! - RE:CV uploads its driver to sound RAM 00800000h by G2 DMA, writes 0 to 00702C00h, then waits
//!   for the word at 008000F8h to become 43455845h (held in r12 at its compare). **Hypothesis:**
//!   00702C00h bit 0 holds the ARM in reset; the HLE boot leaves it held (the brief: "the AICA
//!   stopped"), and a write with bit 0 clear starts it at address 0, the start of sound RAM.
//! - The ARM sees sound RAM from address 0 (the driver's vector table is the first bytes uploaded).
//!   Everything else it touches goes to `other` and is logged, for the driver to show its map.
//! - The ARM's clock: **provisional** 1/8 of the SH-4's (no allowed source read gives it yet).
//!
//! The SH-4's view of the register area (00700000h-00707FFFh) is a plain register file, except
//! the channel area and the select/status registers (channel.rs), which **both sides share as one
//! file** (ours, a hypothesis: the SH-4's 00700000h+x and the ARM's 00800000h+x are the same
//! register x there). Sound output (M5) is channel.rs's mixer, paced by emulated time.

pub mod arm;
pub mod channel;
pub mod intc;

use std::collections::BTreeMap;

pub const REG_BASE: u32 = 0x0070_0000;
pub const REG_SIZE: u32 = 0x8000;
/// Bit 0: the ARM held in reset (hypothesis, above).
pub const ARM_RESET: u32 = 0x0070_2C00;
/// SH-4 cycles per ARM cycle (provisional).
pub const CLOCK_DIVIDER: u64 = 8;

/// One address's accesses, for the notes.
#[derive(Clone, Copy, Debug, Default)]
pub struct Access {
    pub reads: u64,
    pub writes: u64,
    pub last: u32,
    /// The ARM PC of the first access.
    pub first_pc: u32,
}

#[derive(Clone, Debug)]
pub struct Aica {
    pub arm: arm::Cpu,
    /// The ARM runs (00702C00h bit 0 clear).
    pub running: bool,
    /// The SH-4 side's register file, by word.
    regs: BTreeMap<u32, u32>,
    /// What the ARM touched outside sound RAM, by address (its own register file).
    pub other: BTreeMap<u32, Access>,
    /// ARM cycles run so far.
    pub cycles: u64,
    /// What happened to the ARM and sound RAM, in order (the first 64 notes), for the notes.
    pub log: Vec<String>,
    /// Writes into sound RAM by the SH-4 or its DMAC (not G2 DMA), for the timeline.
    pub cpu_writes: u64,
    /// When set, the ARM's writes into this part of sound RAM (diagnostics).
    pub arm_watch: Option<ArmWatch>,
    /// The interrupts and timers the ARM sees (hypotheses; intc.rs).
    pub intc: intc::Intc,
    /// When set, every write into the register area by either side (diagnostics, M5's survey).
    pub reg_log: Option<RegLog>,
    /// The shared part of the register file (channel.rs), by byte, offsets from the area's start.
    pub file: Vec<u8>,
    pub voices: Vec<channel::Voice>,
    /// Output samples (stereo frames) made so far, against emulated time.
    pub samples: u64,
    /// Stereo frames made and not yet taken (interleaved left, right), at most `OUT_MAX`.
    pub out: Vec<i16>,
}

/// The most stereo frames `out` holds before the oldest are dropped (two seconds).
pub const OUT_MAX: usize = 2 * channel::OUT_RATE as usize;

/// Whether a register offset is in the shared file.
fn shared(o: usize) -> bool {
    o < channel::AREA || (channel::SELECT & !3..channel::POSITION + 4).contains(&o)
}

/// Writes into the register area, in order: the SH-4's at 00700000h-00707FFFh and the ARM's at
/// 00800000h-0080FFFFh, each as that side addresses it (no mapping between the two assumed).
#[derive(Clone, Debug, Default)]
pub struct RegLog {
    /// The field now running (set by `Dreamcast::run_field`).
    pub field: u32,
    /// The first REG_LOG_MAX writes as (field, side, address, value, ARM PC); side 0 is the SH-4
    /// (PC 0), 1 the ARM.
    pub writes: Vec<(u32, u8, u32, u32, u32)>,
    /// How many there were.
    pub count: u64,
}

pub const REG_LOG_MAX: usize = 4_000_000;

impl RegLog {
    fn push(&mut self, side: u8, a: u32, v: u32, pc: u32) {
        self.count += 1;
        if self.writes.len() < REG_LOG_MAX {
            self.writes.push((self.field, side, a, v, pc));
        }
    }
}

/// The ARM's writes into sound RAM offsets `lo..=hi`: the first 256 as (ARM PC, offset, value),
/// and how many there were.
#[derive(Clone, Debug, Default)]
pub struct ArmWatch {
    pub lo: u32,
    pub hi: u32,
    pub writes: Vec<(u32, u32, u32)>,
    pub count: u64,
}

/// At most this many addresses in `other` (a runaway ARM would otherwise log every fetch).
/// (Drivers touch over a thousand register bytes during their start-up: 1024 cut SA2's, RE:CV's
/// and MvC2's logs short before their timer set-up.)
const OTHER_MAX: usize = 16_384;

impl Default for Aica {
    fn default() -> Self {
        Aica {
            arm: arm::Cpu::with_arch(arm::Arch::V3),
            running: false,
            regs: BTreeMap::new(),
            other: BTreeMap::new(),
            cycles: 0,
            log: Vec::new(),
            cpu_writes: 0,
            arm_watch: None,
            intc: intc::Intc::default(),
            reg_log: None,
            file: vec![0; REG_SIZE as usize],
            voices: vec![channel::Voice::default(); channel::CHANNELS],
            samples: 0,
            out: Vec::new(),
        }
    }
}

impl Aica {
    pub fn note(&mut self, s: String) {
        if self.log.len() < 64 {
            self.log.push(s);
        }
    }

    pub fn owns(a: u32) -> bool {
        (REG_BASE..REG_BASE + REG_SIZE).contains(&a)
    }

    /// The SH-4's read of `n` bytes at `a`.
    pub fn read(&mut self, a: u32, n: usize) -> u32 {
        let o = (a - REG_BASE) as usize;
        if shared(o) {
            return shared_read(&self.file, &mut self.voices, o, n);
        }
        self.regs.get(&(a & !3)).copied().unwrap_or(0)
    }

    /// The SH-4's write of `n` bytes at `a`.
    pub fn write(&mut self, a: u32, v: u32, n: usize) {
        if let Some(l) = self.reg_log.as_mut() {
            l.push(0, a, v, 0);
        }
        let o = (a - REG_BASE) as usize;
        if shared(o) {
            shared_write(&mut self.file, &mut self.voices, o, v, n);
            return;
        }
        self.regs.insert(a & !3, v);
        if a & !3 == ARM_RESET {
            let run = v & 1 == 0;
            if run && !self.running {
                self.arm = arm::Cpu::with_arch(arm::Arch::V3);
                self.arm.reset(&NullBus);
                // the map is the running driver's: drop what an earlier run (or a runaway) touched
                self.other.clear();
                self.intc = intc::Intc::default();
            }
            self.running = run;
        }
    }

    /// Makes the output up to `sh4_cycles` (in SH-4 cycles): 48 kHz against the SH-4's clock.
    pub fn mix_to(&mut self, aram: &[u8], sh4_cycles: u64) {
        // CYCLES_PER_FIELD SH-4 cycles a field, 60000/1001 fields a second
        let due = sh4_cycles as u128 * channel::OUT_RATE as u128 * 1001 / (crate::CYCLES_PER_FIELD as u128 * 60_000);
        while self.samples < due as u64 {
            let (l, r) = channel::mix(&self.file, &mut self.voices, aram);
            self.out.push(l);
            self.out.push(r);
            self.samples += 1;
        }
        if self.out.len() > 2 * OUT_MAX {
            let extra = self.out.len() - 2 * OUT_MAX;
            self.out.drain(..extra);
        }
    }

    /// Runs the ARM until it has caught up with `sh4_cycles` (in SH-4 cycles), and the output.
    pub fn run_to(&mut self, aram: &mut [u8], sh4_cycles: u64) {
        self.mix_to(aram, sh4_cycles);
        let target = sh4_cycles / CLOCK_DIVIDER;
        if !self.running {
            self.cycles = target;
            return;
        }
        let mut cpu = std::mem::take(&mut self.arm);
        let mut bus = ArmBus {
            aram,
            other: &mut self.other,
            now: self.cycles,
            pc: 0,
            watch: self.arm_watch.as_mut(),
            intc: &mut self.intc,
            reg_log: self.reg_log.as_mut(),
            file: &mut self.file,
            voices: &mut self.voices,
        };
        while bus.now < target {
            bus.pc = cpu.pc();
            let before = bus.now;
            // the step takes the FIQ when the line is up and CPSR.F is clear (arm/cpu)
            let fiq = bus.intc.fiq() && cpu.regs.cpsr & arm::cpu::regs::FLAG_F == 0;
            cpu.step(&mut bus);
            bus.intc.fiqs_taken += fiq as u64;
            if bus.now == before {
                bus.now += 1;
            }
            bus.intc.advance(bus.now - before);
        }
        self.cycles = bus.now;
        self.arm = cpu;
    }
}

/// The ARM's view: sound RAM from 0 (mirrored every 2 MB below 00800000h); the rest logged.
struct ArmBus<'a> {
    aram: &'a mut [u8],
    other: &'a mut BTreeMap<u32, Access>,
    now: u64,
    pc: u32,
    watch: Option<&'a mut ArmWatch>,
    intc: &'a mut intc::Intc,
    reg_log: Option<&'a mut RegLog>,
    file: &'a mut [u8],
    voices: &'a mut [channel::Voice],
}

/// The ARM's register area (00800000h-00807FFFh) as offsets.
fn arm_reg(a: u32) -> Option<usize> {
    (0x0080_0000..0x0080_0000 + REG_SIZE).contains(&a).then(|| (a - 0x0080_0000) as usize)
}

fn shared_read(file: &[u8], voices: &mut [channel::Voice], o: usize, n: usize) -> u32 {
    let v = channel::status(file, voices, o)
        .map(|w| w >> (8 * (o & 3)))
        .unwrap_or_else(|| (0..n).fold(0, |v, i| v | (file[(o + i) & (file.len() - 1)] as u32) << (8 * i)));
    if n == 4 { v } else { v & ((1 << (8 * n)) - 1) }
}

fn shared_write(file: &mut [u8], voices: &mut [channel::Voice], o: usize, v: u32, n: usize) {
    for i in 0..n {
        file[(o + i) & (file.len() - 1)] = (v >> (8 * i)) as u8;
    }
    for i in 0..n {
        channel::written(file, voices, o + i);
    }
}

impl ArmBus<'_> {
    fn ram(&self, a: u32) -> Option<usize> {
        (a < 0x0080_0000).then_some(a as usize & (self.aram.len() - 1))
    }

    fn other(&mut self, a: u32, w: Option<u32>) -> u32 {
        let pc = self.pc;
        if self.other.len() >= OTHER_MAX && !self.other.contains_key(&a) {
            return 0;
        }
        let e = self.other.entry(a).or_insert(Access { first_pc: pc, ..Default::default() });
        match w {
            Some(v) => {
                e.writes += 1;
                e.last = v;
                0
            }
            None => {
                e.reads += 1;
                e.last
            }
        }
    }

    fn load(&mut self, a: u32, n: usize) -> u32 {
        self.now += 1;
        match self.ram(a) {
            Some(o) => (0..n).fold(0, |v, i| v | (self.aram[(o + i) & (self.aram.len() - 1)] as u32) << (8 * i)),
            None if intc::Intc::owns(a) => {
                self.other(a, None);
                self.intc.read(a)
            }
            None => match arm_reg(a).filter(|&o| shared(o)) {
                Some(o) => {
                    self.other(a, None);
                    shared_read(self.file, self.voices, o, n)
                }
                None => self.other(a, None),
            },
        }
    }

    fn store(&mut self, a: u32, v: u32, n: usize) {
        self.now += 1;
        match self.ram(a) {
            Some(o) => {
                let len = self.aram.len();
                for i in 0..n {
                    self.aram[(o + i) & (len - 1)] = (v >> (8 * i)) as u8;
                }
                if let Some(w) = self.watch.as_deref_mut()
                    && (w.lo..=w.hi).contains(&(o as u32))
                {
                    w.count += 1;
                    if w.writes.len() < 256 {
                        w.writes.push((self.pc, o as u32, v));
                    }
                }
            }
            None => {
                if let Some(l) = self.reg_log.as_deref_mut()
                    && (0x0080_0000..0x0081_0000).contains(&a)
                {
                    l.push(1, a, v, self.pc);
                }
                if intc::Intc::owns(a) {
                    self.intc.write(a, v);
                }
                if let Some(o) = arm_reg(a).filter(|&o| shared(o)) {
                    shared_write(self.file, self.voices, o, v, n);
                }
                self.other(a, Some(v));
            }
        }
    }
}

impl arm::Bus for ArmBus<'_> {
    fn read8(&mut self, a: u32, _: arm::Access) -> u8 {
        self.load(a, 1) as u8
    }
    fn read16(&mut self, a: u32, _: arm::Access) -> u16 {
        self.load(a & !1, 2) as u16
    }
    fn read32(&mut self, a: u32, _: arm::Access) -> u32 {
        self.load(a & !3, 4)
    }
    fn write8(&mut self, a: u32, v: u8, _: arm::Access) {
        self.store(a, v as u32, 1)
    }
    fn write16(&mut self, a: u32, v: u16, _: arm::Access) {
        self.store(a & !1, v as u32, 2)
    }
    fn write32(&mut self, a: u32, v: u32, _: arm::Access) {
        self.store(a & !3, v, 4)
    }
    fn fetch16(&mut self, a: u32, _: arm::Access) -> u16 {
        self.load(a & !1, 2) as u16
    }
    fn fetch32(&mut self, a: u32, _: arm::Access) -> u32 {
        self.load(a & !3, 4)
    }
    fn idle(&mut self, cycles: u32) {
        self.now += cycles as u64;
    }
    fn irq_pending(&self) -> bool {
        false
    }
    fn fiq_pending(&self) -> bool {
        self.intc.fiq()
    }
    fn now(&self) -> u64 {
        self.now
    }
}

/// For `Cpu::reset`, which only asks for the vector base.
struct NullBus;

impl arm::Bus for NullBus {
    fn read8(&mut self, _: u32, _: arm::Access) -> u8 {
        0
    }
    fn read16(&mut self, _: u32, _: arm::Access) -> u16 {
        0
    }
    fn read32(&mut self, _: u32, _: arm::Access) -> u32 {
        0
    }
    fn write8(&mut self, _: u32, _: u8, _: arm::Access) {}
    fn write16(&mut self, _: u32, _: u16, _: arm::Access) {}
    fn write32(&mut self, _: u32, _: u32, _: arm::Access) {}
    fn fetch16(&mut self, _: u32, _: arm::Access) -> u16 {
        0
    }
    fn fetch32(&mut self, _: u32, _: arm::Access) -> u32 {
        0
    }
    fn idle(&mut self, _: u32) {}
    fn irq_pending(&self) -> bool {
        false
    }
    fn now(&self) -> u64 {
        0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn arm_words(aram: &mut [u8], words: &[u32]) {
        for (i, w) in words.iter().enumerate() {
            aram[4 * i..4 * i + 4].copy_from_slice(&w.to_le_bytes());
        }
    }

    #[test]
    fn power_on_holds_the_arm_in_reset() {
        // the chosen default (CLEAN-ROOM): held until 00702C00h bit 0 is cleared
        let mut aram = vec![0u8; 2 << 20];
        let mut a = Aica::default();
        assert!(!a.running);
        a.run_to(&mut aram, 80_000);
        assert_eq!(a.arm.instr_count, 0);
        a.write(ARM_RESET, 1, 4);
        a.run_to(&mut aram, 160_000);
        assert_eq!(a.arm.instr_count, 0, "bit 0 set keeps it held");
        a.write(ARM_RESET, 0, 4);
        a.run_to(&mut aram, 240_000);
        assert!(a.arm.instr_count > 0);
    }

    #[test]
    fn the_arm_starts_at_zero_when_reset_is_released() {
        // mov r0, #F8h; ldr r1, =43455845h (pc-relative); str r1, [r0]; b .
        let mut aram = vec![0u8; 2 << 20];
        arm_words(&mut aram, &[0xE3A0_00F8, 0xE59F_1008, 0xE580_1000, 0xEAFF_FFFE, 0, 0x4345_5845]);
        let mut a = Aica::default();
        a.run_to(&mut aram, 8000);
        assert_eq!(&aram[0xF8..0xFC], &[0; 4], "held in reset at boot");
        a.write(ARM_RESET, 0, 4);
        a.run_to(&mut aram, 16000);
        assert_eq!(u32::from_le_bytes(aram[0xF8..0xFC].try_into().unwrap()), 0x4345_5845);
    }

    #[test]
    fn a_timer_overflow_reaches_the_arm_as_fiq_once_enabled() {
        // 0: b 40h; 1Ch (FIQ): b . ; 40h: msr cpsr_c, #13h (SVC, I and F clear);
        // ldr r0, =00802800h; [mov r1, #40h; str r1, [r0, #9Ch]] (enable source 6);
        // mov r1, #40h; str r1, [r0, #ACh] (its level: 2); mov r1, #FEh; str r1, [r0, #90h]; b .
        for enable in [true, false] {
            let mut aram = vec![0u8; 2 << 20];
            let nop = 0xE1A0_0000; // mov r0, r0
            let en = if enable { [0xE3A0_1040, 0xE580_109C] } else { [nop, nop] };
            arm_words(&mut aram, &[0xEA00_000E, 0, 0, 0, 0, 0, 0, 0xEAFF_FFFE]);
            let prog: [u32; 12] = [
                0xE321_F013,
                0xE59F_0020,
                en[0],
                en[1],
                0xE3A0_1040,
                0xE580_10AC,
                0xE3A0_10FE,
                0xE580_1090,
                0xEAFF_FFFE,
                0,
                0,
                0x0080_2800,
            ];
            for (i, w) in prog.iter().enumerate() {
                aram[0x40 + 4 * i..0x44 + 4 * i].copy_from_slice(&w.to_le_bytes());
            }
            let mut a = Aica::default();
            a.write(ARM_RESET, 0, 4);
            // two counts to overflow, with room to spare
            a.run_to(&mut aram, 8 * (64 + 3 * intc::TIMER_TICK_ARM_CYCLES));
            if enable {
                assert_eq!((a.arm.pc(), a.arm.regs.mode()), (0x1C, arm::cpu::regs::MODE_FIQ), "FIQ taken");
                assert_eq!(a.intc.cause(), 2);
            } else {
                assert_eq!(a.arm.pc(), 0x60, "no FIQ without the enable");
                assert_eq!(a.intc.pending & 1 << 6, 1 << 6, "the source is still pending");
            }
        }
    }

    #[test]
    fn v3_has_no_halfword_transfers_bx_or_long_multiplies() {
        // each of these takes the Undefined trap: the vector at 4 branches to itself
        for op in [0xE1D0_00B0u32 /* ldrh r0, [r0] */, 0xE12F_FF10 /* bx r0 */, 0xE081_0392 /* umull */] {
            let mut aram = vec![0u8; 2 << 20];
            // reset: b 8; undefined: b .; 8: the op
            arm_words(&mut aram, &[0xEA00_0000, 0xEAFF_FFFE, op, 0xEAFF_FFFE]);
            let mut a = Aica::default();
            a.write(ARM_RESET, 0, 4);
            a.run_to(&mut aram, 800);
            assert_eq!(a.arm.pc(), 4, "{op:08X}");
        }
    }
}

// Save states (crate::state): the machine's fields in a fixed order; diagnostics are not kept.
crate::fields!(Access { reads, writes, last, first_pc });
crate::fields!(Aica { arm, running, regs, other, cycles, intc, file, voices, samples });
