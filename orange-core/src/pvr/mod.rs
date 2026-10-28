//! The PowerVR2's register file and scan-out (the frame buffer to an RGBA image). The tile
//! accelerator, ISP and TSP come later (M2).
//!
//! Source: Marcus Comstedt, "PowerVR" (mc.pp.se/dc/pvr.html, modified 2001-04-25; its register
//! descriptions cite research by bITmASTER and maiwe, method unstated): video RAM's 32-bit and
//! 64-bit interfaces (address bit 24; consecutive 64-bit words alternate between the two banks);
//! FB_R_CTRL A05F8044h (DE bit 0, SD bit 1, COL bits 3-2: RGB555, RGB565, RGB888 packed, RGB0888;
//! little-endian, blue first), FB_R_SOF1/SOF2 A05F8050h/54h (32-bit addresses, SOF2 for the short
//! field of an interlaced screen), FB_R_SIZE A05F805Ch (modulo bits 29-20 = words skipped between
//! lines plus 1, lines per field bits 19-10 minus 1, 32-bit words per line bits 9-0 minus 1),
//! VO_CONTROL A05F80D0h (I bit 4: interlace), the border colour A05F8040h (RGB bits 23-0).

pub mod ta;

pub const REG_BASE: u32 = 0x005F_8000;
/// The chip ID register (read only).
pub const PVR_ID_REG: u32 = 0x005F_8000;
/// **Candidate value, its origin withdrawn (2026-10-28):** it was read as a register value at
/// Soulcalibur's ID check, which is register stepping (CLEAN-ROOM "No register stepping"). Value
/// variation supports that the check is exact (0 and 17FD11DAh both stop Soulcalibur and Crazy
/// Taxi before their first disc read; this value runs both) but cannot derive the value. Waiting
/// on a decision. Kept as this one constant so it can come out.
pub const PVR_ID: u32 = 0x17FD_11DB;
/// The revision register (read only).
pub const PVR_REVISION_REG: u32 = 0x005F_8004;
/// **Candidate value:** the lowest tried that Soulcalibur and Crazy Taxi accept: 1 (2026-10-18)
/// and 10h (2026-10-21) halt both, 11h runs both, 12h runs Soulcalibur alike (2026-10-21). Not from any dump or disassembly (CLEAN-ROOM).
pub const PVR_REVISION: u32 = 0x11;
pub const REG_COUNT: usize = 0x2000 / 4;

pub const VO_BORDER_COL: u32 = 0x005F_8040;
pub const FB_R_CTRL: u32 = 0x005F_8044;
pub const FB_R_SOF1: u32 = 0x005F_8050;
pub const FB_R_SOF2: u32 = 0x005F_8054;
pub const FB_R_SIZE: u32 = 0x005F_805C;
pub const VO_CONTROL: u32 = 0x005F_80D0;
/// The full video size (pvr.html: vertical bits 25-16, horizontal bits 9-0).
pub const VO_FULL_SIZE: u32 = 0x005F_80D8;
/// The raster-event lines (pvr.html: top bits 25-16, bottom bits 9-0).
pub const SPG_VBLANK_INT: u32 = 0x005F_80CC;
/// A status register titles poll (determined by testing, 2026-10-18: a loop reading A05F810Ch
/// with 1FFh nearby). **Hypothesis under test:** the current scanline in the low bits.
pub const SPG_STATUS: u32 = 0x005F_810C;
/// A write starts a render (determined by testing: written FFFFFFFFh once a title's lists are in, and
/// followed by its handler clearing status bits 0-2). The name is ours; pvr.html does not list
/// this register.
pub const STARTRENDER: u32 = 0x005F_8014;

/// Bank 2 starts 4 MB into video RAM's 32-bit view.
const BANK: usize = 4 << 20;

/// A 64-bit-interface offset (area 1 with address bit 24 clear) as an offset in the 32-bit view,
/// which is how `Machine::vram` is stored: 64-bit word n is 32-bit word n/2 of bank 1 (n even) or
/// of bank 2 (n odd).
#[inline]
pub fn vram64_to_32(off: usize) -> usize {
    let w = (off >> 2) & 0x1F_FFFF;
    ((w & 1) * BANK) | ((w >> 1) << 2) | (off & 3)
}

pub struct Pvr {
    pub regs: Vec<u32>,
    pub ta: ta::Ta,
    /// Renders started (STARTRENDER) and not yet taken by the renderer.
    pub jobs: Vec<RenderJob>,
}

/// The render output registers (pvr.html: FB_W_CTRL, FB_W_LINESTRIDE, FB_W_SOF1).
pub const FB_W_CTRL: u32 = 0x005F_8048;
pub const FB_W_LINESTRIDE: u32 = 0x005F_804C;
pub const FB_W_SOF1: u32 = 0x005F_8060;
/// The render's clip, seen at runtime as 027F0000h and 01DF0000h for a
/// 640x480 frame; **hypothesis:** bits 26-16 are the last column/line drawn.
pub const FB_X_CLIP: u32 = 0x005F_8068;
pub const FB_Y_CLIP: u32 = 0x005F_806C;

/// What a render needs: the polygons the TA received and the output registers at STARTRENDER.
#[derive(Clone, Debug, Default)]
pub struct RenderJob {
    pub polys: Vec<ta::Poly>,
    pub fb_w_ctrl: u32,
    pub fb_w_linestride: u32,
    pub fb_w_sof1: u32,
    pub width: u32,
    pub height: u32,
    /// The palette RAM (005F9000h, 1024 entries) and its entry format (8108h, pvr.html: "the
    /// palettes used by CLUT mode textures") as they stood at STARTRENDER.
    pub palette: Vec<u32>,
    pub palette_format: u32,
}

/// The palette RAM's first entry and the palette format register (pvr.html).
pub const PALETTE_RAM: u32 = 0x005F_9000;
pub const PAL_RAM_CTRL: u32 = 0x005F_8108;

impl Pvr {
    /// A render's input at STARTRENDER.
    pub fn render_job(&self) -> RenderJob {
        let clip = |r: u32| (self.reg(r) >> 16 & 0x7FF) + 1;
        RenderJob {
            polys: self.ta.polys.clone(),
            fb_w_ctrl: self.reg(FB_W_CTRL),
            fb_w_linestride: self.reg(FB_W_LINESTRIDE),
            fb_w_sof1: self.reg(FB_W_SOF1),
            width: clip(FB_X_CLIP),
            height: clip(FB_Y_CLIP),
            palette: (0..1024).map(|i| self.reg(PALETTE_RAM + 4 * i)).collect(),
            palette_format: self.reg(PAL_RAM_CTRL) & 3,
        }
    }
}

impl Default for Pvr {
    fn default() -> Self {
        let mut regs = vec![0; REG_COUNT];
        regs[((PVR_ID_REG - REG_BASE) / 4) as usize] = PVR_ID;
        regs[((PVR_REVISION_REG - REG_BASE) / 4) as usize] = PVR_REVISION;
        Pvr { regs, ta: ta::Ta::default(), jobs: Vec::new() }
    }
}

/// A scanned-out picture: `width` x `height` RGBA pixels.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Frame {
    pub width: usize,
    pub height: usize,
    pub rgba: Vec<u8>,
}

impl Pvr {
    pub fn reg(&self, a: u32) -> u32 {
        self.regs[((a - REG_BASE) / 4) as usize]
    }
    pub fn set_reg(&mut self, a: u32, v: u32) {
        if a == PVR_ID_REG || a == PVR_REVISION_REG {
            return;
        }
        if a == ta::TA_LIST_INIT && v & 0x8000_0000 != 0 {
            // bit 31 starts a list initialisation, done at once (hypothesis, see ta.rs)
            self.ta.list_init();
            self.regs[((a - REG_BASE) / 4) as usize] = v & 0x7FFF_FFFF;
            return;
        }
        self.regs[((a - REG_BASE) / 4) as usize] = v;
    }

    /// The scanline the display is on, `into_field` CPU cycles into a field of `field_cycles`, from
    /// VO_FULL_SIZE's line count (one field = one pass over its lines; 525 before it is set).
    pub fn scanline(&self, into_field: u64, field_cycles: u64) -> u32 {
        let lines = match (self.reg(VO_FULL_SIZE) >> 16) & 0x3FF {
            0 => 525,
            v => v as u64 + 1,
        };
        (into_field * lines / field_cycles) as u32
    }

    /// The picture the display shows now, at the frame buffer's own size (no border, no scan
    /// doubling). An interlaced screen's two fields are woven, SOF1's lines first. With display
    /// disabled (DE = 0) the picture is the border colour.
    pub fn scan_out(&self, vram: &[u8]) -> Frame {
        let ctrl = self.reg(FB_R_CTRL);
        let size = self.reg(FB_R_SIZE);
        let words = (size & 0x3FF) as usize + 1;
        let lines = ((size >> 10) & 0x3FF) as usize + 1;
        let modulo = ((size >> 20) & 0x3FF) as usize;
        let bpp = match (ctrl >> 2) & 3 {
            0 | 1 => 2,
            2 => 3,
            _ => 4,
        };
        let width = words * 4 / bpp;
        let interlaced = self.reg(VO_CONTROL) & 0x10 != 0;
        let fields: &[u32] = if interlaced { &[FB_R_SOF1, FB_R_SOF2] } else { &[FB_R_SOF1] };
        let height = lines * fields.len();
        let mut rgba = vec![0u8; width * height * 4];
        if ctrl & 1 == 0 {
            let b = self.reg(VO_BORDER_COL);
            for px in rgba.as_chunks_mut::<4>().0 {
                px.copy_from_slice(&[(b >> 16) as u8, (b >> 8) as u8, b as u8, 0xFF]);
            }
            return Frame { width, height, rgba };
        }
        let stride = (words + modulo).saturating_sub(1) * 4;
        let byte = |o: usize| vram[o % vram.len()];
        for (f, &sof) in fields.iter().enumerate() {
            let base = (self.reg(sof) & 0x007F_FFFC) as usize;
            for y in 0..lines {
                let row = base + y * stride;
                let out_y = y * fields.len() + f;
                for x in 0..width {
                    let o = row + x * bpp;
                    let (r, g, b) = match (ctrl >> 2) & 3 {
                        0 => {
                            let p = u16::from_le_bytes([byte(o), byte(o + 1)]);
                            (expand5(p >> 10), expand5(p >> 5), expand5(p))
                        }
                        1 => {
                            let p = u16::from_le_bytes([byte(o), byte(o + 1)]);
                            (expand5(p >> 11), expand6(p >> 5), expand5(p))
                        }
                        _ => (byte(o + 2), byte(o + 1), byte(o)),
                    };
                    let i = (out_y * width + x) * 4;
                    rgba[i..i + 4].copy_from_slice(&[r, g, b, 0xFF]);
                }
            }
        }
        Frame { width, height, rgba }
    }
}

/// A 5-bit channel to 8 bits by bit replication (ours: how the RAMDAC widens it is unobserved).
fn expand5(v: u16) -> u8 {
    let v = (v & 0x1F) as u8;
    (v << 3) | (v >> 2)
}
fn expand6(v: u16) -> u8 {
    let v = (v & 0x3F) as u8;
    (v << 2) | (v >> 4)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_64_bit_view_alternates_banks() {
        // pvr.html: A4000000-03 = A5000000-03, A4000004-07 = A5400000-03, A4000008-0B = A5000004-07
        assert_eq!(vram64_to_32(0), 0);
        assert_eq!(vram64_to_32(5), BANK + 1);
        assert_eq!(vram64_to_32(8), 4);
        assert_eq!(vram64_to_32(12), BANK + 4);
    }

    #[test]
    fn scan_out_reads_rgb565_with_a_modulo() {
        let mut p = Pvr::default();
        let mut vram = vec![0u8; 8 << 20];
        // 4 x 2 pixels of RGB565, lines 16 bytes apart (2 words of pixels + 2 skipped: modulo 3)
        p.set_reg(FB_R_CTRL, 1 | (1 << 2));
        p.set_reg(FB_R_SIZE, (3 << 20) | (1 << 10) | 1);
        p.set_reg(FB_R_SOF1, 0x100);
        vram[0x100..0x102].copy_from_slice(&0xF800u16.to_le_bytes()); // red
        vram[0x110..0x112].copy_from_slice(&0x001Fu16.to_le_bytes()); // blue, line 2
        let f = p.scan_out(&vram);
        assert_eq!((f.width, f.height), (4, 2));
        assert_eq!(&f.rgba[0..4], &[0xFF, 0, 0, 0xFF]);
        assert_eq!(&f.rgba[16..20], &[0, 0, 0xFF, 0xFF]);
    }

    #[test]
    fn display_off_shows_the_border() {
        let mut p = Pvr::default();
        p.set_reg(VO_BORDER_COL, 0x123456);
        p.set_reg(FB_R_SIZE, 0);
        let f = p.scan_out(&[0; 16]);
        assert_eq!(&f.rgba[0..4], &[0x12, 0x34, 0x56, 0xFF]);
    }
}

// Save states (crate::state): the machine's fields in a fixed order; diagnostics are not kept.
crate::fields!(Pvr { regs, ta });
