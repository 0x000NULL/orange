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
//! - **The polygon parameters (determined by testing, 2026-10-19; hypotheses):** a title's polygon
//!   path is 10000000h-107FFFFFh (only kinds 0, 4 and 7 arrive there). A global packet (kind 4)
//!   opens a polygon type: word 0 holds the list (26-24) and, with bit 3 set, a texture (its word 3
//!   then carries a texture address, word 3 bits 20-0 x 8, which matches where the title writes its
//!   texture data through 11000000h + address). Words 1 and 2 are kept for the renderer. A vertex
//!   (kind 7) carries x, y and z as floats in words 1-3; bit 28 of word 0 ends a strip, and each
//!   strip is drawn as triangles (0,1,2), (1,2,3), .... Untextured vertices carry a packed ARGB
//!   colour in word 6; textured ones u and v as floats in words 4-5 and colours in words 6-7.
//!   Word-0 bit 2 admits the same layout (hypothesis, determined by testing; `parsed_type`).
//!   Global types whose vertices are 64 bytes (seen as continuation packets) are not parsed yet:
//!   their vertices are counted in `skipped`, not drawn.
//!
//! Every packet is kept in `packets`, and the parsed polygons in `polys`.

pub const TA_LIST_INIT: u32 = 0x005F_8144;

/// One vertex as the TA received it (hypothesis, above).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Vertex {
    pub x: f32,
    pub y: f32,
    pub z: f32,
    pub u: f32,
    pub v: f32,
    /// ARGB.
    pub base: u32,
    pub offset: u32,
}

/// One polygon type (a global packet) and the strips sent with it.
#[derive(Clone, Debug, Default)]
pub struct Poly {
    pub list: u32,
    /// Global packet words 0-3 (word 3 = the texture word when textured).
    pub words: [u32; 4],
    pub textured: bool,
    pub strips: Vec<Vec<Vertex>>,
}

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
    /// The polygons received since the last list initialisation.
    pub polys: Vec<Poly>,
    /// The strip being received.
    strip: Vec<Vertex>,
    /// Vertices of polygon types not parsed yet (see the module notes).
    pub skipped: u64,
}

/// Word-0 bits of a global packet whose vertex layout has been observed (32-byte vertices):
/// RE:CV's 828C0002h and 828C000Ah differ only in bit 3 (the texture). **Hypothesis (2026-10-20,
/// adopted): bit 2 admits the same 32-byte vertex layout, determined by testing with word 0 =
/// 828C000Eh** (its vertices carry x, y, z in words 1-3, u, v floats in 4-5, a colour in 6 and 0
/// in 7, as the parsed textured layout does); what bit 2 means is not known. Anything with other
/// low bits (0-7 beside 1, 2 and 3) is not parsed yet.
fn parsed_type(w0: u32) -> bool {
    w0 & 0xF1 == 0
}

impl Ta {
    fn vertex(&mut self, p: &[u32; 8]) {
        let Some(poly) = self.polys.last() else { return };
        if !parsed_type(poly.words[0]) {
            self.skipped += 1;
            return;
        }
        let f = f32::from_bits;
        let v = if poly.textured {
            Vertex { x: f(p[1]), y: f(p[2]), z: f(p[3]), u: f(p[4]), v: f(p[5]), base: p[6], offset: p[7] }
        } else {
            Vertex { x: f(p[1]), y: f(p[2]), z: f(p[3]), base: p[6], ..Default::default() }
        };
        self.strip.push(v);
        if p[0] & 1 << 28 != 0 {
            let s = std::mem::take(&mut self.strip);
            if let Some(poly) = self.polys.last_mut() {
                poly.strips.push(s);
            }
        }
    }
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
                let list = *self.list.get_or_insert(p[0] >> 24 & 7);
                self.strip.clear();
                self.polys.push(Poly { list, words: [p[0], p[1], p[2], p[3]], textured: p[0] & 8 != 0, strips: Vec::new() });
                0
            }
            7 => {
                self.vertex(&p);
                0
            }
            0 => {
                self.strip.clear();
                self.list.take().map_or(0, list_end_bit)
            }
            _ => 0,
        }
    }

    /// A list initialisation (TA_LIST_INIT bit 31): a new frame's packets.
    pub fn list_init(&mut self) {
        self.pending.clear();
        self.packets.clear();
        self.list = None;
        self.polys.clear();
        self.strip.clear();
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

    fn send(ta: &mut Ta, p: [u32; 8]) {
        for w in p {
            ta.write(w);
        }
    }

    fn vtx(end: bool, x: f32, y: f32, z: f32, argb: u32) -> [u32; 8] {
        let w0 = if end { 0xF000_0000 } else { 0xE000_0000 };
        [w0, x.to_bits(), y.to_bits(), z.to_bits(), 0, 0, argb, 0]
    }

    #[test]
    fn a_strip_of_four_untextured_vertices() {
        // our own stream in the inferred format: list 0, untextured, one strip of 4
        let mut ta = Ta::default();
        send(&mut ta, [0x8080_0002, 0, 0, 0, 0, 0, 0, 0]);
        send(&mut ta, vtx(false, 0.0, 0.0, 1.0, 0xFF00_00FF));
        send(&mut ta, vtx(false, 10.0, 0.0, 1.0, 0xFF00_00FF));
        send(&mut ta, vtx(false, 0.0, 10.0, 1.0, 0xFF00_00FF));
        send(&mut ta, vtx(true, 10.0, 10.0, 1.0, 0xFF00_00FF));
        send(&mut ta, [0; 8]);
        assert_eq!(ta.polys.len(), 1);
        let p = &ta.polys[0];
        assert_eq!((p.list, p.textured, p.strips.len(), p.strips[0].len()), (0, false, 1, 4));
        assert_eq!((p.strips[0][3].x, p.strips[0][3].y, p.strips[0][3].base), (10.0, 10.0, 0xFF00_00FF));
    }

    #[test]
    fn textured_vertices_carry_uv_and_unknown_types_are_skipped() {
        let mut ta = Ta::default();
        send(&mut ta, [0x8280_000A, 0, 0, 0x2808_1000, 0, 0, 0, 0]);
        send(&mut ta, [0xF000_0000, 1f32.to_bits(), 2f32.to_bits(), 1f32.to_bits(), 0.5f32.to_bits(), 0.25f32.to_bits(), !0, 0]);
        let p = &ta.polys[0];
        assert_eq!((p.list, p.textured, p.strips[0][0].u, p.strips[0][0].v), (2, true, 0.5, 0.25));
        // a type with other low bits: not parsed, counted
        send(&mut ta, [0x8280_0010, 0, 0, 0, 0, 0, 0, 0]);
        send(&mut ta, vtx(true, 0.0, 0.0, 1.0, 0));
        assert_eq!((ta.skipped, ta.polys[1].strips.len()), (1, 0));
    }

    #[test]
    fn bit_2_admits_the_same_textured_layout() {
        // Shenmue's word pattern (observed: word 0 828C000Eh) on our own data: a textured quad
        let mut ta = Ta::default();
        send(&mut ta, [0x828C_000E, 0, 0, 0x5000_1000, !0, !0, !0, !0]);
        let uv = [(0.0f32, 1.0f32), (1.0, 1.0), (0.0, 0.5), (1.0, 0.5)];
        for (i, (u, v)) in uv.into_iter().enumerate() {
            let w0 = if i == 3 { 0xF000_0000 } else { 0xE000_0000 };
            let (x, y) = ((i & 1) as f32 * 8.0, (i >> 1) as f32 * 4.0);
            send(&mut ta, [w0, x.to_bits(), y.to_bits(), 2f32.to_bits(), u.to_bits(), v.to_bits(), !0, 0]);
        }
        send(&mut ta, [0; 8]);
        let p = &ta.polys[0];
        assert_eq!((ta.skipped, p.list, p.textured, p.strips.len(), p.strips[0].len()), (0, 2, true, 1, 4));
        let s = &p.strips[0];
        assert_eq!((s[2].x, s[2].y, s[2].u, s[2].v, s[2].base), (0.0, 4.0, 0.0, 0.5, !0));
    }
}
