//! The SH7091's on-chip peripheral modules reached through P4: the timer unit (TMU), the interrupt
//! controller (INTC), the realtime clock (RTC) and the DMA controller (DMAC). The SCIF lives in
//! `bus` (our TTY); CPG, BSC, UBC, SCI and WDT are plain registers.
//!
//! Source: SH7750 hardware manual (REJ09B0366): section 12 (TMU: TOCR, TSTR, TCOR/TCNT/TCR, the
//! prescaler, underflow and reload), section 19 (INTC: ICR, IPRA-C, table 19.5's sources, codes and
//! default priorities), section 11 (RTC: the BCD counters, RCR1/RCR2), section 14 (DMAC: SAR, DAR,
//! DMATCR, CHCR, DMAOR; auto-request transfers), Appendix A (the addresses).
//!
//! **Provisional (CLEAN-ROOM):** the peripheral clock Pφ is taken as CPU/4 (50 MHz with the CPU at
//! 200 MHz); the boot ROM sets FRQCR, which our HLE boot does not, so the divisor is confirmed against
//! the titles' timer use at M2. Channel 2's DDT handshake with Holly is M2.

use std::collections::HashMap;

/// CPU cycles per peripheral-clock cycle (provisional, see above).
pub const PCLK_DIV: u64 = 4;
/// CPU cycles per second.
pub const CPU_HZ: u64 = 200_000_000;

pub const TMU_BASE: u32 = 0xFFD8_0000;
pub const INTC_BASE: u32 = 0xFFD0_0000;
pub const RTC_BASE: u32 = 0xFFC8_0000;
pub const DMAC_BASE: u32 = 0xFFA0_0000;

#[derive(Clone, Debug)]
pub struct TmuChannel {
    pub tcor: u32,
    pub tcnt: u32,
    pub tcr: u16,
    /// The CPU cycle TCNT was last brought up to, and the cycles since its last count.
    last: u64,
    frac: u64,
}

impl Default for TmuChannel {
    fn default() -> Self {
        TmuChannel { tcor: 0xFFFF_FFFF, tcnt: 0xFFFF_FFFF, tcr: 0, last: 0, frac: 0 }
    }
}

const TCR_UNIE: u16 = 1 << 5;
const TCR_UNF: u16 = 1 << 8;

impl TmuChannel {
    /// CPU cycles per count, or None when the channel counts an external or RTC clock (not modelled).
    fn period(&self) -> Option<u64> {
        let div = match self.tcr & 7 {
            0 => 4,
            1 => 16,
            2 => 64,
            3 => 256,
            4 => 1024,
            _ => return None,
        };
        Some(div * PCLK_DIV)
    }

    /// Counts up to `now` (12.3: down from TCNT; on underflow TCOR is reloaded and UNF set).
    fn sync(&mut self, now: u64, running: bool) {
        let elapsed = now.saturating_sub(self.last);
        self.last = now;
        let (true, Some(p)) = (running, self.period()) else { return };
        let total = self.frac + elapsed;
        let counts = total / p;
        self.frac = total % p;
        if counts == 0 {
            return;
        }
        if counts <= self.tcnt as u64 {
            self.tcnt -= counts as u32;
        } else {
            let after = counts - self.tcnt as u64 - 1;
            self.tcnt = self.tcor - (after % (self.tcor as u64 + 1)) as u32;
            self.tcr |= TCR_UNF;
        }
    }

    /// CPU cycles from the last sync to the next underflow.
    fn until_underflow(&self) -> Option<u64> {
        let p = self.period()?;
        Some((self.tcnt as u64 + 1) * p - self.frac)
    }
}

#[derive(Clone, Debug, Default)]
pub struct Tmu {
    pub tocr: u8,
    pub tstr: u8,
    pub ch: [TmuChannel; 3],
    pub tcpr2: u32,
}

impl Tmu {
    fn sync(&mut self, now: u64) {
        for (i, c) in self.ch.iter_mut().enumerate() {
            c.sync(now, self.tstr & (1 << i) != 0);
        }
    }
}

#[derive(Clone, Debug, Default)]
pub struct Intc {
    pub icr: u16,
    pub ipr: [u16; 3],
    /// The external interrupt level on IRL3-0, as a priority (0 = none, 15 = highest): Holly (M2).
    pub irl: u32,
}

/// A clock running from 2000-01-01 00:00:00 (a Saturday) at power-on, settable through the BCD
/// counters.
#[derive(Clone, Debug)]
pub struct Rtc {
    /// Seconds since 2000-01-01 at `base_cycle`.
    pub base_secs: u64,
    pub base_cycle: u64,
    pub rcr1: u8,
    pub rcr2: u8,
    pub alarm: [u8; 6],
    /// Counter writes made while stopped, applied on the next read (seconds, min, hour, day, month,
    /// year, weekday).
    pending: Option<[u32; 7]>,
}

impl Default for Rtc {
    fn default() -> Self {
        Rtc { base_secs: 0, base_cycle: 0, rcr1: 0, rcr2: 0x09, alarm: [0; 6], pending: None }
    }
}

fn bcd(v: u32) -> u32 {
    ((v / 10) << 4) | (v % 10)
}
fn from_bcd(v: u32) -> u32 {
    (v >> 4) * 10 + (v & 0xF)
}
fn leap(y: u32) -> bool {
    (y.is_multiple_of(4) && !y.is_multiple_of(100)) || y.is_multiple_of(400)
}
fn month_days(y: u32, m: u32) -> u32 {
    [31, if leap(y) { 29 } else { 28 }, 31, 30, 31, 30, 31, 31, 30, 31, 30, 31][(m - 1) as usize]
}

impl Rtc {
    fn running(&self) -> bool {
        self.rcr2 & 1 != 0
    }
    fn secs(&self, now: u64) -> (u64, u64) {
        if !self.running() {
            return (self.base_secs, 0);
        }
        let el = now.saturating_sub(self.base_cycle);
        (self.base_secs + el / CPU_HZ, el % CPU_HZ)
    }
    /// (sec, min, hour, weekday, day, month, year)
    fn fields(&self, now: u64) -> [u32; 7] {
        let (s, _) = self.secs(now);
        let mut days = (s / 86400) as u32;
        let rem = (s % 86400) as u32;
        let weekday = (days + 6) % 7; // 2000-01-01 was a Saturday (6)
        let mut y = 2000;
        while days >= if leap(y) { 366 } else { 365 } {
            days -= if leap(y) { 366 } else { 365 };
            y += 1;
        }
        let mut m = 1;
        while days >= month_days(y, m) {
            days -= month_days(y, m);
            m += 1;
        }
        [rem % 60, rem / 60 % 60, rem / 3600, weekday, days + 1, m, y]
    }
    fn set_fields(&mut self, now: u64, f: [u32; 7]) {
        let [sec, min, hour, _wd, day, month, year] = f;
        let mut days = 0u64;
        for y in 2000..year.max(2000) {
            days += if leap(y) { 366 } else { 365 };
        }
        for m in 1..month.clamp(1, 12) {
            days += month_days(year.max(2000), m) as u64;
        }
        days += day.max(1) as u64 - 1;
        self.base_secs = days * 86400 + hour as u64 * 3600 + min as u64 * 60 + sec as u64;
        self.base_cycle = now;
    }
    fn read(&self, off: u32, now: u64) -> u32 {
        let f = self.fields(now);
        match off {
            0x00 => ((self.secs(now).1 * 128 / CPU_HZ) & 0x7F) as u32, // R64CNT: the 128 Hz divider
            0x04 => bcd(f[0]),
            0x08 => bcd(f[1]),
            0x0C => bcd(f[2]),
            0x10 => f[3],
            0x14 => bcd(f[4]),
            0x18 => bcd(f[5]),
            0x1C => bcd(f[6] % 100) | (bcd(f[6] / 100) << 8),
            0x20..=0x34 => self.alarm[((off - 0x20) / 4) as usize] as u32,
            0x38 => self.rcr1 as u32,
            0x3C => self.rcr2 as u32,
            _ => 0,
        }
    }
    fn write(&mut self, off: u32, v: u32, now: u64) {
        let field = match off {
            0x04 => Some(0),
            0x08 => Some(1),
            0x0C => Some(2),
            0x10 => Some(3),
            0x14 => Some(4),
            0x18 => Some(5),
            0x1C => Some(6),
            _ => None,
        };
        if let Some(i) = field {
            let mut f = self.pending.unwrap_or_else(|| self.fields(now));
            f[i] = match i {
                3 => v & 7,
                6 => from_bcd(v & 0xFF) + 100 * from_bcd((v >> 8) & 0xFF),
                _ => from_bcd(v & 0xFF),
            };
            self.set_fields(now, f);
            self.pending = Some(f);
            return;
        }
        match off {
            0x20..=0x34 => self.alarm[((off - 0x20) / 4) as usize] = v as u8,
            0x38 => self.rcr1 = v as u8,
            0x3C => {
                // START (bit 0): freeze or resume at the current time; RESET (bit 1) clears the divider.
                let (s, _) = self.secs(now);
                self.base_secs = s;
                self.base_cycle = now;
                self.rcr2 = (v as u8) & !2;
                self.pending = None;
            }
            _ => {}
        }
    }
}

#[derive(Clone, Debug, Default)]
pub struct DmaChannel {
    pub sar: u32,
    pub dar: u32,
    pub dmatcr: u32,
    pub chcr: u32,
}

#[derive(Clone, Debug, Default)]
pub struct Dmac {
    pub ch: [DmaChannel; 4],
    pub dmaor: u32,
}

const CHCR_DE: u32 = 1;
const CHCR_TE: u32 = 2;
const CHCR_IE: u32 = 4;

impl Dmac {
    /// A channel that should run now under auto-request (14.3: DE, DME, no TE/NMIF/AE; RS = 0100,
    /// 0101 or 0110).
    pub fn ready(&self, i: usize) -> bool {
        let c = &self.ch[i];
        let rs = (c.chcr >> 8) & 0xF;
        c.chcr & (CHCR_DE | CHCR_TE) == CHCR_DE && self.dmaor & 7 == 1 && matches!(rs, 4..=6)
    }
}

pub struct OnChip {
    /// The CPU cycle count the machine has reached (set before each instruction).
    pub now: u64,
    /// The next cycle `service` has something to do at.
    pub next_event: u64,
    pub tmu: Tmu,
    pub intc: Intc,
    pub rtc: Rtc,
    pub dmac: Dmac,
    /// SCSCR2's TIE (the SCIF transmit-empty interrupt; TDFE is always set).
    pub scif_tie: bool,
    /// The highest pending interrupt as (level, INTEVT code), kept current by `refresh`.
    pub pending: Option<(u32, u32)>,
    /// Registers of modules not modelled (CPG, BSC, UBC, SCI, WDT, the rest of the SCIF).
    pub regs: HashMap<u32, u32>,
}

impl Default for OnChip {
    fn default() -> Self {
        let mut o = OnChip {
            now: 0,
            next_event: u64::MAX,
            tmu: Tmu::default(),
            intc: Intc::default(),
            rtc: Rtc::default(),
            dmac: Dmac::default(),
            scif_tie: false,
            pending: None,
            regs: HashMap::new(),
        };
        o.refresh();
        o
    }
}

impl OnChip {
    /// Brings the timers to `now`, recomputes the pending interrupt and the next event.
    pub fn service(&mut self) {
        self.tmu.sync(self.now);
        self.refresh();
    }

    /// Recomputes `pending` (table 19.5's order breaks ties) and `next_event`.
    pub fn refresh(&mut self) {
        let mut best: Option<(u32, u32)> = None;
        let mut offer = |level: u32, code: u32| {
            if level > 0 && best.is_none_or(|(l, _)| level > l) {
                best = Some((level, code));
            }
        };
        if self.intc.irl > 0 {
            offer(self.intc.irl, 0x200 + 0x20 * (15 - self.intc.irl));
        }
        let [ipra, _iprb, iprc] = self.intc.ipr;
        for (i, c) in self.tmu.ch.iter().enumerate() {
            if c.tcr & (TCR_UNF | TCR_UNIE) == TCR_UNF | TCR_UNIE {
                offer(((ipra >> (12 - 4 * i)) & 0xF) as u32, 0x400 + 0x20 * i as u32);
            }
        }
        for (i, c) in self.dmac.ch.iter().enumerate() {
            if c.chcr & (CHCR_TE | CHCR_IE) == CHCR_TE | CHCR_IE {
                offer(((iprc >> 8) & 0xF) as u32, 0x640 + 0x20 * i as u32);
            }
        }
        if self.scif_tie {
            offer(((iprc >> 4) & 0xF) as u32, 0x760);
        }
        self.pending = best;
        let mut next = u64::MAX;
        for (i, c) in self.tmu.ch.iter().enumerate() {
            if self.tmu.tstr & (1 << i) != 0
                && c.tcr & TCR_UNIE != 0
                && let Some(d) = c.until_underflow()
            {
                next = next.min(c.last + d);
            }
        }
        self.next_event = next;
    }

    /// Reads a register of the TMU, INTC or RTC (others: the plain register file).
    pub fn read(&mut self, a: u32) -> u32 {
        match a & 0xFFFF_0000 {
            0xFFD8_0000 => {
                self.tmu.sync(self.now);
                let off = a - TMU_BASE;
                match off {
                    0x00 => self.tmu.tocr as u32,
                    0x04 => self.tmu.tstr as u32,
                    0x08..=0x2B => {
                        let c = &self.tmu.ch[((off - 0x08) / 12) as usize];
                        match (off - 0x08) % 12 {
                            0 => c.tcor,
                            4 => c.tcnt,
                            _ => c.tcr as u32,
                        }
                    }
                    0x2C => self.tmu.tcpr2,
                    _ => 0,
                }
            }
            0xFFD0_0000 => match a - INTC_BASE {
                0x00 => self.intc.icr as u32,
                o @ (0x04 | 0x08 | 0x0C) => self.intc.ipr[(o / 4 - 1) as usize] as u32,
                _ => 0,
            },
            0xFFC8_0000 => self.rtc.read(a - RTC_BASE, self.now),
            0xFFA0_0000 => {
                let off = a - DMAC_BASE;
                if off == 0x40 {
                    return self.dmac.dmaor;
                }
                match self.dmac.ch.get((off / 16) as usize) {
                    Some(c) if off < 0x40 => match off % 16 {
                        0 => c.sar,
                        4 => c.dar,
                        8 => c.dmatcr,
                        _ => c.chcr,
                    },
                    _ => 0,
                }
            }
            _ => self.regs.get(&a).copied().unwrap_or(0),
        }
    }

    /// Writes a register; returns the DMA channel to run now, if the write started one.
    pub fn write(&mut self, a: u32, v: u32) -> Option<usize> {
        let mut start = None;
        match a & 0xFFFF_0000 {
            0xFFD8_0000 => {
                self.tmu.sync(self.now);
                let off = a - TMU_BASE;
                match off {
                    0x00 => self.tmu.tocr = v as u8 & 1,
                    0x04 => self.tmu.tstr = v as u8 & 7,
                    0x08..=0x2B => {
                        let c = &mut self.tmu.ch[((off - 0x08) / 12) as usize];
                        match (off - 0x08) % 12 {
                            0 => c.tcor = v,
                            4 => {
                                c.tcnt = v;
                                c.frac = 0;
                            }
                            _ => {
                                // UNF (and ICPF) only clear: written 0 after reading 1.
                                let keep = c.tcr & (v as u16) & 0x300;
                                c.tcr = (v as u16 & !0x300) | keep;
                            }
                        }
                    }
                    _ => {}
                }
            }
            0xFFD0_0000 => match a - INTC_BASE {
                0x00 => self.intc.icr = v as u16,
                o @ (0x04 | 0x08 | 0x0C) => self.intc.ipr[(o / 4 - 1) as usize] = v as u16,
                _ => {}
            },
            0xFFC8_0000 => self.rtc.write(a - RTC_BASE, v, self.now),
            0xFFA0_0000 => {
                let off = a - DMAC_BASE;
                if off == 0x40 {
                    // AE and NMIF only clear.
                    let keep = self.dmac.dmaor & v & 6;
                    self.dmac.dmaor = (v & !6) | keep;
                    start = (0..4).find(|&i| self.dmac.ready(i));
                } else if off < 0x40 {
                    let i = (off / 16) as usize;
                    let c = &mut self.dmac.ch[i];
                    match off % 16 {
                        0 => c.sar = v,
                        4 => c.dar = v,
                        8 => c.dmatcr = v & 0x00FF_FFFF,
                        _ => {
                            let keep = c.chcr & v & CHCR_TE;
                            c.chcr = (v & !CHCR_TE) | keep;
                            if self.dmac.ready(i) {
                                start = Some(i);
                            }
                        }
                    }
                }
            }
            _ => {
                self.regs.insert(a, v);
            }
        }
        self.refresh();
        start
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tmu_counts_down_reloads_and_flags_underflow() {
        let mut o = OnChip::default();
        o.write(TMU_BASE + 0x08, 9); // TCOR0
        o.write(TMU_BASE + 0x0C, 2); // TCNT0
        o.write(TMU_BASE + 0x10, TCR_UNIE as u32); // TCR0: P/4, UNIE
        o.write(TMU_BASE + 0x04, 1); // start
        let p = 4 * PCLK_DIV;
        o.now = 2 * p;
        assert_eq!(o.read(TMU_BASE + 0x0C), 0);
        assert_eq!(o.pending, None);
        o.now = 3 * p; // the underflow: TCNT = TCOR
        o.service();
        assert_eq!(o.read(TMU_BASE + 0x0C), 9);
        assert!(o.read(TMU_BASE + 0x10) & TCR_UNF as u32 != 0);
        // IPRA's TMU0 field is 0: no interrupt until a level is set
        assert_eq!(o.pending, None);
        o.write(INTC_BASE + 0x04, 0x5000);
        assert_eq!(o.pending, Some((5, 0x400)));
        // clearing UNF drops it
        o.write(TMU_BASE + 0x10, TCR_UNIE as u32);
        assert_eq!(o.pending, None);
    }

    #[test]
    fn tmu_next_event_is_the_next_underflow() {
        let mut o = OnChip::default();
        o.write(TMU_BASE + 0x0C, 99);
        o.write(TMU_BASE + 0x10, TCR_UNIE as u32 | 1); // P/16
        o.write(TMU_BASE + 0x04, 1);
        assert_eq!(o.next_event, 100 * 16 * PCLK_DIV);
    }

    #[test]
    fn rtc_counts_seconds_in_bcd() {
        let mut o = OnChip { now: 61 * CPU_HZ, ..OnChip::default() };
        assert_eq!(o.read(RTC_BASE + 0x04), 0x01); // seconds
        assert_eq!(o.read(RTC_BASE + 0x08), 0x01); // minutes
        assert_eq!(o.read(RTC_BASE + 0x1C), 0x2000); // year
        o.write(RTC_BASE + 0x1C, 0x2001);
        assert_eq!(o.read(RTC_BASE + 0x1C), 0x2001);
    }
}

// Save states (crate::state): the machine's fields in a fixed order; diagnostics are not kept.
crate::fields!(TmuChannel { tcor, tcnt, tcr, last, frac });
crate::fields!(Tmu { tocr, tstr, ch, tcpr2 });
crate::fields!(Intc { icr, ipr, irl });
crate::fields!(Rtc { base_secs, base_cycle, rcr1, rcr2, alarm, pending });
crate::fields!(DmaChannel { sar, dar, dmatcr, chcr });
crate::fields!(Dmac { ch, dmaor });
crate::fields!(OnChip { now, next_event, tmu, intc, rtc, dmac, scif_tie, pending, regs });
