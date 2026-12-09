//! The PowerVR2 reference renderer: ISP/TSP per 32x32 tile, exact, 1x (M2). Its input is a list of
//! screen-space triangles (`Scene`); the tile accelerator's packets reach it through a translation
//! in orange-core once their format has been observed, so nothing here depends on that format.
//!
//! Sources:
//! - Comstedt, "PowerVR" (pvr.html, 2001-04-25): rendering is done per 32x32 tile into an internal
//!   buffer, then copied to the frame buffer; the render output registers: FB_W_CTRL A05F8048h (COL
//!   bits 2-0: 000 RGB555, 001 RGB565, 010 ARGB4444, 011 ARGB1555, 101 RGB0888 (4 bytes), 110
//!   ARGB8888; D bit 3 dither; TH bits 23-16 the alpha threshold for ARGB1555; little endian, blue
//!   first), FB_W_LINESTRIDE A05F804Ch (bytes / 8), FB_W_SOF A05F8060h (the address tiles are
//!   offset from).
//! - **COL = 100 is not in pvr.html's table.** Soulcalibur writes FB_W_CTRL = 4 together with
//!   a 24-bit packed display mode (FB_R_CTRL COL = 2) and a line stride of F0h x 8 = 1920 bytes for
//!   640 pixels: ours takes 100 as packed RGB888, 3 bytes (an inference, CLEAN-ROOM).
//! - US6906715B1 (Imagination, 1998): opaque surfaces first; translucent ones sorted back to front
//!   per pixel and depth-tested "greater than" against the closest opaque depth. Ours: a larger
//!   depth is nearer (the compare that patent names), configurable per scene until titles show it.
//!
//! Provisional (until titles show otherwise): colours are interpolated affinely in screen space;
//! translucent fragments blend source-alpha over destination; no dithering yet (D is ignored).

pub mod texture;

pub const TILE: usize = 32;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Vertex {
    pub x: f32,
    pub y: f32,
    /// Depth; with `DepthCompare::Greater` a larger value is nearer.
    pub z: f32,
    /// RGBA, 0..1.
    pub color: [f32; 4],
    /// Texture coordinates (0..1 across the texture), used when the triangle is textured.
    pub uv: [f32; 2],
}

/// A triangle and, when textured, its texture.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Tri(pub [Vertex; 3], pub Option<texture::Texture>);

impl Tri {
    /// An untextured triangle.
    pub fn new(v: [Vertex; 3]) -> Self {
        Tri(v, None)
    }
}

/// Texture sampling, off by default (2026-10-20): it stays off until two titles
/// settle the encoding and a fresh contact sheet is reviewed; diagnostics turn it on
/// (`orange-test --texturing`). One switch for every title, never per texture code.
static TEXTURING: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Turns texture sampling on or off for every render that follows.
pub fn set_texturing(on: bool) {
    TEXTURING.store(on, std::sync::atomic::Ordering::Relaxed);
}

pub fn texturing() -> bool {
    TEXTURING.load(std::sync::atomic::Ordering::Relaxed)
}

/// The colour encoding of textures whose code is not settled yet (**provisional**, one constant;
/// `encoding_for` has the settled codes; CLEAN-ROOM).
pub const PROVISIONAL_ENCODING: texture::Encoding = texture::Encoding::Argb1555;

/// The colour encoding for texture word 3's code (bits 29-27): the settled ones, else
/// `PROVISIONAL_ENCODING`. Settled (CLEAN-ROOM, two titles agreeing): code 1 = RGB565 (SA2 and
/// Crazy Taxi, 2026-10-20).
pub fn encoding_for(code: u32) -> texture::Encoding {
    match code {
        1 => texture::Encoding::Rgb565,
        _ => PROVISIONAL_ENCODING,
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum DepthCompare {
    /// A fragment passes when its depth is greater than the stored one (US6906715's compare).
    #[default]
    Greater,
    GreaterEqual,
    Less,
    LessEqual,
    Always,
}

impl DepthCompare {
    fn passes(self, z: f32, stored: f32) -> bool {
        match self {
            DepthCompare::Greater => z > stored,
            DepthCompare::GreaterEqual => z >= stored,
            DepthCompare::Less => z < stored,
            DepthCompare::LessEqual => z <= stored,
            DepthCompare::Always => true,
        }
    }
}

#[derive(Clone, Debug, Default)]
pub struct Scene {
    /// The area to render, in pixels (whole tiles are rendered, writes are clipped to it).
    pub width: usize,
    pub height: usize,
    pub background: [f32; 4],
    /// The depth every pixel starts at.
    pub clear_depth: f32,
    pub compare: DepthCompare,
    pub opaque: Vec<Tri>,
    pub translucent: Vec<Tri>,
}

/// Where and how the frame buffer is written (the render output registers).
#[derive(Clone, Copy, Debug)]
pub struct Target {
    /// Byte address in video RAM's 32-bit view (FB_W_SOF).
    pub sof: u32,
    /// Bytes per line (FB_W_LINESTRIDE x 8).
    pub stride: u32,
    /// FB_W_CTRL's COL.
    pub format: u32,
    /// FB_W_CTRL's TH (ARGB1555's alpha threshold).
    pub alpha_threshold: u8,
}

impl Target {
    /// From the register values: FB_W_CTRL, FB_W_LINESTRIDE, FB_W_SOF.
    pub fn from_regs(fb_w_ctrl: u32, linestride: u32, sof: u32) -> Self {
        Target { sof: sof & 0x007F_FFFF, stride: (linestride & 0x1FF) * 8, format: fb_w_ctrl & 7, alpha_threshold: (fb_w_ctrl >> 16) as u8 }
    }

    /// Bytes per pixel, or None for a format not known.
    pub fn bytes_per_pixel(&self) -> Option<usize> {
        match self.format {
            0..=3 => Some(2),
            4 => Some(3),
            5 | 6 => Some(4),
            _ => None,
        }
    }
}

/// A render started by a title: its polygons as the TA received them (orange-core `pvr::ta`, every
/// layout there a hypothesis from observed streams) and its output registers.
///
/// Ours, provisional until titles show otherwise: lists 0 and 4 are drawn as opaque, list 2 as
/// translucent, lists 1 and 3 not at all; each strip as triangles (0,1,2), (1,2,3), ...; colour
/// from the vertex's ARGB word; z as given, larger nearer; a black background at depth 0.
/// With texturing on (`set_texturing`; off by default, so textured polygons are drawn in their
/// vertex colour), textured polygons (global word 0 bit 3): texture word 3 bits 20-0 x 8 = the address, TSP word 2
/// bits 2-0 and 5-3 = width and height as 8 << n (both observed; SA2's 64x512 decodes with them),
/// twiddled (confirmed), in `encoding_for` its code; the texel modulates the vertex colour
/// (**hypothesis**). Bit 30 = VQ and bit 31 = mipmapped (settled; texture.rs), the full-size
/// level only; a mipmapped texture that is VQ or not square (neither observed yet) is drawn in its
/// vertex colour.
pub fn scene_from_job(job: &orange_core::pvr::RenderJob) -> (Scene, Target) {
    let mut scene =
        Scene { width: job.width as usize, height: job.height as usize, background: [0.0, 0.0, 0.0, 1.0], ..Default::default() };
    for poly in &job.polys {
        let into = match poly.list {
            0 | 4 => &mut scene.opaque,
            2 => &mut scene.translucent,
            _ => continue,
        };
        let (w3, width, height) = (poly.words[3], 8 << (poly.words[2] & 7), 8 << (poly.words[2] >> 3 & 7));
        let (vq, mip) = (w3 & 1 << 30 != 0, w3 & 1 << 31 != 0);
        let tex = (texturing() && poly.textured && !(mip && (vq || width != height))).then(|| texture::Texture {
            addr: ((w3 & 0x1F_FFFF) << 3) + if mip { texture::mip_offset(width) } else { 0 },
            width,
            height,
            encoding: encoding_for(w3 >> 27 & 7),
            twiddled: true,
            vq,
        });
        for strip in &poly.strips {
            for w in strip.windows(3) {
                let v = |t: &orange_core::pvr::ta::Vertex| {
                    let c = |s: u32| (t.base >> s & 0xFF) as f32 / 255.0;
                    Vertex { x: t.x, y: t.y, z: t.z, color: [c(16), c(8), c(0), c(24)], uv: [t.u, t.v] }
                };
                into.push(Tri([v(&w[0]), v(&w[1]), v(&w[2])], tex));
            }
        }
    }
    (scene, Target::from_regs(job.fb_w_ctrl, job.fb_w_linestride, job.fb_w_sof1))
}

/// Renders a title's render job into video RAM (its 32-bit view).
pub fn render_job(job: &orange_core::pvr::RenderJob, vram: &mut [u8]) {
    let (scene, target) = scene_from_job(job);
    render(&scene, vram, &target);
}

/// Renders `scene` into video RAM (its 32-bit view) per 32x32 tile.
pub fn render(scene: &Scene, vram: &mut [u8], target: &Target) {
    let Some(bpp) = target.bytes_per_pixel() else { return };
    let tiles_x = scene.width.div_ceil(TILE);
    let tiles_y = scene.height.div_ceil(TILE);
    let mut color = [[0f32; 4]; TILE * TILE];
    let mut depth = [0f32; TILE * TILE];
    for ty in 0..tiles_y {
        for tx in 0..tiles_x {
            let (x0, y0) = (tx * TILE, ty * TILE);
            color.fill(scene.background);
            depth.fill(scene.clear_depth);
            render_tile(scene, vram, x0, y0, &mut color, &mut depth);
            write_tile(scene, vram, target, bpp, x0, y0, &color);
        }
    }
}

/// The ISP and TSP for one tile: opaque surfaces, then translucent ones back to front.
fn render_tile(scene: &Scene, vram: &[u8], x0: usize, y0: usize, color: &mut [[f32; 4]], depth: &mut [f32]) {
    for t in &scene.opaque {
        raster(t, vram, x0, y0, |i, z, c| {
            if scene.compare.passes(z, depth[i]) {
                depth[i] = z;
                color[i] = c;
            }
        });
    }
    if scene.translucent.is_empty() {
        return;
    }
    // per pixel: every translucent fragment in front of the opaque depth, sorted back to front
    let mut frags: Vec<Vec<(f32, [f32; 4])>> = vec![Vec::new(); TILE * TILE];
    for t in &scene.translucent {
        raster(t, vram, x0, y0, |i, z, c| {
            if scene.compare.passes(z, depth[i]) {
                frags[i].push((z, c));
            }
        });
    }
    let nearer_last = |a: &(f32, [f32; 4]), b: &(f32, [f32; 4])| {
        let o = a.0.total_cmp(&b.0);
        // with a "greater" compare a larger depth is nearer: sort ascending to draw it last
        if matches!(scene.compare, DepthCompare::Less | DepthCompare::LessEqual) { o.reverse() } else { o }
    };
    for (i, f) in frags.iter_mut().enumerate() {
        // stable: fragments at equal depth keep submission order, so the later one is drawn last
        f.sort_by(nearer_last);
        for &(_, c) in f.iter() {
            let a = c[3];
            for k in 0..3 {
                color[i][k] = c[k] * a + color[i][k] * (1.0 - a);
            }
        }
    }
}

/// Calls `f(index in tile, depth, colour)` for each pixel of the tile at (x0, y0) whose centre the
/// triangle covers (the top-left fill rule, so shared edges are drawn once). A textured triangle's
/// colour is its texel times the vertex colour; u, v are interpolated perspective-correct with the
/// TA's z taken as 1/w (**hypothesis**, US6906715's depth is 1/w-like; linear when z is 0).
fn raster(t: &Tri, vram: &[u8], x0: usize, y0: usize, mut f: impl FnMut(usize, f32, [f32; 4])) {
    let [a, b, c] = t.0;
    let area = (b.x - a.x) * (c.y - a.y) - (b.y - a.y) * (c.x - a.x);
    if area == 0.0 {
        return;
    }
    // orient counter-clockwise in screen space (y down): both windings are drawn
    let (b, c, area) = if area < 0.0 { (c, b, -area) } else { (b, c, area) };
    let min_x = a.x.min(b.x).min(c.x).floor().max(x0 as f32) as usize;
    let max_x = (a.x.max(b.x).max(c.x).ceil() as isize).min((x0 + TILE) as isize - 1);
    let min_y = a.y.min(b.y).min(c.y).floor().max(y0 as f32) as usize;
    let max_y = (a.y.max(b.y).max(c.y).ceil() as isize).min((y0 + TILE) as isize - 1);
    if max_x < min_x as isize || max_y < min_y as isize {
        return;
    }
    let edge = |p: &Vertex, q: &Vertex, x: f32, y: f32| (q.x - p.x) * (y - p.y) - (q.y - p.y) * (x - p.x);
    // top-left rule: a pixel exactly on an edge belongs to it only if the edge is top or left
    let top_left = |p: &Vertex, q: &Vertex| (q.y == p.y && q.x < p.x) || q.y < p.y;
    let bias = |p: &Vertex, q: &Vertex| if top_left(p, q) { 0.0 } else { -f32::MIN_POSITIVE };
    let (ba, bb, bc) = (bias(&b, &c), bias(&c, &a), bias(&a, &b));
    for y in min_y..=max_y as usize {
        let py = y as f32 + 0.5;
        for x in min_x..=max_x as usize {
            let px = x as f32 + 0.5;
            let w0 = edge(&b, &c, px, py);
            let w1 = edge(&c, &a, px, py);
            let w2 = edge(&a, &b, px, py);
            if w0 + ba < 0.0
                || w1 + bb < 0.0
                || w2 + bc < 0.0
                || (w0 == 0.0 && ba < 0.0)
                || (w1 == 0.0 && bb < 0.0)
                || (w2 == 0.0 && bc < 0.0)
            {
                continue;
            }
            let (l0, l1, l2) = (w0 / area, w1 / area, w2 / area);
            let z = a.z * l0 + b.z * l1 + c.z * l2;
            let mut col = [0f32; 4];
            for (k, v) in col.iter_mut().enumerate() {
                *v = a.color[k] * l0 + b.color[k] * l1 + c.color[k] * l2;
            }
            if let Some(tex) = &t.1 {
                let (q0, q1, q2) = (l0 * a.z, l1 * b.z, l2 * c.z);
                let q = q0 + q1 + q2;
                let (u, v) = if q != 0.0 {
                    ((a.uv[0] * q0 + b.uv[0] * q1 + c.uv[0] * q2) / q, (a.uv[1] * q0 + b.uv[1] * q1 + c.uv[1] * q2) / q)
                } else {
                    (a.uv[0] * l0 + b.uv[0] * l1 + c.uv[0] * l2, a.uv[1] * l0 + b.uv[1] * l1 + c.uv[1] * l2)
                };
                let texel = tex.sample(vram, u, v);
                for (k, v) in col.iter_mut().enumerate() {
                    *v *= texel[k];
                }
            }
            f((y - y0) * TILE + (x - x0), z, col);
        }
    }
}

/// Copies a finished tile to the frame buffer in the target's format (clipped to the scene).
fn write_tile(scene: &Scene, vram: &mut [u8], t: &Target, bpp: usize, x0: usize, y0: usize, color: &[[f32; 4]]) {
    let q = |v: f32, bits: u32| ((v.clamp(0.0, 1.0) * ((1 << bits) - 1) as f32) + 0.5) as u32;
    let len = vram.len();
    for y in y0..(y0 + TILE).min(scene.height) {
        for x in x0..(x0 + TILE).min(scene.width) {
            let [r, g, b, a] = color[(y - y0) * TILE + (x - x0)];
            let px: u32 = match t.format {
                0 => q(r, 5) << 10 | q(g, 5) << 5 | q(b, 5),
                1 => q(r, 5) << 11 | q(g, 6) << 5 | q(b, 5),
                2 => q(a, 4) << 12 | q(r, 4) << 8 | q(g, 4) << 4 | q(b, 4),
                3 => ((q(a, 8) >= t.alpha_threshold as u32) as u32) << 15 | q(r, 5) << 10 | q(g, 5) << 5 | q(b, 5),
                4 | 5 => q(r, 8) << 16 | q(g, 8) << 8 | q(b, 8),
                _ => q(a, 8) << 24 | q(r, 8) << 16 | q(g, 8) << 8 | q(b, 8),
            };
            let at = t.sof as usize + y * t.stride as usize + x * bpp;
            for (i, byte) in px.to_le_bytes().iter().take(bpp).enumerate() {
                vram[(at + i) % len] = *byte;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn v(x: f32, y: f32, z: f32, color: [f32; 4]) -> Vertex {
        Vertex { x, y, z, color, uv: [0.0; 2] }
    }
    const RED: [f32; 4] = [1.0, 0.0, 0.0, 1.0];
    const BLUE: [f32; 4] = [0.0, 0.0, 1.0, 1.0];

    fn scene(w: usize, h: usize) -> Scene {
        Scene { width: w, height: h, background: BLUE, clear_depth: 0.0, ..Default::default() }
    }

    fn px565(vram: &[u8], t: &Target, x: usize, y: usize) -> u16 {
        let at = t.sof as usize + y * t.stride as usize + x * 2;
        u16::from_le_bytes([vram[at], vram[at + 1]])
    }

    #[test]
    fn a_textured_quad_samples_its_texture_and_modulates_the_vertex_colour() {
        // an 8x8 twiddled texture at 80000h in the provisional encoding: left half blue, right red
        let mut vram = vec![0u8; 8 << 20];
        let (blue, red) = (0x801Fu16, 0xFC00u16); // ARGB1555, opaque
        for y in 0..8 {
            for x in 0..8 {
                let at = 0x8_0000 + 2 * texture::twiddle(x, y) as usize;
                let t = if x < 4 { blue } else { red };
                for (j, b) in t.to_le_bytes().iter().enumerate() {
                    vram[orange_core::pvr::vram64_to_32(at + j)] = *b;
                }
            }
        }
        let tex = texture::Texture { addr: 0x8_0000, width: 8, height: 8, encoding: PROVISIONAL_ENCODING, twiddled: true, vq: false };
        let grey = [0.5, 0.5, 0.5, 1.0];
        let p = |x: f32, y: f32, u: f32, w: f32| Vertex { x, y, z: 1.0, color: grey, uv: [u, w] };
        let mut s = scene(64, 64);
        s.opaque.push(Tri([p(0.0, 0.0, 0.0, 0.0), p(64.0, 0.0, 1.0, 0.0), p(0.0, 64.0, 0.0, 1.0)], Some(tex)));
        s.opaque.push(Tri([p(64.0, 0.0, 1.0, 0.0), p(64.0, 64.0, 1.0, 1.0), p(0.0, 64.0, 0.0, 1.0)], Some(tex)));
        let t = Target::from_regs(1, 64 * 2 / 8, 0x1000);
        render(&s, &mut vram, &t);
        // RGB565 of half blue and half red
        assert_eq!(px565(&vram, &t, 8, 32), 0x0010, "left: blue x 0.5");
        assert_eq!(px565(&vram, &t, 56, 32), 0x8000, "right: red x 0.5");
    }

    #[test]
    fn a_triangle_over_the_background_in_rgb565() {
        let mut s = scene(64, 64);
        s.opaque.push(Tri::new([v(0.0, 0.0, 1.0, RED), v(64.0, 0.0, 1.0, RED), v(0.0, 64.0, 1.0, RED)]));
        let t = Target::from_regs(1, 64 * 2 / 8, 0x1000);
        let mut vram = vec![0u8; 1 << 20];
        render(&s, &mut vram, &t);
        assert_eq!(px565(&vram, &t, 2, 2), 0xF800, "inside: red");
        assert_eq!(px565(&vram, &t, 60, 60), 0x001F, "outside: the blue background");
    }

    #[test]
    fn the_nearer_surface_wins_with_greater() {
        let mut s = scene(32, 32);
        let full = |z: f32, c| Tri::new([v(-1.0, -1.0, z, c), v(100.0, -1.0, z, c), v(-1.0, 100.0, z, c)]);
        s.opaque.push(full(2.0, BLUE));
        s.opaque.push(full(1.0, RED)); // farther with "greater": hidden
        let t = Target::from_regs(1, 32 * 2 / 8, 0);
        let mut vram = vec![0u8; 1 << 20];
        render(&s, &mut vram, &t);
        assert_eq!(px565(&vram, &t, 5, 5), 0x001F);
    }

    #[test]
    fn shared_edges_are_drawn_once_and_tiles_do_not_seam() {
        // two triangles making a square across four tiles, translucent at half alpha over black:
        // a pixel drawn twice would come out brighter
        let mut s = scene(64, 64);
        s.background = [0.0, 0.0, 0.0, 1.0];
        let w = [1.0, 1.0, 1.0, 0.5];
        s.translucent.push(Tri::new([v(10.0, 10.0, 1.0, w), v(54.0, 10.0, 1.0, w), v(10.0, 54.0, 1.0, w)]));
        s.translucent.push(Tri::new([v(54.0, 10.0, 1.0, w), v(54.0, 54.0, 1.0, w), v(10.0, 54.0, 1.0, w)]));
        let t = Target::from_regs(6, 64 * 4 / 8, 0);
        let mut vram = vec![0u8; 1 << 20];
        render(&s, &mut vram, &t);
        let at = |x: usize, y: usize| u32::from_le_bytes(vram[y * 256 + x * 4..y * 256 + x * 4 + 4].try_into().unwrap());
        let half = at(20, 20) & 0xFF;
        for (x, y) in [(31, 31), (32, 32), (31, 32), (32, 31), (32, 20), (20, 32), (40, 23)] {
            assert_eq!(at(x, y) & 0xFF, half, "({x}, {y})");
        }
        assert_eq!(half, 0x80);
    }

    #[test]
    fn translucent_layers_blend_back_to_front() {
        let mut s = scene(32, 32);
        s.background = [0.0, 0.0, 0.0, 1.0];
        let full = |z: f32, c| Tri::new([v(-1.0, -1.0, z, c), v(100.0, -1.0, z, c), v(-1.0, 100.0, z, c)]);
        // given nearest first: the sort must still draw red (nearer, z 2) over green (z 1)
        s.translucent.push(full(2.0, [1.0, 0.0, 0.0, 0.5]));
        s.translucent.push(full(1.0, [0.0, 1.0, 0.0, 0.5]));
        let t = Target::from_regs(6, 32 * 4 / 8, 0);
        let mut vram = vec![0u8; 1 << 20];
        render(&s, &mut vram, &t);
        let p = u32::from_le_bytes(vram[0..4].try_into().unwrap());
        // green over black = (0, .5, 0); red over that = (.5, .25, 0)
        assert_eq!((p >> 16 & 0xFF, p >> 8 & 0xFF, p & 0xFF), (0x80, 0x40, 0));
    }

    #[test]
    fn equal_depths_blend_in_submission_order() {
        let full = |c| Tri::new([v(-1.0, -1.0, 1.0, c), v(100.0, -1.0, 1.0, c), v(-1.0, 100.0, 1.0, c)]);
        let (red, green) = ([1.0, 0.0, 0.0, 0.5], [0.0, 1.0, 0.0, 0.5]);
        for (order, want) in [([red, green], (0x40, 0x80)), ([green, red], (0x80, 0x40))] {
            for compare in [DepthCompare::Greater, DepthCompare::Less] {
                let mut s = scene(32, 32);
                s.background = [0.0, 0.0, 0.0, 1.0];
                s.clear_depth = if compare == DepthCompare::Less { 2.0 } else { 0.0 };
                s.compare = compare;
                s.translucent.extend(order.map(full));
                let t = Target::from_regs(6, 32 * 4 / 8, 0);
                let mut vram = vec![0u8; 1 << 20];
                render(&s, &mut vram, &t);
                let p = u32::from_le_bytes(vram[0..4].try_into().unwrap());
                // the later submission is drawn last, on top
                assert_eq!((p >> 16 & 0xFF, p >> 8 & 0xFF), want, "{compare:?}");
            }
        }
    }

    #[test]
    fn code_1_is_rgb565_and_the_others_stay_provisional() {
        assert_eq!(encoding_for(1), texture::Encoding::Rgb565);
        for code in [0, 2, 3, 4, 5, 6, 7] {
            assert_eq!(encoding_for(code), PROVISIONAL_ENCODING, "code {code}");
        }
    }

    #[test]
    fn texturing_is_off_by_default() {
        // a textured polygon (word 0 bit 3, a bit-30-clear texture word) from a render job
        use orange_core::pvr::{
            RenderJob,
            ta::{Poly, Vertex as TaVertex},
        };
        let corner = |x: f32, y: f32| TaVertex { x, y, z: 1.0, base: 0xFFFF_FFFF, ..Default::default() };
        let poly = Poly {
            list: 0,
            words: [8, 0, 0x1B, 0x0008_0000],
            textured: true,
            strips: vec![vec![corner(0.0, 0.0), corner(8.0, 0.0), corner(0.0, 8.0)]],
        };
        let job = RenderJob { polys: vec![poly], width: 8, height: 8, ..Default::default() };
        let (scene, _) = scene_from_job(&job);
        assert!(!texturing(), "never set by a test");
        assert_eq!(scene.opaque.len(), 1);
        assert_eq!(scene.opaque[0].1, None, "drawn in its vertex colour, as before e1ddbaf");
    }

    #[test]
    fn a_ta_stream_renders_through_the_core() {
        // our own stream in the inferred format, through orange-core's TA and the render registers
        use orange_core::pvr::{Pvr, ta::Ta};
        let mut ta = Ta::default();
        let send = |ta: &mut Ta, p: [u32; 8]| p.iter().for_each(|&w| _ = ta.write(w));
        let vtx = |end: bool, x: f32, y: f32| {
            [if end { 0xF000_0000 } else { 0xE000_0000 }, x.to_bits(), y.to_bits(), 1f32.to_bits(), 0, 0, 0xFFFF_0000, 0]
        };
        send(&mut ta, [0x8080_0002, 0, 0, 0, 0, 0, 0, 0]);
        send(&mut ta, vtx(false, 0.0, 0.0));
        send(&mut ta, vtx(false, 32.0, 0.0));
        send(&mut ta, vtx(false, 0.0, 32.0));
        send(&mut ta, vtx(true, 32.0, 32.0));
        send(&mut ta, [0; 8]);
        let mut pvr = Pvr { ta, ..Default::default() };
        pvr.set_reg(orange_core::pvr::FB_W_CTRL, 1); // RGB565
        pvr.set_reg(orange_core::pvr::FB_W_LINESTRIDE, 64 * 2 / 8);
        pvr.set_reg(orange_core::pvr::FB_X_CLIP, 63 << 16);
        pvr.set_reg(orange_core::pvr::FB_Y_CLIP, 63 << 16);
        let job = pvr.render_job();
        let mut vram = vec![0u8; 1 << 20];
        render_job(&job, &mut vram);
        let px = |x: usize, y: usize| u16::from_le_bytes([vram[y * 128 + x * 2], vram[y * 128 + x * 2 + 1]]);
        assert_eq!(px(16, 16), 0xF800, "inside the strip's square: red");
        assert_eq!(px(48, 48), 0, "outside: black");
    }

    #[test]
    fn packed_rgb888_is_three_bytes_blue_first() {
        let mut s = scene(4, 1);
        s.background = [1.0, 0.5, 0.0, 1.0];
        let t = Target::from_regs(4, 0xF0, 0);
        let mut vram = vec![0u8; 1 << 20];
        render(&s, &mut vram, &t);
        assert_eq!(&vram[0..6], &[0x00, 0x80, 0xFF, 0x00, 0x80, 0xFF]);
        assert_eq!(t.stride, 1920);
    }
}
