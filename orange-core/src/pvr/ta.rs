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
//! - **The vertex colour form (determined by testing, 2026-10-20; hypotheses,
//!   adopted):** word 0 bits 5-4 of a textured global select how its vertices carry colour (see
//!   `ColourForm`): 00 packed ARGB in word 6; 10 "intensity", a float in word 6 scaling the face
//!   colour the global carries as A, R, G, B floats in its words 4-7; 01 "float colour", a 64-byte
//!   vertex whose second 32 bytes (a packet whose word 0 is a float, not a kind) hold base A, R, G,
//!   B and offset A, R, G, B floats. 11 is not observed. Bit 7 changes no layout (SA2's 828C0028h
//!   and 808C00AAh), its meaning unknown. Words 6-7 of a float-colour vertex's first half (SA2:
//!   0.5774 = 1/sqrt 3, a unit-vector component) are unknown and unused. Other global types are
//!   not parsed yet: their vertices are counted in `skipped`, not drawn.
//! - **Colour form 11 and global bit 0 (determined by testing, 2026-10-20;
//!   hypotheses, pre-stated):** form 11 (808C00BEh, 808C00BCh, 808C003Eh, ...)
//!   is parsed as form 10: 32-byte vertices, word 6 a float scaling the face colour in the
//!   global's words 4-7, word 7 kept unused (an alternative, an earlier global's face colour
//!   reused, is recorded and not adopted). A kind-4 global with bit 0 set is 64 bytes: the next
//!   packet (its word 0 a float, e.g. 3F800000h, counted as kind 1 before) is its second half,
//!   eight floats taken as unknown and unused; its vertices follow the colour form as without
//!   bit 0, parsed for forms 10 and 11 only (where seen).
//! - **Bit 6 of a kind-4 global (determined by testing on list 1, 81000040h and 818C0040h,
//!   2026-10-20; hypothesis):** each vertex packet is a 64-byte triangle: x, y, z of A and B and
//!   C's x, then (the second half, its word 0 a float) C's y and z and six words repeating the
//!   global's (unused). Kept as one 3-vertex strip; list 1 is not drawn. Bit 6 outside list 1 is
//!   parsed the same way and counted (`bit6_other_lists`) for review.
//! - **Untextured sprites (determined by testing, A08C0001h, 2026-10-20):** the same 64-byte
//!   quad as textured ones, without u, v (the four words there, FF000000h, 0, 0, 0, unused); a
//!   sprite global's bit 0 does not make it 64 bytes (its meaning on sprites is unknown).
//! - **Sprites (determined by testing, 2026-10-20; hypotheses):** a kind-5 packet is a
//!   global like kind 4 and opens its list the same way (word 0 bits 26-24: Crazy Taxi's A0000009h
//!   list 0, A2000009h list 2); without that, list 0's end raised nothing and Crazy Taxi stopped
//!   starting renders. Word 4 is the quad's packed ARGB colour (FFFFFFFFh seen), word 5 kept as the
//!   offset. Each vertex packet after it is a 64-byte quad: x, y, z of corners A, B, C, then x, y of
//!   D (its z and u, v ours: A + C - B, a parallelogram), a word not used (unknown), then u, v of
//!   A, B and C as 16-bit halves (each the top half of a float, u high). Its second 32 bytes start
//!   with C's y, a float, not a kind.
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
    /// The same, per global packet word 0 (diagnostics).
    pub skipped_by: std::collections::BTreeMap<u32, u64>,
    /// Packets received per kind (word 0 bits 31-29; diagnostics, never cleared).
    pub kinds: [u64; 8],
    /// The current global's face colour (words 4-7 as A, R, G, B floats; intensity form only).
    face: [f32; 4],
    /// A float-colour vertex's first half, waiting for its second (and whether it ends a strip).
    half: Option<(Vertex, bool)>,
    /// A sprite quad's first 32 bytes (and whether the sprite is textured), waiting for its second.
    sprite_half: Option<([u32; 8], bool)>,
    /// A bit-6 triangle's first 32 bytes, waiting for its second.
    tri_half: Option<[u32; 8]>,
    /// Bit-6 triangles outside list 1 (never seen: to be reviewed; diagnostics).
    pub bit6_other_lists: u64,
    /// The current sprite global's colour (word 4) and offset (word 5).
    sprite_colour: (u32, u32),
    /// A global with bit 0 set: its second 32 bytes come next.
    global_half: bool,
    /// A short strip just ended, not degenerate: the next kind classifies it (row T3').
    short_pending: bool,
    /// 64-byte (bit-0) globals received, and those of colour form 00 or 01 (never seen: each
    /// one is to be reviewed, not silently consumed; diagnostics, never cleared).
    pub bit0_globals: u64,
    pub bit0_unreviewed: u64,
    /// The pvrtest TA census's row T1 (CLEAN-ROOM, pre-registered 2026-10-21; counts only, never
    /// cleared, no effect on parsing).
    pub framing: Framing,
}

/// List framing as the TA saw it (row T1): each should stay 0 if word 0's kind and list fields
/// mean what `pvr/ta.rs` records.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Framing {
    /// Globals opening a list whose number (word 0 bits 26-24) is outside 0-4.
    pub list_out_of_range: u64,
    /// Vertex packets (kind 7) with no list open.
    pub vertex_without_list: u64,
    /// Lists still open at the next list initialisation.
    pub unended: u64,
    /// Row T3' (pre-registered 2026-10-21): strips of fewer than 3 vertices, by length (1, 2).
    pub short: [u64; 2],
    /// Of those, 2-vertex strips with identical x, y and z (degenerate).
    pub short_degenerate: u64,
    /// The rest, by the kind of the packet right after the strip's ending vertex (0 and 4/5 are
    /// a truncated tail; anything else is unexplained).
    pub short_followed_by: [u64; 8],
    /// The rest, still pending at a list initialisation (unexplained).
    pub short_at_init: u64,
}

/// How a polygon type's vertices carry their colour: word 0 bits 5-4 (hypothesis, module notes).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ColourForm {
    /// 00: packed ARGB in word 6.
    Packed,
    /// 01: a 64-byte vertex, base and offset colours as floats in its second half.
    Float,
    /// 10: a float in word 6 times the global's face colour.
    Intensity,
}

/// Clamps four floats (A, R, G, B) to 0-1 and packs them as ARGB.
fn pack(c: [f32; 4]) -> u32 {
    c.iter().fold(0, |a, &v| a << 8 | (v.clamp(0.0, 1.0) * 255.0).round() as u32)
}

/// The colour form of a global's vertices, if its layout has been observed (`parsed_type` for
/// 00, bit 7 admitted; 01, 10 and 11 only seen textured, so only parsed textured; 11 as 10; bit 0
/// (a 64-byte global) only seen with 10 and 11).
pub fn colour_form(w0: u32) -> Option<ColourForm> {
    if w0 & 0x40 != 0 {
        return None;
    }
    let (textured, bit0) = (w0 & 8 != 0, w0 & 1 != 0);
    match w0 >> 4 & 3 {
        0 if !bit0 => parsed_type(w0 & !0x80).then_some(ColourForm::Packed),
        1 if textured && !bit0 => Some(ColourForm::Float),
        2 | 3 if textured => Some(ColourForm::Intensity),
        _ => None,
    }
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
        if poly.words[0] >> 29 == 5 {
            self.sprite_half = Some((*p, poly.textured));
            return;
        }
        if poly.words[0] & 0x40 != 0 {
            self.bit6_other_lists += (poly.list != 1) as u64;
            self.tri_half = Some(*p);
            return;
        }
        let Some(form) = colour_form(poly.words[0]) else {
            self.skipped += 1;
            *self.skipped_by.entry(poly.words[0]).or_default() += 1;
            return;
        };
        let f = f32::from_bits;
        let end = p[0] & 1 << 28 != 0;
        let mut v = if poly.textured {
            Vertex { x: f(p[1]), y: f(p[2]), z: f(p[3]), u: f(p[4]), v: f(p[5]), base: p[6], offset: p[7] }
        } else {
            Vertex { x: f(p[1]), y: f(p[2]), z: f(p[3]), base: p[6], ..Default::default() }
        };
        match form {
            ColourForm::Packed => {}
            ColourForm::Intensity => {
                let (i, [a, r, g, b]) = (f(p[6]), self.face);
                v.base = pack([a, r * i, g * i, b * i]);
                v.offset = 0;
            }
            ColourForm::Float => {
                self.half = Some((Vertex { base: 0, offset: 0, ..v }, end));
                return;
            }
        }
        self.push(v, end);
    }

    /// A float-colour vertex's second half: base and offset A, R, G, B.
    fn second_half(&mut self, mut v: Vertex, end: bool, p: &[u32; 8]) {
        let f = |i: usize| f32::from_bits(p[i]);
        v.base = pack([f(0), f(1), f(2), f(3)]);
        v.offset = pack([f(4), f(5), f(6), f(7)]);
        self.push(v, end);
    }

    /// A bit-6 triangle from its two halves, as one 3-vertex strip.
    fn triangle(&mut self, a: &[u32; 8], b: &[u32; 8]) {
        let f = f32::from_bits;
        let v = |x: u32, y: u32, z: u32| Vertex { x: f(x), y: f(y), z: f(z), ..Default::default() };
        self.strip.clear();
        for (i, c) in [v(a[1], a[2], a[3]), v(a[4], a[5], a[6]), v(a[7], b[0], b[1])].into_iter().enumerate() {
            self.push(c, i == 2);
        }
    }

    /// A sprite quad from its two halves, as one strip A, B, D, C.
    fn sprite(&mut self, a: &[u32; 8], b: &[u32; 8], textured: bool) {
        let f = f32::from_bits;
        let uv = |w: u32| if textured { [f(w & 0xFFFF_0000), f(w << 16)] } else { [0.0; 2] };
        let (base, offset) = self.sprite_colour;
        let corner = |p: [f32; 3], t: [f32; 2]| Vertex { x: p[0], y: p[1], z: p[2], u: t[0], v: t[1], base, offset };
        let (pa, pb, pc) = ([f(a[1]), f(a[2]), f(a[3])], [f(a[4]), f(a[5]), f(a[6])], [f(a[7]), f(b[0]), f(b[1])]);
        let (ta, tb, tc) = (uv(b[5]), uv(b[6]), uv(b[7]));
        let pd = [f(b[2]), f(b[3]), pa[2] + pc[2] - pb[2]];
        let td = [ta[0] + tc[0] - tb[0], ta[1] + tc[1] - tb[1]];
        self.strip.clear();
        for (i, v) in [corner(pa, ta), corner(pb, tb), corner(pd, td), corner(pc, tc)].into_iter().enumerate() {
            self.push(v, i == 3);
        }
    }

    fn push(&mut self, v: Vertex, end: bool) {
        self.strip.push(v);
        if end {
            let s = std::mem::take(&mut self.strip);
            if s.len() < 3 {
                self.framing.short[s.len() - 1] += 1;
                if s.len() == 2 && (s[0].x, s[0].y, s[0].z) == (s[1].x, s[1].y, s[1].z) {
                    self.framing.short_degenerate += 1;
                } else {
                    self.short_pending = true;
                }
            }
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
        if std::mem::take(&mut self.global_half) {
            // a 64-byte global's second half (bit 0): its word 0 is a float, not a kind
            return 0;
        }
        if let Some((first, textured)) = self.sprite_half.take() {
            // a sprite quad's second half: its word 0 is C's y, not a kind
            self.sprite(&first, &p, textured);
            return 0;
        }
        if let Some(first) = self.tri_half.take() {
            // a bit-6 triangle's second half: its word 0 is C's y, not a kind
            self.triangle(&first, &p);
            return 0;
        }
        if let Some((v, end)) = self.half.take() {
            // the second half of a 64-byte vertex: its word 0 is a float, not a kind
            self.second_half(v, end, &p);
            return 0;
        }
        self.kinds[(p[0] >> 29) as usize] += 1;
        if std::mem::take(&mut self.short_pending) {
            self.framing.short_followed_by[(p[0] >> 29) as usize] += 1;
        }
        match p[0] >> 29 {
            4 | 5 => {
                if self.list.is_none() && p[0] >> 24 & 7 > 4 {
                    self.framing.list_out_of_range += 1;
                }
                let list = *self.list.get_or_insert(p[0] >> 24 & 7);
                self.strip.clear();
                self.face = [p[4], p[5], p[6], p[7]].map(f32::from_bits);
                self.sprite_colour = (p[4], p[5]);
                self.global_half = p[0] >> 29 == 4 && p[0] & 1 != 0;
                if self.global_half {
                    self.bit0_globals += 1;
                    self.bit0_unreviewed += (p[0] >> 4 & 3 < 2) as u64;
                }
                self.polys.push(Poly { list, words: [p[0], p[1], p[2], p[3]], textured: p[0] & 8 != 0, strips: Vec::new() });
                0
            }
            7 => {
                self.framing.vertex_without_list += self.list.is_none() as u64;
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
        self.framing.unended += self.list.is_some() as u64;
        self.framing.short_at_init += std::mem::take(&mut self.short_pending) as u64;
        self.pending.clear();
        self.packets.clear();
        self.list = None;
        self.polys.clear();
        self.strip.clear();
        self.half = None;
        self.sprite_half = None;
        self.tri_half = None;
        self.global_half = false;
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
    fn the_framing_counts_flag_what_breaks_the_recorded_framing() {
        // our own stream: a clean list counts nothing; then a vertex with no list open, a list
        // numbered 5, and that list left open at the next initialisation count one each
        let mut ta = Ta::default();
        send(&mut ta, [0x8080_0002, 0, 0, 0, 0, 0, 0, 0]);
        send(&mut ta, vtx(true, 0.0, 0.0, 1.0, !0));
        send(&mut ta, [0; 8]);
        let t1 = |f: Framing| (f.list_out_of_range, f.vertex_without_list, f.unended);
        assert_eq!(t1(ta.framing), (0, 0, 0));
        send(&mut ta, vtx(true, 0.0, 0.0, 1.0, !0));
        send(&mut ta, [0x8580_0002, 0, 0, 0, 0, 0, 0, 0]);
        ta.list_init();
        assert_eq!(t1(ta.framing), (1, 1, 1));
    }

    #[test]
    fn short_strips_are_classed_by_what_follows_them() {
        // our own stream: a 1-vertex strip then a vertex (unexplained, kind 7), a degenerate
        // 2-vertex strip, a 2-vertex strip then the list's end (a tail), and a 1-vertex strip
        // left at the list initialisation
        let mut ta = Ta::default();
        send(&mut ta, [0x8080_0002, 0, 0, 0, 0, 0, 0, 0]);
        send(&mut ta, vtx(true, 0.0, 0.0, 1.0, !0));
        send(&mut ta, vtx(false, 1.0, 1.0, 1.0, !0));
        send(&mut ta, vtx(true, 1.0, 1.0, 1.0, !0));
        send(&mut ta, vtx(false, 1.0, 1.0, 1.0, !0));
        send(&mut ta, vtx(true, 2.0, 1.0, 1.0, !0));
        send(&mut ta, [0; 8]);
        send(&mut ta, [0x8080_0002, 0, 0, 0, 0, 0, 0, 0]);
        send(&mut ta, vtx(true, 0.0, 0.0, 1.0, !0));
        ta.list_init();
        let f = ta.framing;
        assert_eq!((f.short, f.short_degenerate, f.short_followed_by, f.short_at_init), ([2, 2], 1, [1, 0, 0, 0, 0, 0, 0, 1], 1));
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
    fn the_intensity_form_scales_the_face_colour() {
        // SA2's word pattern (observed: 828C0028h, 808C00AAh) on our own data: face colour in the
        // global's words 4-7, an intensity in vertex word 6
        let fl = |v: f32| v.to_bits();
        for w0 in [0x828C_0028, 0x808C_00AA] {
            let mut ta = Ta::default();
            send(&mut ta, [w0, 0, 0, 0x0000_1000, fl(1.0), fl(0.5), fl(1.0), fl(0.25)]);
            send(&mut ta, [0xF000_0000, fl(1.0), fl(2.0), fl(1.0), fl(0.5), fl(0.75), fl(0.5), !0]);
            let p = &ta.polys[0];
            assert_eq!((ta.skipped, p.strips.len()), (0, 1), "{w0:08X}");
            let v = p.strips[0][0];
            // A 1.0, R 0.5 x 0.5, G 1.0 x 0.5, B 0.25 x 0.5
            assert_eq!((v.u, v.v, v.base), (0.5, 0.75, 0xFF_40_80_20), "{w0:08X}");
        }
    }

    #[test]
    fn the_float_form_takes_a_second_half_whatever_its_word_0() {
        // SA2's word pattern (observed: 808C009Ah): every vertex packet is followed by 32 bytes of
        // base and offset A, R, G, B floats; here two second halves start with a negative float,
        // which read as a kind would open a global (kind 4) or a vertex (kind 7)
        let fl = |v: f32| v.to_bits();
        let mut ta = Ta::default();
        send(&mut ta, [0x808C_009A, 0, 0, 0x0000_1000, 0, 0, 0, 0]);
        for (i, a) in [(0, -0.5f32), (1, -1.0e30), (2, 1.0)] {
            let w0 = if i == 2 { 0xF000_0000 } else { 0xE000_0000 };
            send(&mut ta, [w0, fl(i as f32), fl(1.0), fl(1.0), fl(0.25), fl(0.5), fl(0.5774), fl(0.5774)]);
            send(&mut ta, [fl(a), fl(1.0), fl(0.5), fl(0.0), fl(0.0), fl(-0.87), fl(2.0), fl(0.0)]);
        }
        send(&mut ta, [0; 8]);
        assert_eq!((ta.polys.len(), ta.skipped), (1, 0));
        let s = &ta.polys[0].strips;
        assert_eq!((s.len(), s[0].len()), (1, 3));
        assert_eq!((s[0][1].x, s[0][1].u, s[0][1].v), (1.0, 0.25, 0.5));
        // clamped: A below 0 -> 0, offset R -0.87 -> 0, offset G 2.0 -> 1
        assert_eq!((s[0][0].base, s[0][2].base, s[0][2].offset), (0x00_FF_80_00, 0xFF_FF_80_00, 0x00_00_FF_00));
        assert_eq!(ta.kinds[4], 1, "the second halves are not counted as kinds");
    }

    #[test]
    fn a_sprite_global_opens_its_list_and_its_quads_take_64_bytes() {
        // Crazy Taxi's word pattern (observed: A0000009h, list 0) on our own data; the second
        // half starts with C's y = 0.0, which read as a kind would end the list
        let fl = |v: f32| v.to_bits();
        let half = |u: f32, v: f32| fl(u) & 0xFFFF_0000 | fl(v) >> 16;
        let mut ta = Ta::default();
        send(&mut ta, [0xA000_0009, 0x8000_0000, 0, 0x1408_0010, 0xFF80_4020, 0, 0, 0]);
        // A (10,16), B (26,16), C (26,0), D (10,0): C's y is 0.0
        send(&mut ta, [0xF000_0000, fl(10.0), fl(16.0), fl(2.0), fl(26.0), fl(16.0), fl(2.0), fl(26.0)]);
        send(&mut ta, [fl(0.0), fl(2.0), fl(10.0), fl(0.0), 0x4C4C_4C4C, half(0.0, 0.5), half(1.0, 0.5), half(1.0, 0.75)]);
        let raised: u32 = [0u32; 8].iter().map(|&w| ta.write(w)).sum();
        assert_eq!(raised, 1 << 7, "list 0's end, raised once");
        assert_eq!((ta.polys.len(), ta.skipped, ta.kinds[5], ta.kinds[0]), (1, 0, 1, 1));
        let s = &ta.polys[0].strips;
        assert_eq!((ta.polys[0].list, ta.polys[0].textured, s.len(), s[0].len()), (0, true, 1, 4));
        let xy: Vec<_> = s[0].iter().map(|v| (v.x, v.y, v.u, v.v, v.base)).collect();
        assert_eq!(
            xy,
            [
                (10.0, 16.0, 0.0, 0.5, 0xFF80_4020),
                (26.0, 16.0, 1.0, 0.5, 0xFF80_4020),
                (10.0, 0.0, 0.0, 0.75, 0xFF80_4020),
                (26.0, 0.0, 1.0, 0.75, 0xFF80_4020)
            ]
        );
    }

    #[test]
    fn form_11_reads_as_form_10_and_bit_0_globals_take_64_bytes() {
        // Crazy Taxi's word patterns (observed: 808C00BEh; 808C00AFh with its float-led second
        // half) on our own data
        let fl = |v: f32| v.to_bits();
        let mut ta = Ta::default();
        send(&mut ta, [0x808C_00BE, 0, 0, 0x0000_1000, fl(1.0), fl(0.5), fl(1.0), fl(0.25)]);
        send(&mut ta, [0xF000_0000, fl(1.0), fl(2.0), fl(1.0), fl(0.5), fl(0.75), fl(0.5), 0]);
        // bit 0: the second half's word 0 is 0.0 here, which read as a kind would end the list
        send(&mut ta, [0x808C_00AF, 0, 0, 0x0000_1000, fl(1.0), fl(1.0), fl(1.0), fl(1.0)]);
        send(&mut ta, [fl(0.0), fl(0.2), fl(0.2), fl(0.2), 0, fl(1.0), fl(1.0), fl(1.0)]);
        send(&mut ta, [0xF000_0000, fl(3.0), fl(4.0), fl(1.0), 0, 1, fl(1.0), 0]);
        let raised: u32 = [0u32; 8].iter().map(|&w| ta.write(w)).sum();
        assert_eq!(raised, 1 << 7, "list 0 ends once, at the real end");
        assert_eq!((ta.polys.len(), ta.skipped, ta.kinds[0]), (2, 0, 1));
        assert_eq!(ta.polys[0].strips[0][0].base, 0xFF_40_80_20, "form 11 as form 10: face x 0.5");
        let v = ta.polys[1].strips[0][0];
        assert_eq!((v.x, v.y, v.base), (3.0, 4.0, 0xFF_FF_FF_FF), "bit 0: the vertex after the 64-byte global");
    }

    #[test]
    fn bit_6_triangles_take_64_bytes_and_untextured_sprites_parse() {
        // Crazy Taxi's list-1 pattern (observed: 81000040h) and Soulcalibur's untextured sprite
        // (observed: A08C0001h), on our own data; both second halves start with 0.0
        let fl = |v: f32| v.to_bits();
        let mut ta = Ta::default();
        send(&mut ta, [0x8100_0040, 0x2000_0000, 0, 0, 0, 0, 0, 0]);
        send(&mut ta, [!0, fl(1.0), fl(2.0), fl(3.0), fl(4.0), fl(5.0), fl(6.0), fl(7.0)]);
        send(&mut ta, [fl(0.0), fl(9.0), 0, 0, 0, 0, 0, 0]);
        let raised: u32 = [0u32; 8].iter().map(|&w| ta.write(w)).sum();
        assert_eq!(raised, 1 << 8, "list 1 ends once");
        let t = &ta.polys[0].strips[0];
        assert_eq!((t.len(), t[2].x, t[2].y, t[2].z), (3, 7.0, 0.0, 9.0));
        send(&mut ta, [0xA08C_0001, 0x8040_0000, 0, 0, 0xFF00_0000, 0, 0, 0]);
        send(&mut ta, [0xF000_0000, 0, 0, fl(2.0), fl(640.0), 0, fl(2.0), fl(640.0)]);
        send(&mut ta, [fl(480.0), fl(2.0), 0, fl(480.0), 0xFF00_0000, 0, 0, 0]);
        let raised: u32 = [0u32; 8].iter().map(|&w| ta.write(w)).sum();
        assert_eq!(raised, 1 << 7, "list 0 ends once");
        let q = &ta.polys[1].strips[0];
        assert_eq!((ta.skipped, ta.bit6_other_lists, q.len()), (0, 0, 4));
        assert_eq!((q[3].x, q[3].y, q[3].base, q[3].u), (640.0, 480.0, 0xFF00_0000, 0.0));
    }

    #[test]
    fn the_colour_form_field() {
        assert_eq!(colour_form(0x828C_000A), Some(ColourForm::Packed));
        assert_eq!(colour_form(0x828C_000E), Some(ColourForm::Packed));
        assert_eq!(colour_form(0x828C_008A), Some(ColourForm::Packed), "bit 7: no layout change");
        assert_eq!(colour_form(0x828C_0028), Some(ColourForm::Intensity));
        assert_eq!(colour_form(0x808C_009E), Some(ColourForm::Float));
        assert_eq!(colour_form(0x828C_0038), Some(ColourForm::Intensity), "11 as 10");
        assert_eq!(colour_form(0x808C_00AF), Some(ColourForm::Intensity), "bit 0 with 10");
        assert_eq!(colour_form(0x808C_000B), None, "bit 0 with 00: not observed");
        assert_eq!(colour_form(0x808C_0019), None, "bit 0 with 01: not observed");
        assert_eq!(colour_form(0x828C_0022), None, "intensity untextured: not observed");
        assert_eq!(colour_form(0x8280_0010), None, "float untextured: not observed");
        assert_eq!(colour_form(0x828C_004A), None, "bit 6");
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

// Save states (crate::state): the machine's fields in a fixed order; diagnostics are not kept.
crate::fields!(Vertex { x, y, z, u, v, base, offset });
crate::fields!(Poly { list, words, textured, strips });
crate::fields!(Ta { pending, list, polys, strip, face, half, sprite_half, tri_half, sprite_colour, global_half, short_pending });
