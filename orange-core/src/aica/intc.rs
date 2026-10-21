//! The AICA's interrupts and timers as its ARM sees them (ARM 00802890h-008028B4h, 00802D00h,
//! 00802D04h).
//!
//! **Every meaning here is a hypothesis**, determined by testing and by inspection of how games'
//! sound drivers use the chip (2026-10-20, protocol only). The drivers seen all write the same
//! block at start-up and take the result as FIQ:
//! - 0080289Ch: interrupt enables, one bit per source (drivers write 40h, 48h or 88h).
//! - 008028A0h: pending sources (a driver polls it).
//! - 008028A4h: acknowledge, a 1 clears that pending bit (each driver's FIQ handler writes it).
//! - 00802890h, 00802894h: timers; writing one loads its 8-bit count (all three write D4h) and its
//!   overflow sets source 6 or 7. The handlers write the count again, so it does not reload.
//! - 008028A8h, ACh, B0h: bits 0, 1 and 2 of each source's level (in one driver source 6 is level 2, the
//!   cause its handler ticks on).
//! - 00802D00h: the level of the pending source, which the FIQ handlers dispatch on (low 3 bits).
//! - 00802D04h: written 1 at the end of each handler; kept, given no effect.
//!
//! The FIQ line is asserted while an enabled source is pending. The timers' rate is ours
//! (`TIMER_TICK_ARM_CYCLES`, provisional).

/// ARM cycles per timer count (**provisional**, CLEAN-ROOM's choices: one count per sample at
/// 44.1 kHz on our provisional ARM clock, 200 MHz / 8 / 44100 = 567). The one place to change it.
pub const TIMER_TICK_ARM_CYCLES: u64 = 567;

pub const ENABLE: u32 = 0x0080_289C;
pub const PENDING: u32 = 0x0080_28A0;
pub const ACK: u32 = 0x0080_28A4;
pub const LEVEL: [u32; 3] = [0x0080_28A8, 0x0080_28AC, 0x0080_28B0];
pub const TIMERS: [u32; 2] = [0x0080_2890, 0x0080_2894];
/// The source each timer's overflow sets (hypothesis, above).
pub const TIMER_SOURCE: [u32; 2] = [6, 7];
pub const CAUSE: u32 = 0x0080_2D00;
pub const EOI: u32 = 0x0080_2D04;

#[derive(Clone, Debug, Default)]
pub struct Intc {
    pub enable: u32,
    pub pending: u32,
    pub level: [u32; 3],
    pub timer: [u8; 2],
    /// ARM cycles toward the next count.
    pub phase: u64,
    pub eoi_writes: u64,
    /// FIQs the ARM took (diagnostics).
    pub fiqs_taken: u64,
}

impl Intc {
    pub fn owns(a: u32) -> bool {
        let a = a & !3;
        a == ENABLE || a == PENDING || a == ACK || LEVEL.contains(&a) || TIMERS.contains(&a) || a == CAUSE || a == EOI
    }

    pub fn read(&self, a: u32) -> u32 {
        match a & !3 {
            ENABLE => self.enable,
            PENDING => self.pending,
            CAUSE => self.cause(),
            a if TIMERS.contains(&a) => self.timer[(a == TIMERS[1]) as usize] as u32,
            a => LEVEL.iter().position(|&l| l == a).map_or(0, |i| self.level[i]),
        }
    }

    pub fn write(&mut self, a: u32, v: u32) {
        match a & !3 {
            ENABLE => self.enable = v,
            ACK => self.pending &= !v,
            EOI => self.eoi_writes += 1,
            a if TIMERS.contains(&a) => self.timer[(a == TIMERS[1]) as usize] = v as u8,
            a => {
                if let Some(i) = LEVEL.iter().position(|&l| l == a) {
                    self.level[i] = v;
                }
            }
        }
    }

    /// The lowest-numbered enabled pending source's level (hypothesis: the lowest wins).
    pub fn cause(&self) -> u32 {
        let live = self.pending & self.enable;
        if live == 0 {
            return 0;
        }
        let s = live.trailing_zeros();
        (0..3).fold(0, |c, b| c | (self.level[b] >> s & 1) << b)
    }

    pub fn fiq(&self) -> bool {
        self.pending & self.enable != 0
    }

    /// Advances the timers by `cycles` ARM cycles.
    pub fn advance(&mut self, cycles: u64) {
        self.phase += cycles;
        while self.phase >= TIMER_TICK_ARM_CYCLES {
            self.phase -= TIMER_TICK_ARM_CYCLES;
            for (t, s) in self.timer.iter_mut().zip(TIMER_SOURCE) {
                *t = t.wrapping_add(1);
                if *t == 0 {
                    self.pending |= 1 << s;
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_timer_overflow_sets_its_source_and_the_cause_is_its_level() {
        let mut i = Intc::default();
        // SA2's set-up (observed): levels 18h, 50h, 08h; timer 0 loaded with D4h
        for (r, v) in LEVEL.iter().zip([0x18, 0x50, 0x08]) {
            i.write(*r, v);
        }
        i.write(TIMERS[0], 0xD4);
        i.write(TIMERS[1], 0xD4);
        // 2Ch counts to overflow
        i.advance(0x2B * TIMER_TICK_ARM_CYCLES);
        assert_eq!(i.pending & 1 << 6, 0);
        i.advance(TIMER_TICK_ARM_CYCLES);
        assert_eq!(i.pending & 1 << 6, 1 << 6);
        assert!(!i.fiq(), "not enabled yet");
        i.write(ENABLE, 0x40);
        assert!(i.fiq());
        assert_eq!(i.cause(), 2, "source 6: level bits 0, 1, 0");
        assert_eq!(i.read(CAUSE), 2);
        i.write(ACK, 0x40);
        assert!(!i.fiq());
        assert_eq!(i.read(PENDING) & 1 << 6, 0);
    }
}

// Save states (crate::state): the machine's fields in a fixed order; diagnostics are not kept.
crate::fields!(Intc { enable, pending, level, timer, phase });
