//! Texture fetch (the format-independent half; which texture-word code selects which layout is
//! not decided yet: it waits on more observed streams, never on outside knowledge of the codes).
//!
//! Sources:
//! - EP0725366B1 (Imagination, 1995), Figures 6-7: the texel's address is the base plus an offset
//!   that interleaves the bits of u and v, "v0 in the least significant bit". **Confirmed** for the
//!   PowerVR2 by two titles agreeing (2026-10-20, candidate decodes of RE:CV's code-5 and SA2's
//!   code-0 uploads: twiddled shows their glyphs, scan order streaks; CLEAN-ROOM). Non-square
//!   textures as a row (or column) of squares: confirmed by SA2's 64x512. Which code selects which
//!   colour encoding is still undecided.
//! - pvr.html: the 16- and 32-bit colour encodings it names (ARGB1555, RGB565, ARGB4444,
//!   ARGB8888) for palette entries (8108h) and the frame buffer (FB_W_CTRL); texels are decoded
//!   with the same field layouts the frame-buffer writer packs (lib.rs).
//! - **VQ** (texture word bit 30; settled 2026-10-20, determined by testing,
//!   candidate decode; block shape the simplest VQ block, not sourced): a 2048-byte codebook at the
//!   address (256 entries of a 2x2 block of 16-bit texels, twiddled within the block), then one
//!   8-bit index per 2x2 block, the indices twiddled.
//! - **Mipmaps** (texture word bit 31; determined from upload spacing, order from EP0725366:
//!   "lowest resolution map (1x1) at the base address"): the full-size level is the chain's last,
//!   at `mip_offset` from the address. Only that level is sampled (no LOD selection yet).
//! - Texture memory is read through the 64-bit interface (hypothesis, as the TA's texture writes:
//!   orange-core `bus`), so offsets go through `vram64_to_32`.

use orange_core::pvr::vram64_to_32;

/// A colour encoding, by the names pvr.html gives.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Encoding {
    Argb1555,
    Rgb565,
    Argb4444,
    Argb8888,
}

impl Encoding {
    pub fn bytes(self) -> usize {
        if self == Encoding::Argb8888 { 4 } else { 2 }
    }

    /// The texel as RGBA, 0..1.
    pub fn decode(self, t: u32) -> [f32; 4] {
        let f = |v: u32, bits: u32| v as f32 / ((1 << bits) - 1) as f32;
        match self {
            Encoding::Argb1555 => [f(t >> 10 & 31, 5), f(t >> 5 & 31, 5), f(t & 31, 5), f(t >> 15 & 1, 1)],
            Encoding::Rgb565 => [f(t >> 11 & 31, 5), f(t >> 5 & 63, 6), f(t & 31, 5), 1.0],
            Encoding::Argb4444 => [f(t >> 8 & 15, 4), f(t >> 4 & 15, 4), f(t & 15, 4), f(t >> 12 & 15, 4)],
            Encoding::Argb8888 => [f(t >> 16 & 255, 8), f(t >> 8 & 255, 8), f(t & 255, 8), f(t >> 24 & 255, 8)],
        }
    }
}

/// A texture in video memory.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Texture {
    /// Byte address in texture memory (the texture word's address field x 8).
    pub addr: u32,
    pub width: u32,
    pub height: u32,
    pub encoding: Encoding,
    /// Texels in the interleaved (Z) order of EP0725366, else row by row.
    pub twiddled: bool,
    /// VQ: a codebook of 2x2 blocks, then 8-bit indices (module notes).
    pub vq: bool,
}

/// Where a square mipmapped texture's full-size level starts, from its address: the smaller
/// levels' bytes (16-bit texels, 1x1 up) plus 22 bytes (**observed, unexplained**: SA2's mipmapped
/// 64x64 and 128x128 textures are spaced at the chain plus 22 bytes; CLEAN-ROOM).
pub fn mip_offset(side: u32) -> u32 {
    2 * (side * side - 1) / 3 + 22
}

/// The interleaved offset of texel (u, v) for a square power-of-two area: bit i of v at bit 2i,
/// bit i of u at bit 2i + 1 ("v0 in the least significant bit").
pub fn twiddle(u: u32, v: u32) -> u32 {
    let spread = |mut x: u32| {
        x &= 0xFFFF;
        x = (x | x << 8) & 0x00FF_00FF;
        x = (x | x << 4) & 0x0F0F_0F0F;
        x = (x | x << 2) & 0x3333_3333;
        (x | x << 1) & 0x5555_5555
    };
    spread(v) | spread(u) << 1
}

impl Texture {
    /// The texel index of (u, v); a non-square twiddled texture is taken as a row of squares
    /// along its longer side (provisional, with the order itself).
    pub fn index(&self, u: u32, v: u32) -> u32 {
        if !self.twiddled {
            return v * self.width + u;
        }
        let side = self.width.min(self.height);
        let (blk, bu, bv) = if self.width >= self.height { (u / side, u % side, v) } else { (v / side, u, v % side) };
        blk * side * side + twiddle(bu, bv)
    }

    /// The texel nearest (u, v) in 0..1 texture space, wrapping, as RGBA 0..1.
    pub fn sample(&self, vram: &[u8], u: f32, v: f32) -> [f32; 4] {
        let wrap = |t: f32, n: u32| ((t * n as f32).floor() as i64).rem_euclid(n as i64) as u32;
        let (x, y) = (wrap(u, self.width), wrap(v, self.height));
        let n = self.encoding.bytes();
        let len = vram.len();
        let byte = |at: usize| vram[vram64_to_32(at & (len - 1))] as u32;
        let at = if self.vq {
            let blocks = Texture { width: (self.width / 2).max(1), height: (self.height / 2).max(1), vq: false, ..*self };
            let entry = byte(self.addr as usize + 2048 + blocks.index(x / 2, y / 2) as usize) as usize;
            self.addr as usize + 4 * n * entry + n * twiddle(x & 1, y & 1) as usize
        } else {
            self.addr as usize + self.index(x, y) as usize * n
        };
        let t = (0..n).fold(0u32, |t, i| t | byte(at + i) << (8 * i));
        self.encoding.decode(t)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn twiddle_interleaves_with_v0_lowest() {
        assert_eq!((twiddle(0, 0), twiddle(0, 1), twiddle(1, 0), twiddle(1, 1)), (0, 1, 2, 3));
        assert_eq!((twiddle(2, 0), twiddle(0, 2), twiddle(3, 3)), (8, 4, 15));
    }

    #[test]
    fn encodings_decode_their_fields() {
        assert_eq!(Encoding::Rgb565.decode(0xF800), [1.0, 0.0, 0.0, 1.0]);
        assert_eq!(Encoding::Argb1555.decode(0x801F), [0.0, 0.0, 1.0, 1.0]);
        assert_eq!(Encoding::Argb4444.decode(0xF0F0), [0.0, 1.0, 0.0, 1.0]);
        assert_eq!(Encoding::Argb8888.decode(0x80FF_0000)[0], 1.0);
    }

    #[test]
    fn a_twiddled_texture_samples_through_the_64_bit_view() {
        // a 2x2 RGB565 texture, written as the TA's texture path would (64-bit interface)
        let mut vram = vec![0u8; 8 << 20];
        let texels = [0xF800u16, 0x07E0, 0x001F, 0xFFFF]; // offsets 0..3 = (0,0) (0,1) (1,0) (1,1)
        for (i, t) in texels.iter().enumerate() {
            for (j, b) in t.to_le_bytes().iter().enumerate() {
                vram[vram64_to_32(0x1000 + 2 * i + j)] = *b;
            }
        }
        let tex = Texture { addr: 0x1000, width: 2, height: 2, encoding: Encoding::Rgb565, twiddled: true, vq: false };
        assert_eq!(tex.sample(&vram, 0.25, 0.25), [1.0, 0.0, 0.0, 1.0], "(0,0)");
        assert_eq!(tex.sample(&vram, 0.25, 0.75), [0.0, 1.0, 0.0, 1.0], "(0,1): offset 1");
        assert_eq!(tex.sample(&vram, 0.75, 0.25), [0.0, 0.0, 1.0, 1.0], "(1,0): offset 2");
        assert_eq!(tex.sample(&vram, 1.25, -0.25), [0.0, 1.0, 0.0, 1.0], "u 1.25 wraps to 0, v -0.25 to 1: (0,1)");
    }

    #[test]
    fn a_vq_texture_looks_up_its_codebook_per_2x2_block() {
        // our own 4x4 VQ texture: entry 0 all red, entry 1 = red, green, blue, white in twiddled
        // order; the four blocks' indices (twiddled: (0,0) (0,1) (1,0) (1,1)) are 0, 1, 1, 0
        let mut vram = vec![0u8; 8 << 20];
        let mut put = |at: usize, b: u8| vram[vram64_to_32(at)] = b;
        let entries = [[0xF800u16; 4], [0xF800, 0x07E0, 0x001F, 0xFFFF]];
        for (e, texels) in entries.iter().enumerate() {
            for (k, t) in texels.iter().enumerate() {
                for (j, b) in t.to_le_bytes().iter().enumerate() {
                    put(0x2000 + 8 * e + 2 * k + j, *b);
                }
            }
        }
        for (i, idx) in [0u8, 1, 1, 0].iter().enumerate() {
            put(0x2000 + 2048 + i, *idx);
        }
        let tex = Texture { addr: 0x2000, width: 4, height: 4, encoding: Encoding::Rgb565, twiddled: true, vq: true };
        let at = |x: u32, y: u32| tex.sample(&vram, (x as f32 + 0.5) / 4.0, (y as f32 + 0.5) / 4.0);
        assert_eq!(at(0, 0), [1.0, 0.0, 0.0, 1.0], "block (0,0): entry 0");
        assert_eq!(at(0, 3), [0.0, 1.0, 0.0, 1.0], "block (0,1): entry 1, texel (0,1) = offset 1");
        assert_eq!(at(3, 0), [0.0, 0.0, 1.0, 1.0], "block (1,0): entry 1, texel (1,0) = offset 2");
        assert_eq!(at(2, 1), [0.0, 1.0, 0.0, 1.0], "block (1,0): texel (0,1) = offset 1");
        assert_eq!(at(3, 1), [1.0, 1.0, 1.0, 1.0], "block (1,0): texel (1,1) = offset 3");
        assert_eq!(at(3, 3), [1.0, 0.0, 0.0, 1.0], "block (1,1): entry 0");
    }

    #[test]
    fn the_mip_offset_is_the_observed_spacing() {
        // SA2 (observed): mipmapped 64x64 textures spaced at 10944 bytes, 128x128 at 43712; the
        // full-size level is the last
        assert_eq!(mip_offset(64) + 64 * 64 * 2, 10944);
        assert_eq!(mip_offset(128) + 128 * 128 * 2, 43712);
    }
}
