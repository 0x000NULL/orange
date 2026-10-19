//! The tile accelerator's input (area 4): 32-byte packets as titles send them, with the store queues
//! or the CPU.
//!
//! **Observed from the exit titles (2026-10-18); no allowed source documents the format:**
//! - Titles write A05F8144h = 80000000h, then read it back; **hypothesis:** bit 31 starts a list
//!   initialisation and clears when it is done (ours: at once).
//! - RE:CV's first packets: word 0 = 80000000h or 00000000h, word 2 = 00800400h, words 4-7 FFh.
//!   **Hypothesis:** the top three bits of word 0 are the packet's kind, kind 0 ends a list, and
//!   bits 26-24 name the list. Which Holly status bit a list end raises is **not known yet**: bit
//!   7 + the list number was tried and RE:CV never cleared it (left pending it would keep a level-6
//!   interrupt asserted), so nothing is raised until a title shows which bit it waits for.
//!
//! Every packet is kept in `packets` for the reference renderer to come.

pub const TA_LIST_INIT: u32 = 0x005F_8144;

#[derive(Clone, Debug, Default)]
pub struct Ta {
    /// The words of the packet being received.
    pending: Vec<u32>,
    /// Every complete packet since the last list initialisation.
    pub packets: Vec<[u32; 8]>,
}

impl Ta {
    /// Takes a word written into area 4. Returns the Holly status bits a completed packet raises
    /// (none until the list-end bits are observed).
    pub fn write(&mut self, v: u32) -> u32 {
        self.pending.push(v);
        if self.pending.len() < 8 {
            return 0;
        }
        let mut p = [0u32; 8];
        p.copy_from_slice(&self.pending);
        self.pending.clear();
        self.packets.push(p);
        0
    }

    /// A list initialisation (TA_LIST_INIT bit 31): a new frame's packets.
    pub fn list_init(&mut self) {
        self.pending.clear();
        self.packets.clear();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn re_cv_first_packets_are_collected() {
        // the words RE:CV sends (observed): a kind-4 packet, then a kind-0 one
        let mut ta = Ta::default();
        let words = [0x8000_0000, 0, 0x0080_0400, 0, !0, !0, !0, !0];
        let raised: u32 = words.iter().map(|&w| ta.write(w)).sum();
        assert_eq!(raised, 0);
        let mut end = words;
        end[0] = 0;
        let raised: u32 = end.iter().map(|&w| ta.write(w)).sum();
        assert_eq!(raised, 0, "no status bit until one is observed");
        assert_eq!(ta.packets.len(), 2);
    }
}
