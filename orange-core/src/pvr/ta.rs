//! The tile accelerator's input (area 4): 32-byte packets as titles send them, with the store queues
//! or the CPU.
//!
//! **Observed from the exit titles (2026-10-18/19); no allowed source documents the format:**
//! - Titles write A05F8144h = 80000000h, then read it back; **hypothesis:** bit 31 starts a list
//!   initialisation and clears when it is done (ours: at once).
//! - RE:CV's packets, once its sound driver runs: after each list initialisation, one packet with
//!   word 0 = 80000000h and one with word 0 = 0, eight times. **Hypothesis:** the top three bits of
//!   word 0 are the packet's kind, kind 4 is a list's global parameters with the list's number in
//!   bits 26-24 (here 0), and kind 0 ends the current list.
//! - **Hypothesis (list-end bits):** ending list n raises Holly status bit 7 + n for n = 0-3 and
//!   bit 21 for n = 4. Evidence: RE:CV's level-6 mask (6930h = 002807ECh) enables exactly bits 7-10
//!   and 21 beside the raster bits, five bits for five lists; and RE:CV, once past its sound-driver
//!   wait, sends an empty list 0 and waits without ever starting a render. An earlier try (bit 7 +
//!   list for every list) was backed out when RE:CV, still stuck before this point, never cleared
//!   it; `the_list_end_bit_hypothesis_is_pinned` pins this one until a title shows otherwise.
//!
//! Every packet is kept in `packets` for the reference renderer to come.

pub const TA_LIST_INIT: u32 = 0x005F_8144;

/// The Holly status bit ending list `n` raises (hypothesis, above).
pub fn list_end_bit(n: u32) -> u32 {
    match n {
        0..=3 => 1 << (7 + n),
        4 => 1 << 21,
        _ => 0,
    }
}

#[derive(Clone, Debug, Default)]
pub struct Ta {
    /// The words of the packet being received.
    pending: Vec<u32>,
    /// Every complete packet since the last list initialisation.
    pub packets: Vec<[u32; 8]>,
    /// The list the last global parameters opened (hypothesis: word 0 bits 26-24).
    list: Option<u32>,
}

impl Ta {
    /// Takes a word written into area 4. Returns the Holly status bits a completed packet raises.
    pub fn write(&mut self, v: u32) -> u32 {
        self.pending.push(v);
        if self.pending.len() < 8 {
            return 0;
        }
        let mut p = [0u32; 8];
        p.copy_from_slice(&self.pending);
        self.pending.clear();
        self.packets.push(p);
        match p[0] >> 29 {
            4 => {
                self.list.get_or_insert(p[0] >> 24 & 7);
                0
            }
            0 => self.list.take().map_or(0, list_end_bit),
            _ => 0,
        }
    }

    /// A list initialisation (TA_LIST_INIT bit 31): a new frame's packets.
    pub fn list_init(&mut self) {
        self.pending.clear();
        self.packets.clear();
        self.list = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_list_end_bit_hypothesis_is_pinned() {
        // the words RE:CV sends (observed): list 0's global parameters, then the end of the list
        let mut ta = Ta::default();
        let words = [0x8000_0000, 0, 0x0080_0400, 0, !0, !0, !0, !0];
        let raised: u32 = words.iter().map(|&w| ta.write(w)).sum();
        assert_eq!(raised, 0);
        let mut end = words;
        end[0] = 0;
        let raised: u32 = end.iter().map(|&w| ta.write(w)).sum();
        assert_eq!(raised, 1 << 7, "list 0 ends: bit 7");
        assert_eq!(ta.packets.len(), 2);
        // an end with no list open raises nothing
        let raised: u32 = end.iter().map(|&w| ta.write(w)).sum();
        assert_eq!(raised, 0);
        assert_eq!((list_end_bit(3), list_end_bit(4), list_end_bit(5)), (1 << 10, 1 << 21, 0));
    }
}
