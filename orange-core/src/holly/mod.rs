//! Holly's interrupt controller: three status registers and nine masks that drive the SH-4's IRL
//! lines (SH7750 manual section 19: IRL3-0 as a priority level, INTEVT 200h + 20h x (15 - level)).
//!
//! **Everything here is observed or inferred from the exit titles (2026-10-18); no allowed source
//! documents Holly's interrupt registers (CLEAN-ROOM).**
//! - Status at 005F6900h, 6904h, 6908h; writing a 1 clears that bit (IP.BIN's licence code writes 8
//!   after polling bit 3 of 6900h; Soulcalibur writes FFFFFFFFh to 6900h and 6908h at start-up).
//! - Masks at 6910h-6918h, 6920h-6928h, 6930h-6938h: one group of three (one per status register)
//!   per IRL level. Titles write all nine to 0 at start-up and then set 6920h, 6930h and 6938h.
//!   **Hypothesis:** the groups are levels 2, 4 and 6 in address order.
//! - The raster events: pvr.html (Comstedt) says the two lines in A05F80CCh raise a raster event
//!   "which optionally causes an interrupt". **Hypothesis:** bit 3 of 6900h is the bottom line's event
//!   (the licence code waits for it once per frame; Soulcalibur unmasks it), bit 4 the top line's.

pub mod g2dma;

pub const STATUS_BASE: u32 = 0x005F_6900;
pub const MASK_BASE: u32 = 0x005F_6910;
pub const MASK_END: u32 = 0x005F_6938;

/// Status bits raised by the display's raster events (hypotheses, see above).
pub const IST_RASTER_BOTTOM: u32 = 1 << 3;
pub const IST_RASTER_TOP: u32 = 1 << 4;
/// The end of a channel-2 DMA. Determined by testing (2026-10-19): the last bit a title's level-6 mask
/// enables that fits, and its handler (8C1E8A0Eh) writes 00080000h to clear it once per DMA
/// (1025 clears for 1026 starts in 600 fields) while its state moves on (`bus::CH2_DMA_START`).
pub const IST_CH2_DMA_END: u32 = 1 << 19;
/// The end of a G2 DMA channel-0 transfer (**hypothesis**, determined by testing on a title, 2026-10-20:
/// with bit 15 raised at its channel-0 end, its level-4 handler clears it and starts the next
/// channel-0 transfer, ten in a chain; with 12, 13 it only clears, with 16, 17, 18 it clears and
/// writes 0 to channel 1's, 2's, 3's enable respectively (supporting 16-18 = channels 1-3's ends,
/// not adopted), and 14 it does not handle).
pub const IST_G2_CH0_END: u32 = 1 << 15;
/// The end of a render started by STARTRENDER (**hypothesis**, determined by testing on a title: the one bit
/// its level-6 mask enables that no handler had touched once renders started; with it raised its
/// handler at 8C1E891Ch writes 7 to 6900h once per render, clearing bits 0-2 together, and renders
/// rise from 40 to 247 in 600 fields). Which of bits 0-2 a real render raises is not known yet.
pub const IST_RENDER_DONE: u32 = 1 << 2;

/// The IRL level each mask group drives (hypothesis, see above).
const LEVELS: [u32; 3] = [2, 4, 6];

#[derive(Clone, Debug, Default)]
pub struct Holly {
    /// Normal, external and error status.
    pub status: [u32; 3],
    /// Masks by group (level) and status register.
    pub mask: [[u32; 3]; 3],
    /// Per bit of 005F6900h: times raised, and times a write cleared it while set (diagnostics).
    pub raised: [u64; 32],
    pub acked: [u64; 32],
    /// The event log (diagnostics, `--event-log`): (field, event) for fields in `log_window`.
    pub log: Option<Vec<(u64, String)>>,
    pub log_window: (u64, u64),
    /// The current field, for the log.
    pub log_field: u64,
}

impl Holly {
    pub fn owns(a: u32) -> bool {
        (STATUS_BASE..STATUS_BASE + 12).contains(&a) || (MASK_BASE..=MASK_END + 3).contains(&a)
    }

    pub fn read(&self, a: u32) -> u32 {
        let a = a & !3;
        if a < MASK_BASE {
            return self.status[((a - STATUS_BASE) / 4) as usize];
        }
        let (g, r) = Self::mask_slot(a);
        r.map_or(0, |r| self.mask[g][r])
    }

    pub fn write(&mut self, a: u32, v: u32) {
        let a = a & !3;
        if a < MASK_BASE {
            let r = ((a - STATUS_BASE) / 4) as usize;
            if r == 0 {
                for b in 0..32 {
                    if v & self.status[0] & 1 << b != 0 {
                        self.acked[b] += 1;
                    }
                }
                if v & self.status[0] != 0 {
                    self.note(format!("ack {:08X}", v & self.status[0]));
                }
            }
            self.status[r] &= !v;
            return;
        }
        if let (g, Some(r)) = Self::mask_slot(a) {
            if self.mask[g][r] != v {
                self.note(format!("mask {a:08X} = {v:08X}"));
            }
            self.mask[g][r] = v;
        }
    }

    /// (group, status register) of a mask address; 691Ch, 692Ch are not masks.
    fn mask_slot(a: u32) -> (usize, Option<usize>) {
        let off = a - MASK_BASE;
        let g = (off / 0x10) as usize;
        let r = (off % 0x10 / 4) as usize;
        (g.min(2), (r < 3).then_some(r))
    }

    /// Logs an event when the log is on and the field is in its window.
    pub fn note(&mut self, e: String) {
        let (f, (lo, hi)) = (self.log_field, self.log_window);
        if let Some(log) = self.log.as_mut()
            && (lo..=hi).contains(&f)
            && log.len() < 100_000
        {
            log.push((f, e));
        }
    }

    pub fn raise(&mut self, bits: u32) {
        if self.log.is_some() {
            self.note(format!("raise {bits:08X}"));
        }
        for b in 0..32 {
            if bits & 1 << b != 0 {
                self.raised[b] += 1;
            }
        }
        self.status[0] |= bits;
    }

    /// The highest IRL level with a pending, unmasked source (0 = none).
    pub fn irl(&self) -> u32 {
        let mut level = 0;
        for (g, lv) in LEVELS.iter().enumerate() {
            if (0..3).any(|r| self.status[r] & self.mask[g][r] != 0) {
                level = level.max(*lv);
            }
        }
        level
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn status_clears_by_writing_ones_and_masks_pick_the_level() {
        let mut h = Holly::default();
        h.raise(IST_RASTER_BOTTOM | IST_RASTER_TOP);
        assert_eq!(h.irl(), 0, "nothing unmasked");
        h.write(0x005F_6930, IST_RASTER_BOTTOM);
        assert_eq!(h.irl(), 6);
        h.write(0x005F_6920, IST_RASTER_TOP);
        assert_eq!(h.irl(), 6, "the higher level wins");
        h.write(STATUS_BASE, IST_RASTER_BOTTOM);
        assert_eq!((h.read(STATUS_BASE), h.irl()), (IST_RASTER_TOP, 4));
    }

    #[test]
    fn soulcalibur_masks_give_level_6_for_the_bottom_raster_event() {
        // Pins today's hypotheses (observed values from Soulcalibur, 2026-10-18) so a change to the
        // level order or the bit's meaning is deliberate: 6920h = 0007F000h, 6930h = 002807ECh,
        // 6938h = 0Eh, then the bottom raster event, then the handler's clear (writes 8).
        let mut h = Holly::default();
        h.write(0x005F_6920, 0x0007_F000);
        h.write(0x005F_6930, 0x0028_07EC);
        h.write(0x005F_6938, 0x0000_000E);
        assert_eq!(h.irl(), 0);
        h.raise(IST_RASTER_BOTTOM);
        assert_eq!(h.irl(), 6, "INTEVT 320h");
        h.write(STATUS_BASE, 8);
        assert_eq!(h.irl(), 0);
        h.raise(IST_RASTER_TOP);
        assert_eq!(h.irl(), 0, "the top event is masked by these values");
    }
}

// Save states (crate::state): the machine's fields in a fixed order; diagnostics are not kept.
crate::fields!(Holly { status, mask });
