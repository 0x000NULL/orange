//! The AICA's channels and its output (M5): PCM16 and PCM8 voices mixed to 48 kHz stereo.
//!
//! **Every meaning here is a hypothesis or a choice of ours** (determined by testing and by
//! inspection of how games' sound drivers use the chip; register protocol only):
//! - 64 channels of 80h bytes from register offset 0 (all three drivers clear 64 such blocks).
//! - +00h: bit 14 the channel's on state (set to start, cleared to stop); bits 8-7
//!   the sample format (0: two bytes a sample, 1: one byte, 2-3: half a byte; ours: PCM16, PCM8,
//!   4-bit ADPCM, the last not decoded yet); bits 6-0 the sample address's bits 22-16. Bit 9 (set
//!   on every start seen) is kept, given no effect.
//! - +04h: the sample address's bits 15-0.
//! - +08h, +0Ch: the loop start and the loop end, in samples.
//! - +18h: the pitch, bits 14-11 a signed octave and bits 10-0 a fraction; **the rate it
//!   gives is ours**: `BASE_RATE` x 2^octave x (1 + fraction / 2048).
//! - +24h bits 4-0 the pan (ours: bits 3-0 how far, bit 4 the side, **which side is unverified**),
//!   +25h a level (ours: 0-15, linear), +29h an attenuation (ours: 0 full, 255 silent, linear).
//! - The five words +10h, +14h, +1Ch, +40h, +44h (a fixed block on every channel seen; an envelope
//!   is the likely family) are kept and **not modelled**: a channel sounds at its level from start
//!   to stop.
//! - 0280Dh selects a channel (its low 6 bits); 02810h bit 15 says the channel's loop wrapped
//!   (ours: since the last read, which clears it), its other bits read 0 (no envelope); 02814h
//!   the channel's position in samples (hypotheses).
//! - Ours: every channel loops from the loop end back to the loop start (no loop-enable bit has
//!   been seen; the driver stops channels itself); a loop end of 0 means no loop, the address
//!   wrapping within sound RAM.

/// Channels and their register stride.
pub const CHANNELS: usize = 64;
pub const STRIDE: usize = 0x80;
/// The channel area's end (register offsets).
pub const AREA: usize = CHANNELS * STRIDE;
/// The select and the two status registers (register offsets).
pub const SELECT: usize = 0x280D;
pub const STATUS: usize = 0x2810;
pub const POSITION: usize = 0x2814;

/// The mixer's output rate (the apps' contract).
pub const OUT_RATE: u64 = 48_000;
/// Samples a channel steps per second at pitch 0 (**provisional**, ours: the timers' 44.1 kHz in
/// intc.rs). The one place to change it.
pub const BASE_RATE: u64 = 44_100;
/// Fixed-point fraction bits of a channel's position.
const FRAC: u32 = 20;

/// One channel's running state (the registers live in the shared file).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Voice {
    pub on: bool,
    /// Position in samples from the start address, and its fraction.
    pub pos: u32,
    pub frac: u32,
    /// The loop wrapped since 02810h last reported it.
    pub wrapped: bool,
}

fn half(file: &[u8], o: usize) -> u32 {
    u16::from_le_bytes([file[o], file[o + 1]]) as u32
}

/// Position steps per output sample, in 1/2^FRAC samples, for a pitch word.
pub fn step(pitch: u32) -> u64 {
    let oct = ((pitch >> 11 & 0xF) as i32) << 28 >> 28;
    let fns = (pitch & 0x7FF) as u64;
    let base = (BASE_RATE * (2048 + fns)) << FRAC;
    let v = if oct >= 0 { base << oct } else { base >> -oct };
    v / (2048 * OUT_RATE)
}

/// After a write to the channel area at `o`: starts or stops the channel whose +00h it touched.
pub fn written(file: &[u8], voices: &mut [Voice], o: usize) {
    if o >= AREA || o % STRIDE >= 2 {
        return;
    }
    let c = o / STRIDE;
    let on = half(file, c * STRIDE) & 0x4000 != 0;
    let v = &mut voices[c];
    if on && !v.on {
        *v = Voice { on: true, ..Default::default() };
    } else if !on {
        v.on = false;
    }
}

/// One stereo output sample from every sounding channel; advances them.
pub fn mix(file: &[u8], voices: &mut [Voice], aram: &[u8]) -> (i16, i16) {
    let (mut l, mut r) = (0i64, 0i64);
    let mask = aram.len() - 1;
    for (c, v) in voices.iter_mut().enumerate().filter(|(_, v)| v.on) {
        let b = c * STRIDE;
        let r00 = half(file, b);
        let addr = ((r00 & 0x7F) << 16 | half(file, b + 4)) as usize;
        let s = match r00 >> 7 & 3 {
            0 => {
                let o = addr + 2 * v.pos as usize;
                i16::from_le_bytes([aram[o & mask], aram[(o + 1) & mask]]) as i64
            }
            1 => (aram[(addr + v.pos as usize) & mask] as i8 as i64) << 8,
            _ => 0, // ADPCM: after PCM (M5's order)
        };
        let att = file[b + 0x29] as i64;
        let level = (file[b + 0x25] & 0xF) as i64;
        let pan = file[b + 0x24];
        let far = (pan & 0xF) as i64;
        let (pl, pr) = if pan & 0x10 != 0 { (15, 15 - far) } else { (15 - far, 15) };
        let g = s * (255 - att) * level;
        l += g * pl / (255 * 15 * 15);
        r += g * pr / (255 * 15 * 15);
        // advance
        let t = v.frac as u64 + step(half(file, b + 0x18));
        v.frac = (t & ((1 << FRAC) - 1)) as u32;
        v.pos = v.pos.wrapping_add((t >> FRAC) as u32);
        let (ls, le) = (half(file, b + 0x08), half(file, b + 0x0C));
        if le != 0 && v.pos >= le {
            let span = le.saturating_sub(ls).max(1);
            v.pos = ls + (v.pos - le) % span;
            v.wrapped = true;
        }
    }
    (l.clamp(-32768, 32767) as i16, r.clamp(-32768, 32767) as i16)
}

/// The select and status registers as either side reads them (offset in the register file).
pub fn status(file: &[u8], voices: &mut [Voice], o: usize) -> Option<u32> {
    let v = &mut voices[file[SELECT] as usize & (CHANNELS - 1)];
    match o & !3 {
        STATUS => Some((std::mem::take(&mut v.wrapped) as u32) << 15),
        POSITION => Some(v.pos),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pitch_zero_steps_at_the_base_rate_and_octaves_double() {
        let one = 1u64 << FRAC;
        assert_eq!(step(0), one * BASE_RATE / OUT_RATE);
        assert_eq!(step(1 << 11), 2 * step(0));
        assert_eq!(step(0xF << 11), step(0) / 2, "octave -1");
        assert_eq!(step(1024), step(0) * 3 / 2, "half the fraction");
    }

    fn file_with(c: usize, regs: &[(usize, u16)]) -> Vec<u8> {
        let mut f = vec![0u8; 0x8000];
        for &(o, v) in regs {
            f[c * STRIDE + o..c * STRIDE + o + 2].copy_from_slice(&v.to_le_bytes());
        }
        f
    }

    #[test]
    fn a_pcm16_channel_plays_its_samples_and_loops() {
        let mut aram = vec![0u8; 2 << 20];
        for i in 0..8u16 {
            aram[0x1000 + 2 * i as usize..][..2].copy_from_slice(&((i as i16 + 1) * 1000).to_le_bytes());
        }
        // channel 5: PCM16 at 1000h, loop 2..6, pitch 0
        let mut file = file_with(5, &[(0x04, 0x1000), (0x08, 2), (0x0C, 6), (0x25, 0xF), (0x00, 0x4000)]);
        let mut voices = vec![Voice::default(); CHANNELS];
        written(&file, &mut voices, 5 * STRIDE);
        assert!(voices[5].on);
        let (l, r) = mix(&file, &mut voices, &aram);
        assert_eq!((l, r), (1000, 1000), "the first sample, centred, full level");
        let mut wrapped = false;
        for _ in 0..20 {
            mix(&file, &mut voices, &aram);
            wrapped |= voices[5].wrapped;
            assert!(voices[5].pos < 6);
        }
        assert!(wrapped);
        file[SELECT] = 5;
        assert_eq!(status(&file, &mut voices, STATUS), Some(0x8000));
        assert_eq!(status(&file, &mut voices, STATUS), Some(0), "cleared by the read");
        // stop
        file[5 * STRIDE + 1] = 0;
        written(&file, &mut voices, 5 * STRIDE + 1);
        assert!(!voices[5].on);
        assert_eq!(mix(&file, &mut voices, &aram), (0, 0));
    }

    #[test]
    fn pcm8_pan_and_attenuation() {
        let mut aram = vec![0u8; 2 << 20];
        aram[0x2000] = 0x40; // 64 << 8 = 16384
        let file = file_with(0, &[(0x00, 0x4080), (0x04, 0x2000), (0x24, 0x0F00 | 0x1F), (0x28, 0)]);
        let mut voices = vec![Voice::default(); CHANNELS];
        written(&file, &mut voices, 0);
        // +25h is the high byte of the +24h half: 0Fh; +24h 1Fh: far to one side
        assert_eq!(mix(&file, &mut voices, &aram), (16384, 0));
        let mut file = file;
        file[0x29] = 255;
        let mut voices = vec![Voice::default(); CHANNELS];
        written(&file, &mut voices, 0);
        assert_eq!(mix(&file, &mut voices, &aram), (0, 0), "fully attenuated");
    }
}

crate::fields!(Voice { on, pos, frac, wrapped });
