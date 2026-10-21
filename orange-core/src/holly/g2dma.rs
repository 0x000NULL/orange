//! The G2 bus DMA: four channels that copy between system RAM and the G2 side (sound RAM).
//!
//! **Observed from the exit titles (2026-10-18); no allowed source documents these registers:**
//! channels at 005F7800h + 20h x n; +0 the G2 address (009F0000h, 00800000h: sound RAM), +4 the
//! system address (0CFF0000h, 0C4AEF80h), +8 the length in bytes (RE:CV writes 80008E60h: bit 31
//! set, 8E60h bytes), +Ch a direction (always 0 so far: system RAM to G2), +10h a mode (always 5),
//! +14h enable, +18h start: RE:CV writes 1 and polls it until it reads 0. +1Ch is written often
//! with 0 (purpose unknown). Ours copies at once on start and clears the start bit; the time a
//! transfer takes is not modelled. A channel-0 transfer's end raises Holly status bit 15
//! (`holly::IST_G2_CH0_END`, determined by testing); the other channels raise nothing yet.

pub const BASE: u32 = 0x005F_7800;
pub const END: u32 = BASE + 0x80;

#[derive(Clone, Debug, Default)]
pub struct G2Dma {
    pub regs: [[u32; 8]; 4],
    /// The first 64 register writes in order: (address, value) (diagnostics).
    pub log: Vec<(u32, u32)>,
}

/// A transfer to run: (channel, G2 address, system address, bytes).
pub type Transfer = (usize, u32, u32, u32);

impl G2Dma {
    pub fn owns(a: u32) -> bool {
        (BASE..END).contains(&a)
    }

    pub fn read(&self, a: u32) -> u32 {
        let (ch, r) = Self::slot(a);
        self.regs[ch][r]
    }

    /// Writes a register; returns the transfer a start bit set, if any.
    pub fn write(&mut self, a: u32, v: u32) -> Option<Transfer> {
        if self.log.len() < 64 {
            self.log.push((a & !3, v));
        }
        let (ch, r) = Self::slot(a);
        self.regs[ch][r] = v;
        let c = &mut self.regs[ch];
        if r == 6 && v & 1 != 0 && c[5] & 1 != 0 {
            c[6] = 0;
            if c[3] != 0 {
                return None; // the other direction is not observed yet
            }
            return Some((ch, c[0], c[1], c[2] & 0x7FFF_FFFF));
        }
        None
    }

    fn slot(a: u32) -> (usize, usize) {
        let off = (a & !3) - BASE;
        ((off / 0x20) as usize, (off % 0x20 / 4) as usize)
    }
}

// Save states (crate::state): the machine's fields in a fixed order; diagnostics are not kept.
crate::fields!(G2Dma { regs });
